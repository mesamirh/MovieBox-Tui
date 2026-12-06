package io.github.movieboxtui.data.db

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.util.Log
import androidx.room.Room
import java.io.File

/**
 * Opens the app database. Before Room runs any migration the current file (plus WAL/SHM) is
 * copied to `databases/backup/moviebox.db.v<old>` so an upgrade can always be rolled back by
 * hand or by a later release; the newest three backups are kept.
 */
object DatabaseFactory {
    private const val TAG = "DatabaseFactory"
    private const val KEEP_BACKUPS = 3

    fun open(context: Context): AppDatabase {
        backupBeforeMigration(context)
        return Room.databaseBuilder(context.applicationContext, AppDatabase::class.java, AppDatabase.NAME)
            .addMigrations(*AppDatabase.ALL_MIGRATIONS)
            .build()
    }

    /** Returns the backup file when one was written. */
    fun backupBeforeMigration(context: Context, targetVersion: Int = AppDatabase.VERSION): File? {
        val dbFile = context.getDatabasePath(AppDatabase.NAME)
        if (!dbFile.exists()) return null
        val existing = runCatching {
            SQLiteDatabase.openDatabase(dbFile.path, null, SQLiteDatabase.OPEN_READONLY).use { it.version }
        }.getOrElse {
            Log.w(TAG, "could not read database version", it)
            return null
        }
        if (existing <= 0 || existing >= targetVersion) return null
        val dir = File(dbFile.parentFile, "backup").apply { mkdirs() }
        val backup = File(dir, "${AppDatabase.NAME}.v$existing")
        return runCatching {
            dbFile.copyTo(backup, overwrite = true)
            for (suffix in listOf("-wal", "-shm")) {
                val side = File(dbFile.path + suffix)
                if (side.exists()) side.copyTo(File(backup.path + suffix), overwrite = true)
            }
            pruneBackups(dir)
            backup
        }.onFailure { Log.w(TAG, "database backup failed", it) }.getOrNull()
    }

    private fun pruneBackups(dir: File) {
        dir.listFiles { f -> f.name.startsWith(AppDatabase.NAME + ".v") && !f.name.endsWith("-wal") && !f.name.endsWith("-shm") }
            ?.sortedByDescending { it.lastModified() }
            ?.drop(KEEP_BACKUPS)
            ?.forEach { old ->
                old.delete()
                File(old.path + "-wal").delete()
                File(old.path + "-shm").delete()
            }
    }
}
