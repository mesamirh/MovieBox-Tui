package io.github.movieboxtui.data

import androidx.room.testing.MigrationTestHelper
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.movieboxtui.data.db.AppDatabase
import io.github.movieboxtui.data.db.DatabaseFactory
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Validates every migration against the exported schemas in `data/schemas`. */
@RunWith(AndroidJUnit4::class)
class MigrationTest {
    @get:Rule
    val helper = MigrationTestHelper(InstrumentationRegistry.getInstrumentation(), AppDatabase::class.java)

    private fun seedV1(name: String) {
        helper.createDatabase(name, 1).apply {
            execSQL(
                "INSERT INTO downloads (id, provider_key, subject_id, title, media_kind, year, poster_url, season, episode, " +
                    "episode_title, quality_label, preferred_height, release_filename, subtitle_language, state, bytes_downloaded, " +
                    "bytes_total, file_path, exported_uri, subtitle_path, error_message, created_at, updated_at) VALUES " +
                    "(1, 'moviebox', '42', 'Show', 'series', '2020', NULL, 1, 2, 'Pilot', '1080p', 1080, 'show.mp4', 'en', " +
                    "'COMPLETED', 1000, 1000, '/storage/show.mp4', NULL, NULL, NULL, 10, 20)",
            )
            execSQL("INSERT INTO search_history (id, query, searched_at) VALUES (1, 'inception', 5)")
            execSQL(
                "INSERT INTO tv_favorites (playlist, channel_id, name, logo_url, group_title, stream_url, added_at) " +
                    "VALUES ('https://p.example/l.m3u', 'news', 'News', NULL, 'News', 'https://s.example/n.m3u8', 7)",
            )
            close()
        }
    }

    @Test
    fun migrate1To2KeepsUserDataAndAddsFtpSupport() {
        seedV1("migration-test")
        val db = helper.runMigrationsAndValidate("migration-test", 2, true, AppDatabase.MIGRATION_1_2)

        db.query("SELECT title, state, file_path, source_type, ftp_server_id, remote_path FROM downloads WHERE id = 1").use { c ->
            assertTrue(c.moveToFirst())
            assertEquals("Show", c.getString(0))
            assertEquals("COMPLETED", c.getString(1))
            assertEquals("/storage/show.mp4", c.getString(2))
            assertEquals("provider", c.getString(3))
            assertTrue(c.isNull(4))
            assertTrue(c.isNull(5))
        }
        db.query("SELECT query FROM search_history").use { c ->
            assertTrue(c.moveToFirst())
            assertEquals("inception", c.getString(0))
        }
        db.query("SELECT COUNT(*) FROM tv_favorites").use { c ->
            c.moveToFirst()
            assertEquals(1, c.getInt(0))
        }
        db.execSQL(
            "INSERT INTO ftp_servers (name, host, port, username, password_cipher, use_tls, pinned_cert_sha256, root_dir, " +
                "encoding, enabled, cleartext_acknowledged, created_at, updated_at) VALUES " +
                "('NAS', '10.0.0.2', 21, NULL, NULL, 0, NULL, '/', 'utf8', 1, 0, 1, 1)",
        )
        db.close()
    }

    @Test
    fun productionOpenPathMigratesAndBacksUpFirst() {
        val context = ApplicationProvider.getApplicationContext<android.content.Context>()
        context.deleteDatabase(AppDatabase.NAME)
        // Create a real v1 file where the app keeps its database.
        seedV1(AppDatabase.NAME)

        val database = DatabaseFactory.open(context)
        val row = runBlocking { database.downloads().get(1) }
        assertNotNull(row)
        assertEquals("provider", row!!.sourceType)
        assertNull(row.ftpServerId)
        database.close()

        val backup = context.getDatabasePath(AppDatabase.NAME).parentFile!!.resolve("backup/${AppDatabase.NAME}.v1")
        assertTrue("a v1 backup is written before migrating", backup.exists())
        // A second open needs no migration and writes no new backup.
        assertNull(DatabaseFactory.backupBeforeMigration(context))
    }
}
