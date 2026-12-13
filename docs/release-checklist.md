# Release Checklist

Use this before calling a new build production-ready. Static gates are necessary but not
sufficient for this project because player launch, terminal rendering, and Termux
chooser behavior depend on the real runtime environment.

## 1. Static gates

Run the repository checks first:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo check --all-targets --all-features --locked
cargo test --all-features --locked
cargo audit
cargo package --locked
```

Confirm the entire unit and integration test suite passes on the CI host matrix
(`docs/testing.md`). Release targets that are cross-compiled must at least build
cleanly and pass the release workflow's target-binary `--version` smoke test; they
still require native player/runtime checks before release certification. A local
host without the target C/linker toolchain cannot substitute for that runner result.
Known gap: the Windows ARM64 binary is built and published but never executed by the
release workflow (x64 runners cannot run it); smoke-test it manually, e.g. under
Windows on ARM emulation or a native ARM64 device, before certifying a release.

Confirm the main GitHub Actions workflows are green:

- `CI`
- `Release`
- `Publish to Crates.io` when applicable
- `Update Homebrew Formula` when applicable

If you manually dispatch `Publish to Crates.io` or `Update Homebrew Formula`,
run them against the explicit release tag, not a branch head.

## 2. Desktop playback checks

Verify at least one real playback launch on each supported desktop OS:

- macOS: IINA and/or mpv/VLC
- Linux: mpv and/or VLC
- Windows: mpv and/or VLC

For each checked platform, confirm:

- the player launches from MovieBox-Tui
- the window size is reasonable
- playback works for a source with no extra headers
- playback works for a source carrying `Referer` / `User-Agent`
- subtitles still attach for mpv / VLC / IINA

## 3. Terminal rendering checks

Verify poster rendering on the terminal families the docs claim to support:

- Kitty protocol terminal
- Sixel-capable terminal
- iTerm2 protocol terminal
- Non-graphics basic terminal (clean text placeholder)

Confirm:

- posters appear on search/details screens
- resize redraw still works
- focus loss/gain redraw does not corrupt the screen after returning from playback

## 4. TV mode checks

Verify TV mode with both supported playlist source types:

- remote `http(s)` M3U
- local file M3U

Confirm:

- playlist import succeeds
- broken playlists report an error without breaking the app
- dedupe by stream URL still behaves correctly
- `/config` and `/list` work in TV mode
- channel playback launches the player

## 5. Termux / Android checks

Verify on a real Termux device before calling the desktop release production-ready:

- app starts normally
- app does not reproduce the historical `rustls-platform-verifier` initialization panic
- `Play` opens the Android chooser through `termux-open` or `/system/bin/am`
- chosen player starts playback
- downloads still go where the docs describe

This remains mandatory because chooser behavior is device/environment dependent.

## 6. Release artifact checks

Verify the published release contains:

- expected archives for macOS x64, macOS arm64, macOS Universal, Linux x64, Linux arm64, Linux armv7, Android arm64, Windows x64, and Windows arm64
- `SHA256SUMS` with the `# release <tag>` binding line, plus `SHA256SUMS.sig`
- `install.sh` and `install.ps1` as release assets (the pinned
  `releases/latest/download/install.*` URLs in the READMEs resolve to these)
- working install scripts / formula references

Spot-check:

- `install.sh`
- `install.ps1`
- Homebrew formula install path

Sequencing: the Formula entry and the pinned `releases/latest/download/…`
URLs only work once the release publishing those assets exists. Land the
workflow/code changes, cut the release, and only then push the Formula and
README/docs URL updates. Pushing them first leaves a window where
`brew install` and the install one-liners 404.

Repairs: a release published before signed checksums existed (no
`SHA256SUMS.sig`, or no `# release <tag>` line) cannot be installed by
current installers. Run the manually dispatched
**Backfill Release Signature** workflow (`backfill-release-signature.yml`)
with that tag; it appends the binding line if needed, signs, verifies
against `dist/pubkey.pem`, and re-uploads both files without touching the
archives.

## Exit criteria

Only call the release production-ready when:

- all static gates pass
- the relevant GitHub Actions workflows pass
- the runtime checks above were performed on real target environments
- no open blocker remains in `docs/debugging.md` for the release target
