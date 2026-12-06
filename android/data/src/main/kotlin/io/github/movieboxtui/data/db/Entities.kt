package io.github.movieboxtui.data.db

import androidx.room.ColumnInfo
import androidx.room.Entity
import androidx.room.Index
import androidx.room.PrimaryKey

/**
 * A queued, running or finished download. States are stored as enum *names* so new states
 * can be added without a schema change.
 */
@Entity(
    tableName = "downloads",
    indices = [
        Index("state"),
        Index(value = ["provider_key", "subject_id", "season", "episode"]),
    ],
)
data class DownloadEntity(
    @PrimaryKey(autoGenerate = true) val id: Long = 0,
    /** `provider` (catalog title) or `ftp` (a file on a configured FTP server). Added in v2. */
    @ColumnInfo(name = "source_type", defaultValue = "provider") val sourceType: String = SOURCE_PROVIDER,
    /** FTP server row id for `ftp` downloads. Added in v2. */
    @ColumnInfo(name = "ftp_server_id") val ftpServerId: Long? = null,
    /** Remote path for `ftp` downloads. Added in v2. */
    @ColumnInfo(name = "remote_path") val remotePath: String? = null,
    @ColumnInfo(name = "provider_key") val providerKey: String,
    @ColumnInfo(name = "subject_id") val subjectId: String,
    val title: String,
    @ColumnInfo(name = "media_kind") val mediaKind: String,
    val year: String?,
    @ColumnInfo(name = "poster_url") val posterUrl: String?,
    val season: Int,
    val episode: Int,
    @ColumnInfo(name = "episode_title") val episodeTitle: String?,
    @ColumnInfo(name = "quality_label") val qualityLabel: String?,
    @ColumnInfo(name = "preferred_height") val preferredHeight: Int?,
    @ColumnInfo(name = "release_filename") val releaseFilename: String?,
    @ColumnInfo(name = "subtitle_language") val subtitleLanguage: String?,
    val state: String,
    @ColumnInfo(name = "bytes_downloaded") val bytesDownloaded: Long,
    @ColumnInfo(name = "bytes_total") val bytesTotal: Long?,
    @ColumnInfo(name = "file_path") val filePath: String?,
    @ColumnInfo(name = "exported_uri") val exportedUri: String?,
    @ColumnInfo(name = "subtitle_path") val subtitlePath: String?,
    @ColumnInfo(name = "error_message") val errorMessage: String?,
    @ColumnInfo(name = "created_at") val createdAt: Long,
    @ColumnInfo(name = "updated_at") val updatedAt: Long,
) {
    companion object {
        const val SOURCE_PROVIDER = "provider"
        const val SOURCE_FTP = "ftp"
    }
}

@Entity(tableName = "search_history", indices = [Index(value = ["query"], unique = true)])
data class SearchHistoryEntity(
    @PrimaryKey(autoGenerate = true) val id: Long = 0,
    val query: String,
    @ColumnInfo(name = "searched_at") val searchedAt: Long,
)

@Entity(tableName = "tv_favorites", primaryKeys = ["playlist", "channel_id"])
data class TvFavoriteEntity(
    val playlist: String,
    @ColumnInfo(name = "channel_id") val channelId: String,
    val name: String,
    @ColumnInfo(name = "logo_url") val logoUrl: String?,
    @ColumnInfo(name = "group_title") val groupTitle: String,
    @ColumnInfo(name = "stream_url") val streamUrl: String,
    @ColumnInfo(name = "added_at") val addedAt: Long,
)

@Entity(tableName = "tv_recents", primaryKeys = ["playlist", "channel_id"])
data class TvRecentEntity(
    val playlist: String,
    @ColumnInfo(name = "channel_id") val channelId: String,
    val name: String,
    @ColumnInfo(name = "logo_url") val logoUrl: String?,
    @ColumnInfo(name = "group_title") val groupTitle: String,
    @ColumnInfo(name = "stream_url") val streamUrl: String,
    @ColumnInfo(name = "watched_at") val watchedAt: Long,
)

/**
 * A user-configured FTP/FTPS server. Added in v2. The password is stored only as
 * Android-Keystore AES-GCM ciphertext (`password_cipher`); it is never stored in plain text.
 */
@Entity(tableName = "ftp_servers")
data class FtpServerEntity(
    @PrimaryKey(autoGenerate = true) val id: Long = 0,
    val name: String,
    val host: String,
    val port: Int,
    val username: String?,
    @ColumnInfo(name = "password_cipher") val passwordCipher: String?,
    @ColumnInfo(name = "use_tls") val useTls: Boolean,
    @ColumnInfo(name = "pinned_cert_sha256") val pinnedCertSha256: String?,
    @ColumnInfo(name = "root_dir") val rootDir: String,
    val encoding: String,
    val enabled: Boolean,
    /** The user confirmed the warning about sending credentials without encryption. */
    @ColumnInfo(name = "cleartext_acknowledged") val cleartextAcknowledged: Boolean,
    @ColumnInfo(name = "created_at") val createdAt: Long,
    @ColumnInfo(name = "updated_at") val updatedAt: Long,
)
