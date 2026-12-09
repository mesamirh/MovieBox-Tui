package io.github.movieboxtui.data

import android.content.Context
import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.movieboxtui.core.ffi.FtpEncoding
import io.github.movieboxtui.data.db.AppDatabase
import io.github.movieboxtui.data.repo.FtpServerDraft
import io.github.movieboxtui.data.repo.FtpServerRepository
import io.github.movieboxtui.data.security.SecretCipher
import io.github.movieboxtui.data.security.SecretKeyProvider
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import javax.crypto.KeyGenerator

/**
 * FTP passwords must only ever reach disk encrypted. Robolectric has no AndroidKeyStore, so a
 * software AES key stands in for the Keystore key (see SecretCipherTest).
 */
@RunWith(AndroidJUnit4::class)
class FtpServerRepositoryTest {
    private val context = ApplicationProvider.getApplicationContext<Context>()
    private val dbFile = File(context.cacheDir, "ftp-repo-test.db")
    private val key = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
    private lateinit var db: AppDatabase
    private lateinit var repo: FtpServerRepository

    @Before
    fun open() {
        dbFile.delete()
        db = Room.databaseBuilder(context, AppDatabase::class.java, dbFile.absolutePath).allowMainThreadQueries().build()
        repo = FtpServerRepository(db.ftpServers(), SecretCipher(SecretKeyProvider { key }))
    }

    @After
    fun close() {
        db.close()
        context.deleteDatabase(dbFile.absolutePath)
    }

    private fun draft(password: String? = PASSWORD, id: Long? = null) = FtpServerDraft(
        id = id,
        name = "Home NAS",
        host = " 192.168.1.20 ",
        port = 2121,
        username = "media",
        password = password,
        useTls = true,
        rootDir = "Movies",
    )

    @Test
    fun passwordIsStoredEncryptedAndDecryptedOnlyForConnections() = runTest {
        val id = repo.save(draft())
        val row = db.ftpServers().get(id)!!
        assertNotNull(row.passwordCipher)
        assertFalse(row.passwordCipher!!.contains(PASSWORD))

        val model = repo.servers.first().single()
        assertTrue(model.hasPassword)
        assertEquals("192.168.1.20", model.host)
        assertEquals("/Movies", model.rootDir)

        val config = repo.connectionConfig(id)!!
        assertEquals(PASSWORD, config.password)
        assertEquals("media", config.username)
        assertEquals(2121.toUShort(), config.port)
        assertEquals(FtpEncoding.UTF8, config.encoding)
    }

    @Test
    fun plaintextPasswordNeverReachesTheDatabaseFile() = runTest {
        repo.save(draft())
        db.close()
        val bytes = listOf(dbFile, File(dbFile.path + "-wal"), File(dbFile.path + "-journal"))
            .filter { it.exists() }
            .flatMap { it.readBytes().asIterable() }
            .toByteArray()
        assertTrue("database file was not written", bytes.isNotEmpty())
        assertFalse(String(bytes, Charsets.ISO_8859_1).contains(PASSWORD))
        assertTrue(String(bytes, Charsets.ISO_8859_1).contains("Home NAS"))
    }

    @Test
    fun editingKeepsClearsOrDropsThePassword() = runTest {
        val id = repo.save(draft())
        val original = db.ftpServers().get(id)!!.passwordCipher

        repo.save(draft(password = null, id = id).copy(name = "Renamed"))
        assertEquals(original, db.ftpServers().get(id)!!.passwordCipher)
        assertEquals(PASSWORD, repo.connectionConfig(id)!!.password)

        repo.save(draft(password = null, id = id).copy(clearPassword = true))
        assertNull(db.ftpServers().get(id)!!.passwordCipher)
        assertNull(repo.connectionConfig(id)!!.password)

        repo.save(draft(id = id).copy(username = " "))
        val anonymous = db.ftpServers().get(id)!!
        assertNull(anonymous.passwordCipher)
        assertNull(anonymous.username)
    }

    @Test
    fun undecryptablePasswordAsksForReentryInsteadOfSendingGarbage() = runTest {
        val id = repo.save(draft())
        val otherKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        val afterKeystoreReset = FtpServerRepository(db.ftpServers(), SecretCipher(SecretKeyProvider { otherKey }))
        assertNull(afterKeystoreReset.connectionConfig(id))
    }

    @Test
    fun clearTextWarningAppliesOnlyToCredentialsWithoutTls() = runTest {
        val id = repo.save(draft().copy(useTls = false))
        assertTrue(repo.get(id)!!.sendsCredentialsInClear)
        repo.save(draft(id = id).copy(useTls = false, username = null))
        assertFalse(repo.get(id)!!.sendsCredentialsInClear)
        repo.save(draft(id = id))
        assertFalse(repo.get(id)!!.sendsCredentialsInClear)
    }

    @Test
    fun deleteRemovesTheServerAndItsSecret() = runTest {
        val id = repo.save(draft())
        repo.delete(id)
        assertNull(db.ftpServers().get(id))
        assertNull(repo.connectionConfig(id))
    }

    private companion object {
        const val PASSWORD = "correct-horse-battery"
    }
}
