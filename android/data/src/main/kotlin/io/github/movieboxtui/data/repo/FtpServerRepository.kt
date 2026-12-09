package io.github.movieboxtui.data.repo

import io.github.movieboxtui.core.ffi.FtpEncoding
import io.github.movieboxtui.core.ffi.FtpServerConfig
import io.github.movieboxtui.data.db.FtpServerDao
import io.github.movieboxtui.data.db.FtpServerEntity
import io.github.movieboxtui.data.security.SecretCipher
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map

/** A configured FTP server as the UI sees it. The password is never part of this model. */
data class FtpServer(
    val id: Long,
    val name: String,
    val host: String,
    val port: Int,
    val username: String?,
    val hasPassword: Boolean,
    val useTls: Boolean,
    val pinnedCertSha256: String?,
    val rootDir: String,
    val latin1: Boolean,
    val enabled: Boolean,
    val cleartextAcknowledged: Boolean,
) {
    val isAnonymous: Boolean get() = username.isNullOrBlank()
    val label: String get() = name.ifBlank { host }

    /** Credentials over plain FTP travel unencrypted. */
    val sendsCredentialsInClear: Boolean get() = !useTls && !isAnonymous
}

/** Edits from the server form. `password == null` keeps the stored password. */
data class FtpServerDraft(
    val id: Long? = null,
    val name: String,
    val host: String,
    val port: Int = 21,
    val username: String?,
    val password: String?,
    val clearPassword: Boolean = false,
    val useTls: Boolean,
    val pinnedCertSha256: String? = null,
    val rootDir: String = "/",
    val latin1: Boolean = false,
    val enabled: Boolean = true,
    val cleartextAcknowledged: Boolean = false,
)

class FtpServerRepository(private val dao: FtpServerDao, private val cipher: SecretCipher) {
    val servers: Flow<List<FtpServer>> = dao.observeAll().map { rows -> rows.map(::toModel) }

    suspend fun get(id: Long): FtpServer? = dao.get(id)?.let(::toModel)

    suspend fun save(draft: FtpServerDraft): Long {
        val now = System.currentTimeMillis()
        val existing = draft.id?.let { dao.get(it) }
        val cipherText = when {
            draft.clearPassword || draft.username.isNullOrBlank() -> null
            draft.password != null -> io { cipher.encrypt(draft.password) }
            else -> existing?.passwordCipher
        }
        val entity = FtpServerEntity(
            id = existing?.id ?: 0,
            name = draft.name.trim(),
            host = draft.host.trim(),
            port = draft.port,
            username = draft.username?.trim()?.takeIf { it.isNotEmpty() },
            passwordCipher = cipherText,
            useTls = draft.useTls,
            pinnedCertSha256 = draft.pinnedCertSha256?.takeIf { it.isNotBlank() },
            rootDir = normaliseDir(draft.rootDir),
            encoding = if (draft.latin1) "latin1" else "utf8",
            enabled = draft.enabled,
            cleartextAcknowledged = draft.cleartextAcknowledged,
            createdAt = existing?.createdAt ?: now,
            updatedAt = now,
        )
        return if (existing == null) dao.insert(entity) else entity.id.also { dao.update(entity) }
    }

    suspend fun setEnabled(id: Long, enabled: Boolean) {
        val existing = dao.get(id) ?: return
        dao.update(existing.copy(enabled = enabled, updatedAt = System.currentTimeMillis()))
    }

    suspend fun setDefaultDirectory(id: Long, dir: String) {
        val existing = dao.get(id) ?: return
        dao.update(existing.copy(rootDir = normaliseDir(dir), updatedAt = System.currentTimeMillis()))
    }

    suspend fun pinCertificate(id: Long, sha256: String) {
        val existing = dao.get(id) ?: return
        dao.update(existing.copy(pinnedCertSha256 = sha256, updatedAt = System.currentTimeMillis()))
    }

    suspend fun delete(id: Long) = dao.delete(id)

    /**
     * Builds the per-call native configuration, decrypting the password only now. Returns
     * null when the stored password can no longer be decrypted (for example after the
     * Keystore was reset); the user must then re-enter it.
     */
    suspend fun connectionConfig(id: Long, timeoutSecs: Int = 15): FtpServerConfig? {
        val entity = dao.get(id) ?: return null
        val password = entity.passwordCipher?.let { io { cipher.decrypt(it) } ?: return null }
        return configFor(entity, password, timeoutSecs)
    }

    companion object {
        fun configFor(entity: FtpServerEntity, password: String?, timeoutSecs: Int = 15) = FtpServerConfig(
            host = entity.host,
            port = entity.port.toUShort(),
            username = entity.username,
            password = password,
            useTls = entity.useTls,
            pinnedCertSha256 = entity.pinnedCertSha256,
            rootDir = entity.rootDir,
            encoding = if (entity.encoding == "latin1") FtpEncoding.LATIN1 else FtpEncoding.UTF8,
            timeoutSecs = timeoutSecs.toUInt(),
        )

        /** Config for testing an unsaved form. */
        fun configFor(draft: FtpServerDraft, timeoutSecs: Int = 15) = FtpServerConfig(
            host = draft.host.trim(),
            port = draft.port.toUShort(),
            username = draft.username?.trim()?.takeIf { it.isNotEmpty() },
            password = draft.password,
            useTls = draft.useTls,
            pinnedCertSha256 = draft.pinnedCertSha256,
            rootDir = normaliseDir(draft.rootDir),
            encoding = if (draft.latin1) FtpEncoding.LATIN1 else FtpEncoding.UTF8,
            timeoutSecs = timeoutSecs.toUInt(),
        )

        fun normaliseDir(dir: String): String {
            val trimmed = dir.trim().ifEmpty { "/" }
            return if (trimmed.startsWith("/")) trimmed else "/$trimmed"
        }

        private fun toModel(entity: FtpServerEntity) = FtpServer(
            id = entity.id,
            name = entity.name,
            host = entity.host,
            port = entity.port,
            username = entity.username,
            hasPassword = entity.passwordCipher != null,
            useTls = entity.useTls,
            pinnedCertSha256 = entity.pinnedCertSha256,
            rootDir = entity.rootDir,
            latin1 = entity.encoding == "latin1",
            enabled = entity.enabled,
            cleartextAcknowledged = entity.cleartextAcknowledged,
        )
    }
}
