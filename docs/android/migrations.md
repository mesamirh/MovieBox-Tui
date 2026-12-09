# Android Data Migrations

An app update must never cost the user their library. This page lists every place the app
stores data, how each evolves across versions, and the safety nets around it.

## What is preserved across updates

| Data | Store | Evolves via |
| --- | --- | --- |
| Favourites, watch history and playback progress | Upstream JSON (`files/moviebox/data`) | Upstream serde defaults (same files as the TUI) |
| Upstream config, imported TV playlists, addons | Upstream JSON (`files/moviebox/config`) | Upstream serde defaults |
| Download queue and completed-download metadata | Room `downloads` | Room migrations |
| Search history, TV favourites and recents | Room | Room migrations |
| FTP servers (passwords encrypted) | Room `ftp_servers` + Android Keystore | Room migrations |
| App settings and provider preferences | DataStore preferences | Defaults for missing keys |
| Downloaded media | `Android/data/<app>/files/Movies/MovieBox` or exported folders | Never touched by updates |

Android keeps all of this when an APK with the **same application id and signing key** is
installed over the old one. Uninstalling deletes app-private data — the update flow therefore
never uninstalls, and the recovery text tells users not to.

## Room database (`moviebox.db`)

* Version history:
  * **1** — `downloads`, `search_history`, `tv_favorites`, `tv_recents`.
  * **2** — adds `ftp_servers`; `downloads` gains `source_type` (default `'provider'`),
    `ftp_server_id` and `remote_path` so FTP downloads share the queue.
* Every schema is exported to `android/data/schemas/` and checked into git.
* **No destructive fallback**: the database is opened with explicit migrations only
  (`AppDatabase.ALL_MIGRATIONS`). An unknown upgrade path fails loudly instead of wiping data.
* **Backup before migrating**: before Room opens a database whose on-disk version is older than
  `AppDatabase.VERSION`, `DatabaseFactory` copies it (plus `-wal`/`-shm`) to
  `databases/backup/moviebox.db.v<old>`. The three newest backups are kept.
* `MigrationTest` (Robolectric + `MigrationTestHelper`) creates a version-1 database with real
  rows, migrates it to the current version, validates the result against the exported schema,
  and checks the rows survived with the right defaults.

### Adding a migration

1. Change the entities and bump `AppDatabase.VERSION`.
2. Build once; Room exports `schemas/…/<N>.json`. Commit it.
3. Write `MIGRATION_<N-1>_<N>` with explicit SQL and append it to `ALL_MIGRATIONS`.
4. Extend `MigrationTest`: insert representative rows at the old version, migrate, assert the
   data. Run `./gradlew :data:testDebugUnitTest`.

## Upstream JSON stores

These files are shared with the TUI's format and owned by upstream code. Upstream adds fields
with serde defaults and never deletes a file it cannot parse — it renames it to
`*.corrupt.<timestamp>` and starts fresh — so an older file is always readable by newer code.
As an additional rollback point, `DataBackup` copies all of them to
`files/moviebox/backups/<previous versionCode>/` the first time a new app version starts (three
snapshots kept). Upstream changes to these formats are flagged as category B by the
[sync report](upstream-sync.md).

## Settings

DataStore stores each setting under a stable key; a missing key reads as its documented
default, and unknown enum values fall back to defaults. Renaming a key requires a one-off
`DataMigration`.

## FTP passwords after a Keystore reset

Passwords are encrypted with an AES-GCM key that never leaves the Android Keystore. If the
Keystore entry is lost (device restore to new hardware, some OEM resets), decryption fails;
the app does not send anything to the server and asks the user to re-enter the password. The
rest of the server configuration is kept.

## Downgrades

Android blocks installing a lower `versionCode`. When testing a downgrade with `adb install
-d`, Room refuses to open a newer database schema; restore the matching
`databases/backup/moviebox.db.v<N>` or clear app data.
