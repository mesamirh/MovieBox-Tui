package io.github.movieboxtui.data.db

import androidx.room.Database
import androidx.room.RoomDatabase
import androidx.room.migration.Migration
import androidx.sqlite.db.SupportSQLiteDatabase

/**
 * Android-only state (downloads, search history, Live TV favourites/recents, FTP servers).
 * History, favourites and shared settings live in the upstream JSON stores owned by Rust.
 *
 * Schema changes must add a [Migration] (or an `AutoMigration`), bump [version], export the
 * new schema (`data/schemas/`) and extend `MigrationTest`. Never use destructive fallbacks.
 */
@Database(
    entities = [
        DownloadEntity::class,
        SearchHistoryEntity::class,
        TvFavoriteEntity::class,
        TvRecentEntity::class,
        FtpServerEntity::class,
    ],
    version = AppDatabase.VERSION,
    exportSchema = true,
)
abstract class AppDatabase : RoomDatabase() {
    abstract fun downloads(): DownloadDao
    abstract fun searchHistory(): SearchHistoryDao
    abstract fun tv(): TvDao
    abstract fun ftpServers(): FtpServerDao

    companion object {
        const val NAME = "moviebox.db"
        const val VERSION = 2

        /** v2: FTP servers (Phase 14) and FTP-sourced downloads. */
        val MIGRATION_1_2 = object : Migration(1, 2) {
            override fun migrate(db: SupportSQLiteDatabase) {
                db.execSQL(
                    "CREATE TABLE IF NOT EXISTS `ftp_servers` (" +
                        "`id` INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL, `name` TEXT NOT NULL, " +
                        "`host` TEXT NOT NULL, `port` INTEGER NOT NULL, `username` TEXT, " +
                        "`password_cipher` TEXT, `use_tls` INTEGER NOT NULL, `pinned_cert_sha256` TEXT, " +
                        "`root_dir` TEXT NOT NULL, `encoding` TEXT NOT NULL, `enabled` INTEGER NOT NULL, " +
                        "`cleartext_acknowledged` INTEGER NOT NULL, `created_at` INTEGER NOT NULL, " +
                        "`updated_at` INTEGER NOT NULL)",
                )
                db.execSQL("ALTER TABLE `downloads` ADD COLUMN `source_type` TEXT NOT NULL DEFAULT 'provider'")
                db.execSQL("ALTER TABLE `downloads` ADD COLUMN `ftp_server_id` INTEGER")
                db.execSQL("ALTER TABLE `downloads` ADD COLUMN `remote_path` TEXT")
            }
        }

        val ALL_MIGRATIONS = arrayOf(MIGRATION_1_2)
    }
}
