# Android Troubleshooting

## Building

| Symptom | Fix |
| --- | --- |
| `checkDebugAarMetadata` asks for a newer `compileSdk` | Install `platforms;android-37.2`; the project uses `compileSdk 37` with `compileSdkMinor = 2` |
| `NDK not configured` / `cargo ndk` not found | `sdkmanager "ndk;29.0.14206865"` and `cargo install cargo-ndk --version 4.1.2 --locked`; Rust targets via `rustup target add aarch64-linux-android …` |
| Gradle or the Kotlin daemon is killed (exit 137), or the machine freezes | Out of memory. Keep the limits in `android/gradle.properties`, close other heavy processes, build one ABI, and use the default `android-dev` Rust profile |
| `No UniFFI metadata found` when generating bindings | The native library was stripped too aggressively. Profiles must use `strip = "debuginfo"`, not `"symbols"` (already configured in `android/rust/Cargo.toml`) |
| `UnsatisfiedLinkError` / `Unable to load library 'moviebox_android'` in JVM unit tests | `:core` tests load a host build of the adapter through JNA; run them through Gradle (`./gradlew :core:testDebugUnitTest`) so the host build runs first and `jna.library.path` is set |
| `error: the lock file … needs to be updated but --locked was passed` | A manifest changed without updating `android/rust/Cargo.lock`; run `cargo metadata` in `android/rust` and commit the lockfile |
| Upstream `cargo test` fails only on your machine with a display error | Some upstream tests read `DISPLAY`; run them with `env -u DISPLAY cargo test` |

## Installing

| Symptom | Fix |
| --- | --- |
| "App not installed" when installing a release over another build | Different signing key (e.g. debug or a personal build vs. official release). Android never mixes keys; export what you need and uninstall the other build first — this deletes its data |
| "App not installed as package appears to be invalid" | The download is incomplete; compare with `SHA256SUMS` from the release |
| Blocked by Play Protect | Sideloaded apps from unknown developers trigger a warning; choose *Install anyway* only for APKs from the project's Releases page |
| Installed on a 32-bit phone fails | Use the `armeabi-v7a` APK; `arm64-v8a` covers most phones from 2017 on |

## Updating

| Message | Meaning |
| --- | --- |
| "The update failed its integrity check" | The downloaded APK's SHA-256 does not match the release metadata (corrupted or tampered download). Retry; nothing was installed |
| "The update is signed with a different key than this app" | The release was not signed with your installed app's key. Your app is untouched. Official builds only update official builds |
| "Debug builds don't update themselves" | Expected; install a release build |
| Nothing happens after tapping *Install update* | Allow *Install unknown apps* for MovieBox in the settings page the app opens, then tap again |
| "GitHub is rate limiting update checks" | Too many requests from your network; try again later |

Never uninstall to "fix" an update: uninstalling deletes favourites, history and downloads
stored by the app.

## Playback

| Symptom | Cause / fix |
| --- | --- |
| "The stream link expired" / "The server refused the stream" | Provider links are time-limited; retry (or go back and play again) to resolve a fresh link. Downloads re-resolve expired links by themselves |
| A title plays for a while and stalls (MovieBox DASH) | The CDN throttles large requests; the adapter's relay works around it. Check the log for relay errors and report them |
| No subtitles listed | The provider returned none for that release; try another release/quality |
| External player does not receive headers | Some providers need headers external players cannot send; use the built-in player |
| Picture-in-picture does nothing | Allow PiP for MovieBox in Android settings (Apps → Special access) |

## FTP servers

| Message | Fix |
| --- | --- |
| "Trust this server's certificate?" | Normal for self-signed home servers. Compare the fingerprint with the server's before trusting |
| The trust dialog appears again for a server you already trusted | The server now presents a different certificate. If you renewed it, trust the new fingerprint; otherwise do not connect |
| Login failed | Wrong user/password, or anonymous login disabled on the server |
| Connects, but listing hangs or fails | Passive-mode data connections are blocked by a firewall; open the server's passive port range. Active mode is not supported |
| Seeking is unavailable | The server does not support `REST STREAM`; download the file instead |
| Garbled folder names | Turn on *Legacy file names (Latin-1)* for that server |
| "Re-enter the password for this server" | The Android Keystore lost the encryption key (e.g. device restore); type the password again |

## BDIX

"Not reachable on this network" means the last probe could not reach the provider from your
current connection. BDIX access depends on your ISP, not on Wi-Fi vs. mobile data. Use
**Settings → Network & BDIX → Re-check BDIX** after switching networks or VPNs. You can still
select a BDIX provider explicitly in search.

## Collecting logs

**Settings → About → Share log file** shares the app's log through the Android share sheet. Logs
never contain cookies, request headers, signed links or passwords. Attach it to an issue together
with the app version shown on the About screen.
