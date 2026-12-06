# Building the Android App

The APK contains the Kotlin app plus the Rust core cross-compiled for Android. Gradle drives
the whole build: `:core` runs `cargo ndk`, generates the UniFFI Kotlin bindings and packages
the native library, so one Gradle command produces an installable APK.

## Requirements

| Tool | Version | Notes |
| --- | --- | --- |
| JDK | 21 (17+ works) | Gradle 9.9 wrapper is included and checksum-pinned |
| Android SDK | platform `android-37.2`, build-tools `36.0.0` | `compileSdk 37` (minor 2), `targetSdk 36`, `minSdk 26` (Android 8.0) |
| Android NDK | `29.0.14206865` | Pinned in `android/core/build.gradle.kts` |
| Rust | 1.90.0 (same as upstream CI) | plus the Android targets below |
| cargo-ndk | 4.1.2 | `cargo install cargo-ndk --version 4.1.2 --locked` |

```sh
rustup toolchain install 1.90.0
rustup target add --toolchain 1.90.0 aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
sdkmanager "platforms;android-37.2" "build-tools;36.0.0" "ndk;29.0.14206865"
```

Point Gradle at the SDK with `ANDROID_HOME` or `android/local.properties`
(`sdk.dir=/path/to/sdk`; the file is git-ignored).

## Debug APK

```sh
cd android
./gradlew assembleDebug
# → android/app/build/outputs/apk/debug/app-debug.apk   (arm64-v8a, ~70 MB: debug builds are not minified)
```

Install it with `adb install -r app/build/outputs/apk/debug/app-debug.apk`, or copy the file
to the phone and open it (allow "Install unknown apps" for your file manager when Android
asks). The debug build has the application id `io.github.movieboxtui.android.debug`, so it
installs next to a release build. Debug builds never update themselves.

## Build properties

Pass with `-P<name>=<value>` or put them in `~/.gradle/gradle.properties`:

| Property | Default | Meaning |
| --- | --- | --- |
| `moviebox.abis` | `arm64-v8a` | Comma-separated ABIs: `arm64-v8a`, `armeabi-v7a`, `x86_64` |
| `moviebox.rustProfile` | `android-dev` | Cargo profile for the native library. `release` (fat LTO) is what release CI uses; `android-dev` builds much faster and uses less memory |
| `moviebox.updateOwner` / `moviebox.updateRepo` | `mesamirh` / `MovieBox-Tui` | GitHub repository the in-app updater checks. Point it at your fork for personal builds |

Example: an emulator-friendly build — `./gradlew assembleDebug -Pmoviebox.abis=arm64-v8a,x86_64`.

## Release APK

Release builds are minified with R8 and signed only when signing values are provided — never
from the repository. Either export environment variables:

```sh
export ANDROID_KEYSTORE_PATH=/secure/place/release.jks
export ANDROID_KEYSTORE_PASSWORD=…  ANDROID_KEY_ALIAS=…  ANDROID_KEY_PASSWORD=…
./gradlew assembleRelease -Pmoviebox.rustProfile=release
# → android/app/build/outputs/apk/release/app-release.apk
```

or create the git-ignored `android/keystore.properties`:

```properties
storeFile=/secure/place/release.jks
storePassword=…
keyAlias=…
keyPassword=…
```

Without signing values Gradle produces `app-release-unsigned.apk` (this is what CI does before
signing in a protected job; see [Release Process](release-process.md)). Keystores, passwords and
`keystore.properties` are listed in `android/.gitignore`; never commit them.

## Rust-only workflow

```sh
cd android/rust
cargo test --workspace --features moviebox-ftp/mock-server   # adapter + FTP tests
cargo clippy --workspace --all-targets --features moviebox-ftp/mock-server -- -D warnings
cargo run -p moviebox-android --example explore -- search moviebox "dune"   # live provider shapes (no secrets printed)
```

`android/rust` is a separate Cargo workspace (the root workspace excludes `android/`), so
upstream's `cargo build`, `cargo package` and the TUI are unaffected.

## Low-memory machines

The defaults in `android/gradle.properties` keep Gradle at 2 GB, the Kotlin daemon at 1.5 GB,
two workers and unit-test JVMs at 1 GB, which builds on an 8 GB machine. Use the default
`android-dev` Rust profile locally; fat LTO (`release`) needs noticeably more memory.

## Outputs at a glance

| Command | Output |
| --- | --- |
| `./gradlew assembleDebug` | `app/build/outputs/apk/debug/app-debug.apk` |
| `./gradlew assembleRelease` (signed) | `app/build/outputs/apk/release/app-release.apk` |
| `./gradlew assembleRelease` (no signing values) | `app/build/outputs/apk/release/app-release-unsigned.apk` |
| `./gradlew testDebugUnitTest` | `*/build/reports/tests/testDebugUnitTest/index.html` |
