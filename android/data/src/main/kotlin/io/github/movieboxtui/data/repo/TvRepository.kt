package io.github.movieboxtui.data.repo

import io.github.movieboxtui.core.ffi.EpgProgramme
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.core.ffi.TvChannel
import io.github.movieboxtui.core.ffi.TvPlaylistContent
import io.github.movieboxtui.data.db.TvDao
import io.github.movieboxtui.data.db.TvFavoriteEntity
import io.github.movieboxtui.data.db.TvRecentEntity
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File
import java.io.InputStream

/**
 * Live TV. Playlist sources live in the shared `tv_config.json` (same format as the TUI);
 * favourite and recent channels are Android-only (Room).
 */
class TvRepository(
    private val core: MovieBoxCore,
    private val dao: TvDao,
    private val importDir: File,
) {
    private val _playlists = MutableStateFlow<List<String>>(emptyList())
    val playlists = _playlists.asStateFlow()
    val favorites: Flow<List<TvFavoriteEntity>> = dao.observeFavorites()
    val recents: Flow<List<TvRecentEntity>> = dao.observeRecents(20)

    suspend fun refreshPlaylists(): List<String> = io { core.tvPlaylists() }.also { _playlists.value = it }

    suspend fun addRemote(url: String): List<String> = io { core.addTvPlaylist(url.trim()) }.also { _playlists.value = it }

    /**
     * Imports a playlist picked with the Storage Access Framework: the content is copied into
     * app storage so it keeps working without a persisted URI permission.
     */
    suspend fun importLocal(displayName: String, open: () -> InputStream): List<String> {
        val target = io {
            importDir.mkdirs()
            val safe = displayName.replace(Regex("[^A-Za-z0-9._ -]"), "_").take(80).ifBlank { "playlist" }
            val base = if (safe.endsWith(".m3u", true) || safe.endsWith(".m3u8", true)) safe else "$safe.m3u"
            var file = File(importDir, base)
            var n = 1
            while (file.exists()) file = File(importDir, "${n++}-$base")
            open().use { input ->
                file.outputStream().use { out ->
                    val copied = input.copyTo(out)
                    require(copied in 1..MAX_IMPORT_BYTES) { "The file is empty or larger than 15 MB." }
                }
            }
            file
        }
        return try {
            io { core.addTvPlaylist(target.absolutePath) }.also { _playlists.value = it }
        } catch (e: Throwable) {
            target.delete()
            throw e
        }
    }

    suspend fun remove(source: String): List<String> {
        val updated = io { core.removeTvPlaylist(source) }
        dao.removeFavoritesForPlaylist(source)
        dao.removeRecentsForPlaylist(source)
        io { if (source.startsWith(importDir.absolutePath)) File(source).delete() }
        _playlists.value = updated
        return updated
    }

    suspend fun channels(source: String, forceRefresh: Boolean): TvPlaylistContent = core.tvChannels(source, forceRefresh)

    suspend fun epg(epgUrl: String, channelIds: List<String>, fromSecs: Long, toSecs: Long, forceRefresh: Boolean = false): List<EpgProgramme> =
        core.tvEpg(epgUrl, channelIds, fromSecs, toSecs, forceRefresh)

    suspend fun setFavorite(playlist: String, channel: TvChannel, favorite: Boolean) {
        if (favorite) {
            dao.addFavorite(
                TvFavoriteEntity(playlist, channel.id, channel.name, channel.logoUrl, channel.group, channel.streamUrl, System.currentTimeMillis()),
            )
        } else {
            dao.removeFavorite(playlist, channel.id)
        }
    }

    suspend fun markWatched(playlist: String, channel: TvChannel) {
        dao.addRecent(TvRecentEntity(playlist, channel.id, channel.name, channel.logoUrl, channel.group, channel.streamUrl, System.currentTimeMillis()))
        dao.trimRecents(20)
    }

    private companion object {
        const val MAX_IMPORT_BYTES = 15L * 1024 * 1024
    }
}
