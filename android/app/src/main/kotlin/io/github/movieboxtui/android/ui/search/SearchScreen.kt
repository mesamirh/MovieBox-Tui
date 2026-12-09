package io.github.movieboxtui.android.ui.search

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Clear
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.TravelExplore
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.movieboxtui.android.MainActivity
import io.github.movieboxtui.android.MovieBoxApplication
import io.github.movieboxtui.android.navigation.DetailsRoute
import io.github.movieboxtui.android.navigation.FtpBrowseRoute
import io.github.movieboxtui.android.network.Reachability
import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.android.ui.components.Format
import io.github.movieboxtui.android.ui.components.MessageState
import io.github.movieboxtui.android.ui.components.Pill
import io.github.movieboxtui.android.ui.components.PosterCard
import io.github.movieboxtui.android.ui.components.SectionHeader
import io.github.movieboxtui.android.ui.components.appViewModel
import io.github.movieboxtui.android.ui.home.detailsRoute
import io.github.movieboxtui.core.ffi.FtpEntry
import io.github.movieboxtui.core.ffi.FtpEntryKind
import io.github.movieboxtui.core.ffi.ProviderId
import kotlinx.coroutines.launch

@Composable
fun SearchScreen(onOpen: (DetailsRoute) -> Unit, onFtpBrowse: (FtpBrowseRoute) -> Unit) {
    val vm = appViewModel { SearchViewModel(it) }
    val state by vm.state.collectAsState()
    val history by vm.history.collectAsState()
    val providers by vm.providers.collectAsState()
    val ftpServers by vm.ftpServers.collectAsState()
    val bdix by vm.bdix.collectAsState()
    val focus = LocalFocusManager.current
    val sources = remember(providers, ftpServers) { vm.sources() }

    Column(Modifier.fillMaxSize().padding(top = 8.dp)) {
        OutlinedTextField(
            value = state.query,
            onValueChange = vm::onQueryChange,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            placeholder = { Text("Movies, series, anime, files…") },
            leadingIcon = { Icon(Icons.Filled.Search, null) },
            trailingIcon = {
                if (state.query.isNotEmpty()) IconButton(onClick = { vm.onQueryChange("") }) { Icon(Icons.Filled.Clear, "Clear") }
            },
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { focus.clearFocus(); vm.submit() }),
        )
        LazyRow(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            item { FilterChip(selected = state.selected.isEmpty(), onClick = vm::clearSourceFilter, label = { Text("All sources") }) }
            items(sources, key = { it.key }) { source ->
                val reach = (source as? SearchSource.Provider)?.info?.id?.let {
                    when (it) {
                        ProviderId.BDIX_CIRCLE_FTP -> bdix.circleFtp
                        ProviderId.BDIX_DHAKA_FLIX -> bdix.dhakaFlix
                        else -> null
                    }
                }
                val suffix = when (reach) {
                    Reachability.UNREACHABLE -> " · offline"
                    Reachability.CHECKING -> " · checking"
                    else -> ""
                }
                FilterChip(
                    selected = source.key in state.selected,
                    onClick = { vm.toggleSource(source.key) },
                    label = { Text(source.label + suffix + if (source is SearchSource.Ftp) " (FTP)" else "") },
                )
            }
        }
        Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TypeFilter.entries.forEach { filter ->
                FilterChip(
                    selected = state.typeFilter == filter,
                    onClick = { vm.setTypeFilter(filter) },
                    label = { Text(filter.name.lowercase().replaceFirstChar { it.uppercase() }) },
                )
            }
        }
        when {
            state.suggestions.isNotEmpty() -> LazyColumn {
                items(state.suggestions) { s ->
                    ListItem(
                        headlineContent = { Text(s) },
                        leadingContent = { Icon(Icons.Filled.Search, null) },
                        modifier = Modifier.clickable { focus.clearFocus(); vm.submit(s) },
                    )
                }
            }
            state.submitted == null -> SearchHome(history, onPick = { vm.submit(it) }, onRemove = vm::removeHistory, onClear = vm::clearHistory)
            else -> Results(state, sources, providers.isEmpty(), onOpen, onFtpBrowse)
        }
    }
}

@Composable
private fun SearchHome(history: List<String>, onPick: (String) -> Unit, onRemove: (String) -> Unit, onClear: () -> Unit) {
    if (history.isEmpty()) {
        MessageState(Icons.Filled.TravelExplore, "Search every source at once", "Results from MovieBox, 4KHDHub, Dramachi, BDIX servers, addons and your FTP servers appear together.")
        return
    }
    LazyColumn {
        item {
            SectionHeader("Recent searches", action = { TextButton(onClick = onClear) { Text("Clear") } })
        }
        items(history, key = { it }) { q ->
            ListItem(
                headlineContent = { Text(q) },
                leadingContent = { Icon(Icons.Filled.History, null) },
                trailingContent = { IconButton(onClick = { onRemove(q) }) { Icon(Icons.Filled.Clear, "Remove") } },
                modifier = Modifier.clickable { onPick(q) },
            )
        }
    }
}

@Composable
private fun Results(
    state: SearchUiState,
    sources: List<SearchSource>,
    loadingProviders: Boolean,
    onOpen: (DetailsRoute) -> Unit,
    onFtpBrowse: (FtpBrowseRoute) -> Unit,
) {
    val context = LocalContext.current
    val container = (context.applicationContext as MovieBoxApplication).container
    val scope = rememberCoroutineScope()
    // Titles found on several providers get an "also on" hint.
    val titleSources = state.results.entries.flatMap { (key, result) ->
        val label = sources.firstOrNull { it.key == key }?.label ?: key
        (result as? SourceResult.Titles)?.items.orEmpty().map { SearchViewModel.titleKey(it) to label }
    }.groupBy({ it.first }, { it.second })

    LazyColumn(contentPadding = PaddingValues(bottom = 24.dp)) {
        if (sources.isEmpty() && !loadingProviders) {
            item { MessageState(Icons.Filled.Search, "No sources enabled", "Enable a provider or add an FTP server in Settings.") }
        }
        state.results.forEach { (key, result) ->
            val source = sources.firstOrNull { it.key == key } ?: return@forEach
            item(key = "h-$key") {
                SectionHeader(
                    source.label,
                    subtitle = when (result) {
                        SourceResult.Loading -> "Searching…"
                        is SourceResult.Titles -> "${SearchViewModel.filterByType(SearchViewModel.dedupe(result.items), state.typeFilter).size} results"
                        is SourceResult.Files -> "${result.items.size} files" + if (result.partial) " · partial index" else ""
                        is SourceResult.Failed -> result.message
                        is SourceResult.Skipped -> result.reason
                    },
                    action = { if (result == SourceResult.Loading) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp) },
                )
            }
            when (result) {
                is SourceResult.Titles -> {
                    val cards = SearchViewModel.filterByType(SearchViewModel.dedupe(result.items), state.typeFilter)
                    if (cards.isNotEmpty()) item(key = "r-$key") {
                        LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            items(cards, key = { it.id }) { card ->
                                val others = titleSources[SearchViewModel.titleKey(card)].orEmpty().filter { it != source.label }.distinct()
                                PosterCard(
                                    title = card.title,
                                    posterUrl = card.posterUrl,
                                    caption = if (others.isNotEmpty()) "Also on ${others.joinToString()}" else listOfNotNull(card.year, card.kind.name.lowercase()).joinToString(" · "),
                                    rating = card.rating,
                                ) { onOpen(card.detailsRoute()) }
                            }
                        }
                    }
                }
                is SourceResult.Files -> {
                    val server = (source as? SearchSource.Ftp)?.server
                    items(result.items.take(60), key = { "$key-${it.path}" }) { entry ->
                        FtpFileRow(
                            entry,
                            onPlay = {
                                if (server != null) {
                                    context.startActivity(
                                        PlaybackRequest(PlaybackRequest.Kind.FTP, title = entry.media?.title ?: entry.name, subtitle = server.label, ftpServerId = server.id, ftpPath = entry.path).toIntent(context),
                                    )
                                }
                            },
                            onDownload = {
                                if (server != null) {
                                    (context as? MainActivity)?.requestNotificationPermissionIfNeeded()
                                    scope.launch { container.downloadScheduler.enqueueFtp(server, entry.path, entry.size?.toLong(), entry.media?.quality) }
                                }
                            },
                            onFolder = {
                                if (server != null) onFtpBrowse(FtpBrowseRoute(server.id, entry.path.substringBeforeLast('/', "/")))
                            },
                        )
                    }
                }
                else -> Unit
            }
            item(key = "d-$key") { HorizontalDivider(Modifier.padding(top = 8.dp)) }
        }
    }
}

@Composable
fun FtpFileRow(entry: FtpEntry, onPlay: () -> Unit, onDownload: () -> Unit, onFolder: (() -> Unit)? = null) {
    val media = entry.media
    val details = listOfNotNull(
        media?.let { m -> if (m.season != null && m.episode != null) Format.episode(m.season!!.toInt(), m.episode!!.toInt()) else null },
        media?.quality,
        media?.codec,
        media?.language,
        Format.bytes(entry.size?.toLong()).takeIf { it.isNotEmpty() },
    )
    ListItem(
        headlineContent = { Text(entry.name, maxLines = 2, overflow = TextOverflow.Ellipsis) },
        supportingContent = {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                details.take(4).forEach { Pill(it) }
            }
        },
        trailingContent = {
            Row {
                if (onFolder != null) IconButton(onClick = onFolder) { Icon(Icons.Filled.Folder, "Open folder") }
                if (entry.kind == FtpEntryKind.VIDEO || entry.kind == FtpEntryKind.AUDIO) {
                    IconButton(onClick = onDownload) { Icon(Icons.Filled.Download, "Download") }
                }
            }
        },
        modifier = Modifier.clickable(onClick = onPlay),
    )
}
