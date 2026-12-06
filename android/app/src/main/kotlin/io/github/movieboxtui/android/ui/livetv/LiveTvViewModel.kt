package io.github.movieboxtui.android.ui.livetv

import android.net.Uri
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.movieboxtui.android.AppContainer
import io.github.movieboxtui.core.ffi.EpgProgramme
import io.github.movieboxtui.core.ffi.TvChannel
import io.github.movieboxtui.data.db.TvFavoriteEntity
import io.github.movieboxtui.data.db.TvRecentEntity
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.repo.userMessage
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class LiveTvState(
    val playlists: List<String> = emptyList(),
    val selected: String? = null,
    val loading: Boolean = false,
    val error: String? = null,
    val channels: List<TvChannel> = emptyList(),
    val epgUrl: String? = null,
    val epg: Map<String, List<EpgProgramme>> = emptyMap(),
    val group: String? = null,
    val query: String = "",
    val message: String? = null,
) {
    val groups: List<String> get() = channels.map { it.group }.distinct().sorted()
    val visible: List<TvChannel>
        get() = channels.filter { c ->
            (group == null || c.group == group) && (query.isBlank() || c.name.contains(query, ignoreCase = true))
        }
}

class LiveTvViewModel(private val container: AppContainer) : ViewModel() {
    private val _state = MutableStateFlow(LiveTvState())
    val state: StateFlow<LiveTvState> = _state.asStateFlow()
    val favorites: StateFlow<List<TvFavoriteEntity>> = container.tv.favorites.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())
    val recents: StateFlow<List<TvRecentEntity>> = container.tv.recents.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())
    private var loadJob: Job? = null

    init {
        viewModelScope.launch {
            val playlists = attempt { container.tv.refreshPlaylists() }.getOrDefault(emptyList())
            _state.update { it.copy(playlists = playlists) }
            playlists.firstOrNull()?.let { select(it) }
        }
    }

    fun select(source: String, force: Boolean = false) {
        loadJob?.cancel()
        _state.update { it.copy(selected = source, loading = true, error = null, group = null, epg = emptyMap()) }
        loadJob = viewModelScope.launch {
            attempt { container.tv.channels(source, force) }
                .onSuccess { content ->
                    _state.update { it.copy(loading = false, channels = content.channels, epgUrl = content.epgUrl) }
                    content.epgUrl?.let { loadEpg(it, content.channels) }
                }
                .onFailure { e -> _state.update { it.copy(loading = false, channels = emptyList(), error = e.userMessage()) } }
        }
    }

    private suspend fun loadEpg(url: String, channels: List<TvChannel>) {
        val now = System.currentTimeMillis() / 1000
        val ids = channels.map { it.id }.distinct().take(MAX_EPG_CHANNELS)
        attempt { container.tv.epg(url, ids, now - 30 * 60, now + 6 * 3600) }
            .onSuccess { programmes -> _state.update { it.copy(epg = programmes.groupBy { p -> p.channelId }) } }
    }

    fun addUrl(url: String) = viewModelScope.launch {
        attempt { container.tv.addRemote(url) }
            .onSuccess { list -> _state.update { it.copy(playlists = list) }; select(url.trim()) }
            .onFailure { e -> _state.update { it.copy(message = e.userMessage()) } }
    }

    fun importFile(name: String, uri: Uri, open: (Uri) -> java.io.InputStream?) = viewModelScope.launch {
        attempt { container.tv.importLocal(name) { open(uri) ?: error("The file could not be opened.") } }
            .onSuccess { list -> _state.update { it.copy(playlists = list) }; list.lastOrNull()?.let { select(it) } }
            .onFailure { e -> _state.update { it.copy(message = e.userMessage()) } }
    }

    fun remove(source: String) = viewModelScope.launch {
        attempt { container.tv.remove(source) }.onSuccess { list ->
            _state.update { LiveTvState(playlists = list) }
            list.firstOrNull()?.let { select(it) }
        }
    }

    fun setGroup(group: String?) = _state.update { it.copy(group = group) }
    fun setQuery(query: String) = _state.update { it.copy(query = query) }
    fun consumeMessage() = _state.update { it.copy(message = null) }

    fun toggleFavorite(channel: TvChannel, favorite: Boolean) {
        val playlist = _state.value.selected ?: return
        viewModelScope.launch { container.tv.setFavorite(playlist, channel, favorite) }
    }

    fun markWatched(channel: TvChannel) {
        val playlist = _state.value.selected ?: return
        viewModelScope.launch { container.tv.markWatched(playlist, channel) }
    }

    private companion object {
        const val MAX_EPG_CHANNELS = 500
    }
}
