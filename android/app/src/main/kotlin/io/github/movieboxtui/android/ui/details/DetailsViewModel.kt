package io.github.movieboxtui.android.ui.details

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.movieboxtui.android.AppContainer
import io.github.movieboxtui.android.navigation.DetailsRoute
import io.github.movieboxtui.android.player.EpisodeRef
import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.core.ffi.HistoryEntry
import io.github.movieboxtui.core.ffi.MediaCard
import io.github.movieboxtui.core.ffi.MediaDetailsInfo
import io.github.movieboxtui.core.ffi.MediaKind
import io.github.movieboxtui.core.ffi.StreamOption
import io.github.movieboxtui.core.ffi.StreamQuery
import io.github.movieboxtui.core.ffi.providerFromKey
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.repo.userMessage
import io.github.movieboxtui.downloads.TitleDownload
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class StreamsState(
    val loading: Boolean = false,
    val options: List<StreamOption> = emptyList(),
    val error: String? = null,
    val season: Int = 0,
    val episode: Int = 0,
)

data class DetailsUiState(
    val loading: Boolean = true,
    val details: MediaDetailsInfo? = null,
    val error: String? = null,
    /** Selected language variant (MovieBox dub id); defaults to the title itself. */
    val variantId: String? = null,
    val season: Int = 1,
    val favorite: Boolean = false,
    val streams: StreamsState = StreamsState(),
    val message: String? = null,
)

class DetailsViewModel(private val container: AppContainer, private val route: DetailsRoute) : ViewModel() {
    private val provider = providerFromKey(route.provider)
    private val _state = MutableStateFlow(DetailsUiState())
    val state: StateFlow<DetailsUiState> = _state.asStateFlow()
    private var streamsJob: Job? = null

    /** History entry for this title (resume point / last episode). */
    val historyEntry: StateFlow<HistoryEntry?> = container.library.history
        .map { list -> list.firstOrNull { it.id == route.id && it.providerKey == route.provider } }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    init {
        load(force = false)
    }

    fun load(force: Boolean) {
        if (provider == null) {
            _state.update { it.copy(loading = false, error = "Unknown provider.") }
            return
        }
        _state.update { it.copy(loading = it.details == null, error = null) }
        viewModelScope.launch {
            attempt { container.catalog.details(provider, route.id, force) }
                .onSuccess { details ->
                    val firstSeason = details.seasons.firstOrNull()?.number?.toInt() ?: 1
                    _state.update {
                        it.copy(loading = false, details = details, variantId = it.variantId ?: details.id, season = if (it.details == null) firstSeason else it.season)
                    }
                    attempt { container.library.isFavorite(card(details)) }.onSuccess { fav -> _state.update { it.copy(favorite = fav) } }
                    if (details.kind == MediaKind.MOVIE) loadStreams(0, 0)
                }
                .onFailure { e -> _state.update { it.copy(loading = false, error = e.userMessage()) } }
        }
    }

    fun selectSeason(season: Int) = _state.update { it.copy(season = season) }

    fun selectVariant(id: String) {
        _state.update { it.copy(variantId = id) }
        val d = _state.value.details ?: return
        if (d.kind == MediaKind.MOVIE) loadStreams(0, 0, force = true)
    }

    fun loadStreams(season: Int, episode: Int, force: Boolean = false) {
        val details = _state.value.details ?: return
        val p = provider ?: return
        streamsJob?.cancel()
        _state.update { it.copy(streams = StreamsState(loading = true, season = season, episode = episode)) }
        streamsJob = viewModelScope.launch {
            val query = StreamQuery(
                provider = p,
                id = _state.value.variantId ?: details.id,
                season = season.toUInt(),
                episode = episode.toUInt(),
                title = details.title,
                siblingIds = details.siblingIds,
                forceRefresh = force,
            )
            attempt { container.catalog.streams(query) }
                .onSuccess { options -> _state.update { it.copy(streams = StreamsState(options = options, season = season, episode = episode)) } }
                .onFailure { e -> _state.update { it.copy(streams = StreamsState(error = e.userMessage(), season = season, episode = episode)) } }
        }
    }

    fun toggleFavorite() {
        val details = _state.value.details ?: return
        viewModelScope.launch {
            attempt { container.library.setFavorite(card(details), !_state.value.favorite) }
                .onSuccess { fav -> _state.update { it.copy(favorite = fav, message = if (fav) "Added to favorites" else "Removed from favorites") } }
        }
    }

    fun consumeMessage() = _state.update { it.copy(message = null) }

    fun playbackRequest(season: Int, episode: Int, stream: StreamOption? = null): PlaybackRequest? {
        val details = _state.value.details ?: return null
        val episodes = details.seasons.flatMap { s -> s.episodes.map { EpisodeRef(it.season.toInt(), it.number.toInt(), it.title) } }
        return PlaybackRequest(
            kind = PlaybackRequest.Kind.TITLE,
            title = details.title,
            provider = route.provider,
            id = _state.value.variantId ?: details.id,
            series = details.kind == MediaKind.SERIES,
            year = details.year,
            posterUrl = details.posterUrl ?: route.poster,
            season = season,
            episode = episode,
            streamHandle = stream?.handle,
            siblingIds = details.siblingIds,
            episodes = episodes,
        )
    }

    fun download(season: Int, episode: Int, stream: StreamOption?) {
        val details = _state.value.details ?: return
        viewModelScope.launch {
            val settings = container.settings.current()
            val episodeTitle = details.seasons.firstOrNull { it.number.toInt() == season }?.episodes?.firstOrNull { it.number.toInt() == episode }?.title
            container.downloadScheduler.enqueue(
                TitleDownload(
                    providerKey = route.provider,
                    subjectId = _state.value.variantId ?: details.id,
                    title = details.title,
                    series = details.kind == MediaKind.SERIES,
                    year = details.year,
                    posterUrl = details.posterUrl ?: route.poster,
                    season = season,
                    episode = episode,
                    episodeTitle = episodeTitle,
                    qualityLabel = stream?.quality,
                    preferredHeight = stream?.height?.toInt() ?: settings.defaultQuality.maxHeight,
                    releaseFilename = stream?.filename,
                    subtitleLanguage = settings.subtitleLanguage.takeIf { settings.subtitlesByDefault },
                ),
            )
            _state.update { it.copy(message = "Added to downloads") }
        }
    }

    fun downloadSeason(season: Int) {
        val details = _state.value.details ?: return
        val episodes = details.seasons.firstOrNull { it.number.toInt() == season }?.episodes.orEmpty()
        if (episodes.isEmpty()) return
        viewModelScope.launch {
            val settings = container.settings.current()
            container.downloadScheduler.enqueueAll(
                episodes.map { ep ->
                    TitleDownload(
                        providerKey = route.provider,
                        subjectId = _state.value.variantId ?: details.id,
                        title = details.title,
                        series = true,
                        year = details.year,
                        posterUrl = details.posterUrl ?: route.poster,
                        season = season,
                        episode = ep.number.toInt(),
                        episodeTitle = ep.title,
                        qualityLabel = null,
                        preferredHeight = settings.defaultQuality.maxHeight,
                        releaseFilename = null,
                        subtitleLanguage = settings.subtitleLanguage.takeIf { settings.subtitlesByDefault },
                    )
                },
            )
            _state.update { it.copy(message = "Queued ${episodes.size} episodes") }
        }
    }

    suspend fun preferredHeight(): Int? = container.settings.settings.first().defaultQuality.maxHeight

    private fun card(details: MediaDetailsInfo) = MediaCard(
        provider = details.provider,
        id = details.id,
        title = details.title,
        kind = details.kind,
        year = details.year,
        posterUrl = details.posterUrl ?: route.poster,
        backdropUrl = null,
        seasonCount = details.seasons.size.toUInt(),
        genre = details.genres.joinToString().ifBlank { null },
        rating = details.imdbRating,
    )
}
