package io.github.movieboxtui.data

import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.movieboxtui.data.security.SecretCipher
import io.github.movieboxtui.data.security.SecretKeyProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import javax.crypto.KeyGenerator

/**
 * Robolectric has no AndroidKeyStore, so a software AES key stands in for the Keystore key;
 * the cipher logic under test is identical.
 */
@RunWith(AndroidJUnit4::class)
class SecretCipherTest {
    private val key = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
    private val cipher = SecretCipher(SecretKeyProvider { key })

    @Test
    fun roundTripsAndNeverStoresPlaintext() {
        val token = cipher.encrypt("s3cr3t-pässwörd")
        assertFalse(token.contains("s3cr3t"))
        assertEquals("s3cr3t-pässwörd", cipher.decrypt(token))
    }

    @Test
    fun usesFreshIvPerEncryption() {
        assertNotEquals(cipher.encrypt("same"), cipher.encrypt("same"))
    }

    @Test
    fun rejectsTamperedOrForeignTokens() {
        val token = cipher.encrypt("password")
        val tampered = token.dropLast(2) + if (token.endsWith("AA")) "BB" else "AA"
        assertNull(cipher.decrypt(tampered))
        assertNull(cipher.decrypt("plaintext"))
        val otherKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        assertNull(SecretCipher(SecretKeyProvider { otherKey }).decrypt(token))
    }
}
