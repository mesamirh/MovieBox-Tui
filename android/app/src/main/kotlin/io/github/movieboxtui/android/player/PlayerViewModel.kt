package io.github.movieboxtui.android.player

import android.net.Uri
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.movieboxtui.android.AppContainer
import io.github.movieboxtui.core.ffi.CoreException
import io.github.movieboxtui.core.ffi.MediaKind
import io.github.movieboxtui.core.ffi.PlaybackSession
import io.github.movieboxtui.core.ffi.StreamOption
import io.github.movieboxtui.core.ffi.StreamQuery
import io.github.movieboxtui.core.ffi.SubtitleTrack
import io.github.movieboxtui.core.ffi.WatchTarget
import io.github.movieboxtui.core.ffi.providerFromKey
import io.github.movieboxtui.data.repo.CatalogRepository
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.repo.userMessage
import io.github.movieboxtui.player.ExternalPlayer
import io.github.movieboxtui.player.LocalSubtitle
import io.github.movieboxtui.player.PlaybackSpec
import io.github.movieboxtui.player.PlayerPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.io.File

data class PlayerUi(
    val loading: Boolean = true,
    val error: String? = null,
    val spec: PlaybackSpec? = null,
    /** Bumped whenever the player must (re)load [spec]. */
    val version: Int = 0,
    val seekable: Boolean = true,
    val streams: List<StreamOption> = emptyList(),
    val currentStream: StreamOption? = null,
    val subtitles: List<SubtitleTrack> = emptyList(),
    val activeSubtitle: SubtitleTrack? = null,
    val message: String? = null,
    val preferences: PlayerPreferences = PlayerPreferences(null, null),
    /** Neighbouring episodes for the player's previous/next buttons (series only). */
    val previousEpisode: EpisodeRef? = null,
    val nextEpisode: EpisodeRef? = null,
    val autoPlayNext: Boolean = true,
)

class PlayerViewModel(private val container: AppContainer, initial: PlaybackRequest) : ViewModel() {
    var request: PlaybackRequest = initial
        private set
    private val _ui = MutableStateFlow(PlayerUi())
    val ui: StateFlow<PlayerUi> = _ui.asStateFlow()
    private var session: PlaybackSession? = null
    private var subtitlePaths = mutableMapOf<String, String>()

    init {
        load(request)
    }

    private val target: WatchTarget?
        get() {
            val provider = request.provider?.let(::providerFromKey) ?: return null
            val id = request.id ?: return null
            return WatchTarget(
                provider = provider,
                id = id,
                title = request.title,
                kind = if (request.series) MediaKind.SERIES else MediaKind.MOVIE,
                year = request.year,
                posterUrl = request.posterUrl,
                season = if (request.series) request.season.toUInt() else 0u,
                episode = if (request.series) request.episode.toUInt() else 0u,
                streamFilename = _ui.value.currentStream?.filename,
            )
        }

    fun load(next: PlaybackRequest) {
        request = next
        replaceSession(null)
        subtitlePaths.clear()
        _ui.update { PlayerUi(version = it.version) }
        viewModelScope.launch {
            val settings = container.settings.current()
            val prefs = PlayerPreferences(
                preferredSubtitleLanguage = settings.subtitleLanguage.takeIf { settings.subtitlesByDefault },
                maxVideoHeight = null,
                playbackSpeed = settings.defaultPlaybackSpeed,
            )
            ensureEpisodeList()
            attempt { prepare(settings.defaultQuality.maxHeight, settings.resumePlayback, settings.subtitlesByDefault, settings.subtitleLanguage) }
                .onSuccess { prepared ->
                    _ui.update {
                        prepared.copy(
                            loading = false,
                            preferences = prefs,
                            version = it.version + 1,
                            previousEpisode = request.previousEpisode(),
                            nextEpisode = request.nextEpisode(),
                            autoPlayNext = settings.autoPlayNextEpisode,
                        )
                    }
                }
                .onFailure { e -> _ui.update { it.copy(loading = false, error = e.userMessage()) } }
        }
    }

    /**
     * Episodes opened from "Continue watching" carry no episode list; fetch the (cached) series
     * details so previous/next and auto-play work there too. Best effort: playback does not
     * depend on it.
     */
    private suspend fun ensureEpisodeList() {
        if (request.kind != PlaybackRequest.Kind.TITLE || !request.series || request.episodes.isNotEmpty()) return
        val provider = request.provider?.let(::providerFromKey) ?: return
        val id = request.id ?: return
        attempt { container.catalog.details(provider, id) }.onSuccess { details ->
            request = request.copy(
                episodes = details.seasons.flatMap { s -> s.episodes.map { EpisodeRef(it.season.toInt(), it.number.toInt(), it.title) } },
                siblingIds = request.siblingIds.ifEmpty { details.siblingIds },
            )
        }
    }

    private suspend fun prepare(preferredHeight: Int?, resume: Boolean, subtitlesOn: Boolean, language: String): PlayerUi = when (request.kind) {
        PlaybackRequest.Kind.TITLE -> prepareTitle(preferredHeight, resume, subtitlesOn, language)
        PlaybackRequest.Kind.URL -> {
            val s = container.catalog.openUrl(request.url ?: error("Missing stream address."))
            replaceSession(s)
            PlayerUi(spec = spec(s, emptyList(), 0))
        }
        PlaybackRequest.Kind.FTP -> {
            val id = request.ftpServerId ?: error("Missing FTP server.")
            val config = container.ftpServers.connectionConfig(id) ?: error("Re-enter the password for this FTP server in Settings.")
            val s = container.core.ftpOpenPlayback(config, request.ftpPath ?: error("Missing file."))
            replaceSession(s)
            PlayerUi(
                spec = spec(s, emptyList(), 0),
                seekable = s.isSeekable(),
                message = if (s.isSeekable()) null else "This server can't seek; playback runs from the start. Download the file to skip around.",
            )
        }
        PlaybackRequest.Kind.LOCAL -> {
            val raw = request.localUri ?: error("Missing file.")
            val url = if (raw.startsWith("content:") || raw.startsWith("file:")) raw else Uri.fromFile(File(raw)).toString()
            val subs = request.localSubtitle?.takeIf { !it.startsWith("content:") && File(it).exists() }?.let {
                listOf(LocalSubtitle(it, "Subtitles", null, isDefault = subtitlesOn))
            }.orEmpty()
            val start = if (resume) target?.let { container.library.resumePosition(it) } ?: 0L else 0L
            target?.let { container.library.recordStart(it, start) }
            PlayerUi(spec = PlaybackSpec(url, null, emptyList(), null, request.title, request.subtitle, subs, start * 1000))
        }
    }

    private suspend fun prepareTitle(preferredHeight: Int?, resume: Boolean, subtitlesOn: Boolean, language: String): PlayerUi {
        val provider = request.provider?.let(::providerFromKey) ?: error("Unknown provider.")
        val query = StreamQuery(
            provider = provider,
            id = request.id ?: error("Missing title."),
            season = if (request.series) request.season.toUInt() else 0u,
            episode = if (request.series) request.episode.toUInt() else 0u,
            title = request.title,
            siblingIds = request.siblingIds,
            forceRefresh = false,
        )
        var streams = container.catalog.streams(query)
        var chosen = request.streamHandle?.let { h -> streams.firstOrNull { it.handle == h } }
            ?: CatalogRepository.pickStream(streams, preferredHeight)
            ?: throw CoreException.NotFound("No playable stream was found.")
        val s = try {
            container.catalog.openPlayback(chosen.handle)
        } catch (e: CoreException.NotFound) {
            streams = container.catalog.streams(query.copy(forceRefresh = true))
            chosen = CatalogRepository.pickStream(streams, chosen.height?.toInt() ?: preferredHeight) ?: throw e
            container.catalog.openPlayback(chosen.handle)
        }
        replaceSession(s)
        val start = if (resume) target?.let { container.library.resumePosition(it) } ?: 0L else 0L
        target?.let { container.library.recordStart(it, start) }

        var subtitles = emptyList<SubtitleTrack>()
        var active: SubtitleTrack? = null
        val local = mutableListOf<LocalSubtitle>()
        if (chosen.hasExternalSubtitles) {
            subtitles = attempt { container.catalog.subtitles(chosen.handle) }.getOrDefault(emptyList())
            if (subtitlesOn) {
                active = subtitles.firstOrNull { it.languageCode == language } ?: subtitles.firstOrNull { it.languageCode == "en" }?.takeIf { language == "en" }
                active?.let { track ->
                    attempt { fetchSubtitle(chosen, track) }.onSuccess { path ->
                        local += LocalSubtitle(path, track.label, track.languageCode, isDefault = true)
                    }
                }
            }
        }
        return PlayerUi(
            spec = spec(s, local, start * 1000),
            streams = streams,
            currentStream = chosen,
            subtitles = subtitles,
            activeSubtitle = active,
        )
    }

    private suspend fun fetchSubtitle(stream: StreamOption, track: SubtitleTrack): String =
        subtitlePaths[track.url] ?: container.catalog.fetchSubtitle(stream.handle, track).also { subtitlePaths[track.url] = it }

    private fun spec(s: PlaybackSession, subtitles: List<LocalSubtitle>, startMs: Long) = PlaybackSpec(
        url = s.url(),
        mimeType = s.mimeType(),
        headers = s.requestHeaders().map { it.name to it.value },
        headerHost = s.headerHost(),
        title = request.title,
        subtitle = request.subtitle ?: if (request.series && request.episode > 0) {
            PlaybackRequest.episodeLabel(request.season, request.episode, request.episodes.firstOrNull { it.season == request.season && it.episode == request.episode }?.title)
        } else {
            _ui.value.currentStream?.label
        },
        subtitles = subtitles,
        startPositionMs = startMs,
    )

    /** Switches to another quality, continuing from [positionMs]. */
    fun selectStream(option: StreamOption, positionMs: Long) {
        _ui.update { it.copy(loading = true) }
        viewModelScope.launch {
            attempt { container.catalog.openPlayback(option.handle) }
                .onSuccess { s ->
                    replaceSession(s)
                    val subs = _ui.value.spec?.subtitles.orEmpty()
                    _ui.update { it.copy(loading = false, currentStream = option, spec = spec(s, subs, positionMs), version = it.version + 1) }
                }
                .onFailure { e -> _ui.update { it.copy(loading = false, message = e.userMessage()) } }
        }
    }

    /** Side-loads a provider subtitle (or none), continuing from [positionMs]. */
    fun selectSubtitle(track: SubtitleTrack?, positionMs: Long) {
        val current = _ui.value
        val stream = current.currentStream ?: return
        val spec = current.spec ?: return
        viewModelScope.launch {
            if (track == null) {
                _ui.update { it.copy(activeSubtitle = null, spec = spec.copy(subtitles = emptyList(), startPositionMs = positionMs), version = it.version + 1) }
                return@launch
            }
            attempt { fetchSubtitle(stream, track) }
                .onSuccess { path ->
                    val subs = listOf(LocalSubtitle(path, track.label, track.languageCode, isDefault = true))
                    _ui.update { it.copy(activeSubtitle = track, spec = spec.copy(subtitles = subs, startPositionMs = positionMs), version = it.version + 1) }
                }
                .onFailure { e -> _ui.update { it.copy(message = e.userMessage()) } }
        }
    }

    fun onProgress(positionMs: Long, durationMs: Long, finished: Boolean = false) {
        val t = target ?: return
        if (positionMs <= 0 && !finished) return
        viewModelScope.launch {
            attempt { container.library.recordProgress(t, positionMs / 1000, durationMs.takeIf { it > 0 }?.div(1000), finished) }
        }
    }

    /** Called at the end of a title; returns true when the next episode started loading. */
    fun onEnded(durationMs: Long): Boolean {
        onProgress(durationMs, durationMs, finished = true)
        val next = request.nextEpisode()?.takeIf { _ui.value.autoPlayNext } ?: return false
        load(request.atEpisode(next))
        return true
    }

    /** Previous/next buttons: saves where the current episode was left, then opens [ref]. */
    fun playEpisode(ref: EpisodeRef, positionMs: Long, durationMs: Long) {
        onProgress(positionMs, durationMs)
        load(request.atEpisode(ref))
    }

    fun externalIntent() = _ui.value.spec?.let { ExternalPlayer.intent(it.url, it.mimeType, request.title, it.headers) }

    fun consumeMessage() = _ui.update { it.copy(message = null) }

    private fun replaceSession(next: PlaybackSession?) {
        session?.let {
            it.stop()
            it.close()
        }
        session = next
    }

    override fun onCleared() {
        replaceSession(null)
    }
}
