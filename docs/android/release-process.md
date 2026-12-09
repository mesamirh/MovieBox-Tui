# Android Release Process

Android releases are separate from the desktop releases made by `release.yml`: they use tags
`android-v<versionName>`, their own workflow (`android-release.yml`) and a dedicated signing key.
Nothing is ever published automatically.

## One-time setup (repository owner)

1. **Create the release key once** and keep it forever — every future update must be signed with
   it, or installed apps cannot update:

   ```sh
   keytool -genkeypair -keystore moviebox-android-release.jks -storetype PKCS12 \
     -alias moviebox -keyalg RSA -keysize 4096 -validity 10000 \
     -dname "CN=MovieBox-Tui Android"
   keytool -list -v -keystore moviebox-android-release.jks | grep SHA256   # the certificate digest
   ```

   Store the keystore and passwords in a password manager and an offline backup. Never commit
   them (the repository ignores `*.jks`, `*.keystore` and `keystore.properties`).

2. **Create the `android-release` environment** (Settings → Environments) with required
   reviewers, and add these environment secrets:

   | Secret | Value |
   | --- | --- |
   | `ANDROID_KEYSTORE_BASE64` | `base64 -w0 moviebox-android-release.jks` |
   | `ANDROID_KEYSTORE_PASSWORD` | keystore password |
   | `ANDROID_KEY_ALIAS` | key alias (e.g. `moviebox`) |
   | `ANDROID_KEY_PASSWORD` | key password |

3. **Add the repository variable** `ANDROID_SIGNING_CERT_SHA256` with the certificate SHA-256
   from step 1. The workflow refuses to publish APKs signed by anything else.

## Releasing a version

1. Bump `versionName` in `android/version.properties` (see [Versioning](versioning.md)) and
   describe user-visible changes in the PR. Merge to the branch you release from.
2. **Actions → Android Release → Run workflow** (tick *Pre-release* for beta-channel builds).
3. The workflow:
   1. checks the version and that `android-v<version>` does not exist yet;
   2. re-runs the complete **Android Build** workflow on the same commit (adapter tests, FTP
      interop, unit tests, debug build, R8 release configuration);
   3. builds unsigned release APKs for `arm64-v8a`, `armeabi-v7a` and `x86_64` with the Rust
      `release` profile;
   4. in the protected job: aligns (16 KB) and signs them (APK signature v2 + v3), verifies the
      signer equals `ANDROID_SIGNING_CERT_SHA256`, the package is
      `io.github.movieboxtui.android`, the `versionName` matches and all `versionCode`s agree;
   5. writes `android-release.json` (the updater's metadata) and `SHA256SUMS`;
   6. creates a **draft** GitHub release with the three APKs, the metadata and the checksums.
4. Install the draft's `arm64-v8a` APK over the previous release on a real device and check
   that it updates in place and keeps favourites, history and downloads.
5. Edit the release notes and **publish** the draft. Only now does the in-app updater see it.

## How installed apps update

Settings → About → Updates → *Check now* (and an optional daily check at startup) asks GitHub for
releases with the `android-v` prefix, ignoring drafts, and pre-releases unless the user chose
the beta channel. A release is offered only if its `android-release.json`:

* is schema 1 and names this application id,
* has a higher `versionCode` and a `minSdk` the device meets,
* lists an APK for the device ABI (or `universal`) whose size matches the asset.

After the user taps **Download**, the APK is saved to app-private storage and verified before
Android's installer is invoked:

1. SHA-256 equals the metadata value;
2. the package name equals the installed app's;
3. the version code is higher than the installed one;
4. it is signed by a certificate the installed app already has (rotation via signature
   scheme v3 lineage is accepted), and by one listed in the metadata.

Installation goes through `PackageInstaller`; Android shows its own confirmation. The user must
also allow "Install unknown apps" for MovieBox the first time — the app opens that settings page
instead of working around it. If anything fails, the installed app and its data are untouched
and the message explains how to install manually.

## Debug, personal and fork builds

* **Debug builds** (`.debug` application id, debug key) have updates disabled.
* **Personal release builds** signed with your own key can only update from releases signed
  with that same key. Build with `-Pmoviebox.updateOwner=<you> -Pmoviebox.updateRepo=<fork>`
  so the updater checks your fork, and publish your releases there.
* Android cannot replace an app signed with one key by an APK signed with another. Switching
  from a personal build to official releases requires exporting data and reinstalling.

## If the signing key is lost or compromised

There is no way to ship an update to existing installs without the original key. Plan a key
rotation (APK signature scheme v3 lineage, `apksigner rotate`) while the old key is still
available. A lost key means a new application id and a manual migration for users — so back
the key up.
