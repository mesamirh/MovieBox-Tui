package io.github.movieboxtui.android.ui.search

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.movieboxtui.android.AppContainer
import io.github.movieboxtui.android.network.Reachability
import io.github.movieboxtui.core.ffi.FtpEntry
import io.github.movieboxtui.core.ffi.MediaCard
import io.github.movieboxtui.core.ffi.MediaKind
import io.github.movieboxtui.core.ffi.ProviderId
import io.github.movieboxtui.core.ffi.ProviderInfo
import io.github.movieboxtui.data.repo.FtpServer
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.repo.userMessage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import java.text.Normalizer

/** One searchable source: a catalog provider or a configured FTP server. */
sealed interface SearchSource {
    val key: String
    val label: String

    data class Provider(val info: ProviderInfo) : SearchSource {
        override val key get() = "p:${info.key}"
        override val label get() = info.label
    }

    data class Ftp(val server: FtpServer) : SearchSource {
        override val key get() = "f:${server.id}"
        override val label get() = server.label
    }
}

sealed interface SourceResult {
    data object Loading : SourceResult
    data class Titles(val items: List<MediaCard>) : SourceResult
    data class Files(val items: List<FtpEntry>, val partial: Boolean) : SourceResult
    data class Failed(val message: String) : SourceResult
    data class Skipped(val reason: String) : SourceResult
}

enum class TypeFilter { ALL, MOVIES, SERIES }

data class SearchUiState(
    val query: String = "",
    val submitted: String? = null,
    val suggestions: List<String> = emptyList(),
    val selected: Set<String> = emptySet(),
    val typeFilter: TypeFilter = TypeFilter.ALL,
    val results: Map<String, SourceResult> = emptyMap(),
)

class SearchViewModel(private val container: AppContainer) : ViewModel() {
    private val _state = MutableStateFlow(SearchUiState())
    val state: StateFlow<SearchUiState> = _state.asStateFlow()
    val history: StateFlow<List<String>> =
        container.searchHistory.recent.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())
    val ftpServers: StateFlow<List<FtpServer>> =
        container.ftpServers.servers.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())
    val providers = container.catalog.providers
    val bdix = container.network.bdix

    private var searchJob: Job? = null
    private var suggestJob: Job? = null

    init {
        viewModelScope.launch { attempt { container.catalog.refreshProviders() } }
    }

    fun sources(): List<SearchSource> =
        providers.value.filter { it.enabled && it.supportsSearch }.map { SearchSource.Provider(it) } +
            ftpServers.value.filter { it.enabled }.map { SearchSource.Ftp(it) }

    fun onQueryChange(text: String) {
        _state.update { it.copy(query = text) }
        suggestJob?.cancel()
        if (text.trim().length < 2) {
            _state.update { it.copy(suggestions = emptyList()) }
            return
        }
        suggestJob = viewModelScope.launch {
            delay(300)
            attempt { container.catalog.suggest(text) }
                .onSuccess { list -> _state.update { it.copy(suggestions = list.distinct().take(8)) } }
        }
    }

    fun toggleSource(key: String) = _state.update { s ->
        s.copy(selected = if (key in s.selected) s.selected - key else s.selected + key)
    }

    fun clearSourceFilter() = _state.update { it.copy(selected = emptySet()) }

    fun setTypeFilter(filter: TypeFilter) = _state.update { it.copy(typeFilter = filter) }

    fun clearHistory() = viewModelScope.launch { container.searchHistory.clear() }

    fun removeHistory(query: String) = viewModelScope.launch { container.searchHistory.remove(query) }

    fun submit(text: String = _state.value.query) {
        val query = text.trim()
        if (query.isEmpty()) return
        suggestJob?.cancel()
        searchJob?.cancel()
        val explicit = _state.value.selected
        val all = sources()
        val targets = if (explicit.isEmpty()) all else all.filter { it.key in explicit }
        val bdixStatus = bdix.value
        _state.update { it.copy(query = query, submitted = query, suggestions = emptyList(), results = targets.associate { s -> s.key to SourceResult.Loading }) }
        searchJob = viewModelScope.launch {
            container.searchHistory.record(query)
            searchAll(
                targets,
                MAX_CONCURRENT_SOURCES,
                skip = { source ->
                    val info = (source as? SearchSource.Provider)?.info ?: return@searchAll null
                    val reach = when (info.id) {
                        ProviderId.BDIX_CIRCLE_FTP -> bdixStatus.circleFtp
                        ProviderId.BDIX_DHAKA_FLIX -> bdixStatus.dhakaFlix
                        else -> Reachability.REACHABLE
                    }
                    // A source the user picked explicitly is always tried.
                    if (reach == Reachability.UNREACHABLE && explicit.isEmpty()) "Not reachable on this network (BDIX)." else null
                },
                search = { source -> searchOne(source, query) },
                onResult = { source, result -> _state.update { it.copy(results = it.results + (source.key to result)) } },
            )
        }
    }

    private suspend fun searchOne(source: SearchSource, query: String): SourceResult = when (source) {
        is SearchSource.Provider -> attempt { container.catalog.search(source.info.id, query) }
            .fold({ SourceResult.Titles(it) }, { SourceResult.Failed(it.userMessage()) })
        is SearchSource.Ftp -> {
            val config = container.ftpServers.connectionConfig(source.server.id)
            if (config == null) {
                SourceResult.Failed("Re-enter the password for this server in Settings.")
            } else {
                attempt { container.core.ftpSearch(config, query, false) }
                    .fold({ SourceResult.Files(it.entries, it.partial) }, { SourceResult.Failed(it.userMessage()) })
            }
        }
    }

    companion object {
        const val MAX_CONCURRENT_SOURCES = 3

        /**
         * Searches every source with at most [concurrency] searches in flight and reports each
         * result as soon as it arrives. A failing source never cancels the others; skipped
         * sources do not take a slot.
         */
        suspend fun <S> searchAll(
            sources: List<S>,
            concurrency: Int,
            skip: (S) -> String?,
            search: suspend (S) -> SourceResult,
            onResult: (S, SourceResult) -> Unit,
        ) = coroutineScope {
            val limit = Semaphore(concurrency)
            sources.forEach { source ->
                launch {
                    val reason = skip(source)
                    val result = if (reason != null) {
                        SourceResult.Skipped(reason)
                    } else {
                        limit.withPermit {
                            try {
                                search(source)
                            } catch (e: CancellationException) {
                                throw e
                            } catch (e: Exception) {
                                SourceResult.Failed(e.userMessage())
                            }
                        }
                    }
                    onResult(source, result)
                }
            }
        }

        /** Title identity used to spot the same title on several providers. */
        fun titleKey(card: MediaCard): String {
            val folded = Normalizer.normalize(card.title.lowercase(), Normalizer.Form.NFD)
                .replace(Regex("\\p{M}+"), "")
                .replace(Regex("\\[[^]]*]|\\([^)]*\\)"), " ")
                .replace(Regex("\\b(s\\d{1,2}|season \\d+)\\b"), " ")
                .replace(Regex("[^a-z0-9]+"), " ")
                .trim()
            return "$folded|${card.year.orEmpty()}|${card.kind}"
        }

        fun filterByType(items: List<MediaCard>, filter: TypeFilter) = when (filter) {
            TypeFilter.ALL -> items
            TypeFilter.MOVIES -> items.filter { it.kind == MediaKind.MOVIE }
            TypeFilter.SERIES -> items.filter { it.kind == MediaKind.SERIES }
        }

        /** Within one provider, keep one card per title (MovieBox lists each season separately). */
        fun dedupe(items: List<MediaCard>): List<MediaCard> = items.distinctBy { it.id }
    }
}
