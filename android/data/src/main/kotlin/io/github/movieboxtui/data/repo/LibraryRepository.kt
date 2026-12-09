package io.github.movieboxtui.data.repo

import io.github.movieboxtui.core.ffi.FavoriteEntry
import io.github.movieboxtui.core.ffi.HistoryEntry
import io.github.movieboxtui.core.ffi.MediaCard
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.core.ffi.WatchTarget
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.map

/**
 * Favorites and watch history. The data and its rules (identity matching, de-duplication,
 * the 90 % completion rule) live in Rust; this class adds change notification for the UI.
 */
class LibraryRepository(private val core: MovieBoxCore) {
    private val version = MutableStateFlow(0)

    val favorites: Flow<List<FavoriteEntry>> = version.map { io { core.favorites() } }
    val history: Flow<List<HistoryEntry>> = version.map { io { core.watchHistory() } }
    val continueWatching: Flow<List<HistoryEntry>> = version.map { io { core.continueWatching(12u) } }

    fun invalidate() {
        version.value++
    }

    suspend fun isFavorite(card: MediaCard): Boolean = io { core.isFavorite(card) }

    suspend fun setFavorite(card: MediaCard, favorite: Boolean): Boolean =
        io { core.setFavorite(card, favorite) }.also { invalidate() }

    suspend fun resumePosition(target: WatchTarget): Long? = io { core.resumePosition(target)?.toLong() }

    suspend fun recordStart(target: WatchTarget, positionSecs: Long) {
        io { core.recordPlaybackStart(target, positionSecs.coerceAtLeast(0).toULong()) }
        invalidate()
    }

    /** Returns true once the title counts as watched. */
    suspend fun recordProgress(target: WatchTarget, positionSecs: Long, durationSecs: Long?, finished: Boolean): Boolean =
        io {
            core.recordPlaybackProgress(
                target,
                positionSecs.coerceAtLeast(0).toULong(),
                durationSecs?.takeIf { it > 0 }?.toULong(),
                finished,
            )
        }.also { invalidate() }

    suspend fun isWatched(target: WatchTarget): Boolean =
        io { core.isWatched(target.provider, target.id, target.season, target.episode) }

    suspend fun removeHistory(entry: HistoryEntry) {
        io { core.removeHistoryEntry(entry.providerKey, entry.id, entry.season, entry.episode) }
        invalidate()
    }

    suspend fun clearHistory() {
        io { core.clearHistory() }
        invalidate()
    }

    suspend fun clearFavorites() {
        io { core.clearFavorites() }
        invalidate()
    }
}
