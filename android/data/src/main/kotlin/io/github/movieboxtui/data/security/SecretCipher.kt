package io.github.movieboxtui.data.security

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Supplies the AES key used to protect stored secrets. */
fun interface SecretKeyProvider {
    fun key(): SecretKey
}

/**
 * A non-exportable AES-256 key held by the Android Keystore (hardware-backed where the device
 * supports it). The key never leaves the Keystore; only ciphertext is stored on disk.
 */
class AndroidKeystoreKeyProvider(private val alias: String = DEFAULT_ALIAS) : SecretKeyProvider {
    override fun key(): SecretKey {
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (keyStore.getEntry(alias, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setRandomizedEncryptionRequired(true)
                .build(),
        )
        return generator.generateKey()
    }

    companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val DEFAULT_ALIAS = "moviebox_network_credentials_v1"
    }
}

/**
 * Encrypts small secrets (FTP passwords) with AES-GCM. Output format:
 * `v1:<base64 iv>:<base64 ciphertext+tag>`. Plaintext is never written anywhere.
 */
class SecretCipher(private val keyProvider: SecretKeyProvider) {
    fun encrypt(plaintext: String): String {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, keyProvider.key())
        val ciphertext = cipher.doFinal(plaintext.toByteArray(Charsets.UTF_8))
        return listOf(VERSION, encode(cipher.iv), encode(ciphertext)).joinToString(":")
    }

    /** Returns null when the token is malformed or the key was lost (e.g. after a restore). */
    fun decrypt(token: String): String? {
        val parts = token.split(':')
        if (parts.size != 3 || parts[0] != VERSION) return null
        return runCatching {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, keyProvider.key(), GCMParameterSpec(TAG_BITS, decode(parts[1])))
            String(cipher.doFinal(decode(parts[2])), Charsets.UTF_8)
        }.getOrNull()
    }

    private fun encode(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)
    private fun decode(text: String) = Base64.decode(text, Base64.NO_WRAP)

    private companion object {
        const val VERSION = "v1"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
    }
}
