package io.github.movieboxtui.data.repo

import io.github.movieboxtui.core.ffi.HomeSection
import io.github.movieboxtui.core.ffi.HttpHeader
import io.github.movieboxtui.core.ffi.MediaCard
import io.github.movieboxtui.core.ffi.MediaDetailsInfo
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.core.ffi.PlaybackSession
import io.github.movieboxtui.core.ffi.ProviderId
import io.github.movieboxtui.core.ffi.ProviderInfo
import io.github.movieboxtui.core.ffi.StreamOption
import io.github.movieboxtui.core.ffi.StreamQuery
import io.github.movieboxtui.core.ffi.SubtitleTrack
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Catalog access (home, search, details, streams) through the native engine. */
class CatalogRepository(private val core: MovieBoxCore) {
    private val _providers = MutableStateFlow<List<ProviderInfo>>(emptyList())
    val providers: StateFlow<List<ProviderInfo>> = _providers.asStateFlow()

    suspend fun refreshProviders(): List<ProviderInfo> = io { core.providers() }.also { _providers.value = it }

    suspend fun setProviderEnabled(provider: ProviderId, enabled: Boolean) {
        io { core.setProviderEnabled(provider, enabled) }
        refreshProviders()
    }

    suspend fun home(forceRefresh: Boolean): List<HomeSection> = core.homeSections(1u, forceRefresh)

    suspend fun suggest(query: String): List<String> = core.suggest(query)

    suspend fun search(provider: ProviderId, query: String, page: Int = 1): List<MediaCard> =
        core.search(provider, query, page.coerceAtLeast(1).toUInt())

    suspend fun details(provider: ProviderId, id: String, forceRefresh: Boolean = false): MediaDetailsInfo =
        core.details(provider, id, forceRefresh)

    suspend fun streams(query: StreamQuery): List<StreamOption> = core.streams(query)

    suspend fun subtitles(handle: String): List<SubtitleTrack> = core.subtitles(handle)

    suspend fun fetchSubtitle(handle: String, track: SubtitleTrack): String = core.fetchSubtitle(handle, track)

    suspend fun openPlayback(handle: String): PlaybackSession = core.openPlayback(handle)

    suspend fun openUrl(url: String, headers: List<Pair<String, String>> = emptyList()): PlaybackSession =
        core.openUrlPlayback(url, headers.map { HttpHeader(it.first, it.second) })

    suspend fun cacheSize(): Long = core.cacheSizeBytes().toLong()

    suspend fun clearCache() = core.clearCache()

    fun logFilePath(): String? = core.logFilePath()

    companion object {
        /** Picks the stream closest to the preferred height (highest at or below it). */
        fun pickStream(options: List<StreamOption>, preferredHeight: Int?): StreamOption? {
            if (options.isEmpty()) return null
            if (preferredHeight == null) return options.maxByOrNull { it.height?.toInt() ?: 0 } ?: options.first()
            return options.filter { (it.height?.toInt() ?: 0) in 1..preferredHeight }.maxByOrNull { it.height!!.toInt() }
                ?: options.firstOrNull { it.height == null }
                ?: options.minByOrNull { it.height?.toInt() ?: Int.MAX_VALUE }
        }

        /**
         * Every option, preferred first: [first] (or [pickStream]'s pick), then the qualities
         * below it (best first, same height in list order), then the ones above it (closest
         * first). Used to fall back when the preferred stream is only a short sample.
         */
        fun preferenceOrder(options: List<StreamOption>, preferredHeight: Int?, first: StreamOption? = null): List<StreamOption> {
            val head = first ?: pickStream(options, preferredHeight) ?: return emptyList()
            val limit = head.height?.toInt() ?: 0
            val rest = options.filter { it.handle != head.handle }
            val lower = rest.filter { (it.height?.toInt() ?: 0) <= limit }.sortedByDescending { it.height?.toInt() ?: 0 }
            val higher = rest.filter { (it.height?.toInt() ?: 0) > limit }.sortedBy { it.height?.toInt() ?: 0 }
            return listOf(head) + lower + higher
        }
    }
}
