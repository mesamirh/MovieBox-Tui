# Android Versioning

Four independent version numbers describe an Android build. Keeping them apart avoids the
common mistake of treating an upstream release as an APK release (or the other way round).

| Version | Where | Changes when | Shown in |
| --- | --- | --- | --- |
| **Upstream version / commit** | `android/upstream-version.json` (`upstreamVersion`, `upstreamCommit`) | A sync merges newer upstream code | About screen ("MovieBox-Tui engine") |
| **Android app version** | `android/version.properties` (`versionName`); `versionCode` derived | You release a new APK | About screen, Android app info |
| **Android API version** | `android/rust/moviebox-android/src/version.rs` (`API_VERSION`), mirrored as `androidApiVersion` | The Kotlin-facing FFI surface changes | About screen ("Android API") |
| **Adapter version** | `android/rust/moviebox-android/Cargo.toml`, mirrored as `adapterVersion` | Adapter implementation changes | About screen |

`android/upstream-version.json` also records `lastSuccessfulSync` (only updated when all sync
checks passed) and `compatibilityStatus` (`compatible`, `needs-review`,
`adapter-update-required` or `broken`). The adapter embeds the upstream commit and version at
build time, so a running app reports exactly what it was built from.

## APK version rules

* `versionName` is plain semantic versioning `MAJOR.MINOR.PATCH` (no suffix; pre-releases use the
  GitHub pre-release flag and the in-app "beta" channel).
* `versionCode = MAJOR × 1 000 000 + MINOR × 1 000 + PATCH` (so `0.1.0` → `1000`, `1.2.3` →
  `1002003`). Android refuses to install a lower `versionCode` over a higher one, and the
  updater only offers strictly newer codes, so **never reuse or lower a version**.
* All ABI variants of one release share the same `versionCode`.
* The application id `io.github.movieboxtui.android` never changes — a different id is a
  different app and loses the user's data on "update".

Bump guidance:

* **PATCH** — fixes, upstream syncs of category A/D, translations.
* **MINOR** — new features, new providers exposed, database migrations.
* **MAJOR** — reserved for changes that need user attention (e.g. a signing-key rotation, a
  dropped Android version).

## Android API (FFI) versioning

The API version describes the contract between the Kotlin app and the native library inside
the same APK. Because both ship together the app can never run against a mismatched library,
but the number tells reviewers and the sync report how invasive a change is:

* **MAJOR** — an exported function/record/enum was removed or changed incompatibly.
* **MINOR** — something was added (new function, new optional field at the end of a record,
  new error variant handled by a catch-all).
* **PATCH** — behaviour fixes with an identical surface.

The upstream crate's own version is never changed by the Android port.
