# Upstream Synchronization

The Android port is built on a specific upstream commit (recorded in
`android/upstream-version.json`). `.github/workflows/upstream-sync.yml` keeps a fork that
carries the port current with [mesamirh/MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui)
without anyone reading every upstream commit by hand — and without ever merging unreviewed
changes.

> If the Android app is merged into the upstream repository, there is nothing left to sync:
> the workflow is a no-op when it runs in `mesamirh/MovieBox-Tui` itself.

## What the workflow does

Daily at 04:23 UTC, and on demand (**Actions → Upstream Sync → Run workflow**, optionally with
another upstream branch or tag):

1. **Detect.** Fetch upstream, compare with the integration branch. Stop when the branch already
   contains the upstream head, or when an earlier sync pull request is still open (so reviews
   do not pile up; a manual run can override this).
2. **Merge into a new branch** `sync/upstream-YYYYMMDD` created from the integration branch.
   Existing branches are never rewritten and nothing is force-pushed.
   * A conflict limited to the root `Cargo.lock` is resolved by taking upstream's lockfile and
     letting Cargo re-resolve.
   * Any other conflict aborts the merge. The workflow opens (or comments on) an issue titled
     *"Upstream sync needs manual conflict resolution"* with the change report. The
     integration branch keeps the last known working Android implementation.
3. **Refresh** `android/rust/Cargo.lock` for changed manifests (`cargo metadata`).
4. **Check**, recording each result instead of stopping at the first failure:
   * upstream gates: `cargo fmt --check`, `cargo clippy --all-targets --all-features --locked -- -D warnings`, `cargo test --all-features --locked`;
   * adapter: clippy and tests of `android/rust` (including the FTP mock-server tests);
   * Android: `./gradlew testDebugUnitTest assembleDebug`.
5. **Record** the new upstream commit/version and a compatibility status in
   `android/upstream-version.json`; `lastSuccessfulSync` only moves when every check passed.
6. **Report and open a pull request** into the integration branch. The PR body is the change
   report. The PR is a **draft** when any check failed or the category is C.

Pull requests opened with the workflow's `GITHUB_TOKEN` do not trigger other workflows (a
GitHub rule), which is why the checks run inside the sync job itself. Push an empty commit or
re-run **Android Build** manually if you want the regular CI on the PR as well.

## Change categories

`android/scripts/upstream_sync_report.py` classifies every changed file and the overall sync
(the most severe file wins; any failed check makes the sync C):

| Category | Meaning | Typical examples |
| --- | --- | --- |
| **A — Safe compatible** | Shared code changed internally; every public item the adapter uses is intact | Provider parsing fixes, new request headers, refactors |
| **B — Needs adapter review/update** | Something the Android side should look at, even if it still builds | Dependency changes, a new provider, a changed enum the adapter maps, public items added/removed in modules the adapter uses, edits to persisted formats (config, history, favourites, cache) |
| **C — Breaking** | A referenced public item was removed or changed signature, or a check failed, or the merge conflicted | `service::resolve_playback` changed parameters |
| **D — Irrelevant to Android** | Desktop-only code the adapter does not reference, docs, installers, CI | TUI screens, desktop player launchers, Homebrew/Scoop manifests |

It also tags functional areas (Providers, Provider models, Search, Stream resolution,
Authentication, Proxy, Downloads, Subtitles, Cache, Configuration, History, Favorites,
Dependencies, Rust API, …) and reports a new upstream release when the crate version changed.

How it decides: it reads every `moviebox_tui::…` path used in
`android/rust/moviebox-android/src` (including grouped `use` trees), so "desktop-only" is
computed, not hard-coded — the adapter uses `tui::text` and `player::is_dash_url`, so changes
there count. For changed Rust files it extracts public items (functions with their full
signatures, methods keyed by type, struct fields, enum variants) before and after, and compares
them. This is a heuristic to point reviewers at the right places; **the build and test results
are authoritative**.

## What to do with a sync PR

| Category | Action |
| --- | --- |
| D or A, checks green | Skim the report, merge. |
| B | Read the listed files against the adapter. Typical follow-ups: expose a new provider, map a new enum variant, add a Room/JSON migration test, bump `adapterVersion`. Push fixes to the sync branch, then merge. |
| C | Update `android/rust/moviebox-android` for the breaking change (the report names the items). If the Kotlin-facing API must change, bump `androidApiVersion` (see [Versioning](versioning.md)). Never delete Android functionality just to make the merge pass. |
| Conflict issue | Merge locally (below), resolve, open the PR yourself. |

## Running it locally

```sh
git remote add upstream https://github.com/mesamirh/MovieBox-Tui.git   # once
git fetch upstream
git switch -c sync/upstream-$(date -u +%Y%m%d) feat/native-android-app
base=$(python3 -c "import json;print(json.load(open('android/upstream-version.json'))['upstreamCommit'])")
python3 android/scripts/upstream_sync_report.py analyze --base "$base" --head upstream/main   # preview
git merge --no-ff upstream/main
# … run the checks from step 4 …
python3 android/scripts/upstream_sync_report.py record --head upstream/main --status compatible --synced
```

Configure the `upstream` remote as fetch-only (`git remote set-url --push upstream DISABLED`) so
nothing can be pushed to the original repository by accident.

## Fork setup

* **Settings → Actions → General → Workflow permissions:** allow GitHub Actions to create pull
  requests (needed to open sync PRs).
* Optional repository variable `ANDROID_INTEGRATION_BRANCH` (default `feat/native-android-app`)
  if the port lives on another branch.
* Scheduled workflows only run on the default branch's copy of the workflow file; keep
  `upstream-sync.yml` on the fork's default branch too.

## Known limits

* Shared dependency versions in `android/rust/Cargo.lock` follow upstream's version
  *requirements*, not every lock-only bump in upstream's `Cargo.lock`; run `cargo update -p
  <crate>` in `android/rust` when you want to match a specific upstream lock change.
* Behavioural changes that keep signatures identical (e.g. a provider changing what a field
  means) are only caught by tests, not by the static analysis.
