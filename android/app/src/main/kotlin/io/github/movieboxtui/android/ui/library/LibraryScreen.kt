package io.github.movieboxtui.android.ui.library

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.FavoriteBorder
import androidx.compose.material.icons.filled.History
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.movieboxtui.android.MovieBoxApplication
import io.github.movieboxtui.android.navigation.DetailsRoute
import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.android.ui.components.Format
import io.github.movieboxtui.android.ui.components.MessageState
import io.github.movieboxtui.android.ui.components.Poster
import io.github.movieboxtui.android.ui.components.PosterCard
import io.github.movieboxtui.core.ffi.HistoryEntry
import io.github.movieboxtui.core.ffi.MediaKind
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LibraryScreen(onOpen: (DetailsRoute) -> Unit) {
    val container = (LocalContext.current.applicationContext as MovieBoxApplication).container
    val favorites by container.library.favorites.collectAsState(initial = emptyList())
    val history by container.library.history.collectAsState(initial = emptyList())
    val scope = rememberCoroutineScope()
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var confirmClear by remember { mutableStateOf(false) }
    val context = LocalContext.current
    LaunchedEffect(Unit) { container.library.invalidate() }

    fun resume(entry: HistoryEntry) = context.startActivity(
        PlaybackRequest(
            kind = PlaybackRequest.Kind.TITLE,
            title = entry.title,
            provider = entry.providerKey,
            id = entry.id,
            series = entry.kind == MediaKind.SERIES,
            year = entry.year,
            posterUrl = entry.posterUrl,
            season = entry.season.toInt(),
            episode = entry.episode.toInt(),
        ).toIntent(context),
    )

    Column(Modifier.fillMaxSize()) {
        TopAppBar(title = { Text("Library") }, actions = {
            if (tab == 2 && history.isNotEmpty()) TextButton(onClick = { confirmClear = true }) { Text("Clear") }
        })
        PrimaryTabRow(selectedTabIndex = tab) {
            listOf("Continue", "Favorites", "History").forEachIndexed { i, label ->
                Tab(selected = tab == i, onClick = { tab = i }, text = { Text(label) })
            }
        }
        when (tab) {
            0 -> {
                val active = history.filter { it.inProgress }
                if (active.isEmpty()) {
                    MessageState(Icons.Filled.History, "Nothing in progress", "Titles you start watching appear here.")
                } else {
                    LazyColumn(contentPadding = PaddingValues(vertical = 8.dp)) {
                        items(active, key = { "${it.providerKey}:${it.id}" }) { entry ->
                            ListItem(
                                headlineContent = { Text(entry.title) },
                                supportingContent = {
                                    Column {
                                        Text(
                                            listOfNotNull(
                                                if (entry.kind == MediaKind.SERIES) Format.episode(entry.season.toInt(), entry.episode.toInt()) else null,
                                                entry.durationSecs?.let { "${Format.duration(it.toLong() - entry.positionSecs.toLong())} left" },
                                            ).joinToString(" · "),
                                        )
                                        LinearProgressIndicator(progress = { (entry.progressPercent ?: 0f) / 100f }, modifier = Modifier.padding(top = 6.dp))
                                    }
                                },
                                leadingContent = { Poster(entry.posterUrl, entry.title, Modifier.width(54.dp).height(80.dp)) },
                                modifier = Modifier.clickable { resume(entry) },
                            )
                        }
                    }
                }
            }
            1 -> if (favorites.isEmpty()) {
                MessageState(Icons.Filled.FavoriteBorder, "No favorites yet", "Tap the heart on any title to keep it here.")
            } else {
                LazyVerticalGrid(GridCells.Adaptive(116.dp), contentPadding = PaddingValues(16.dp)) {
                    items(favorites, key = { "${it.providerKey}:${it.id}" }) { fav ->
                        PosterCard(fav.title, fav.posterUrl, caption = fav.year, modifier = Modifier.padding(bottom = 16.dp)) {
                            onOpen(DetailsRoute(fav.providerKey, fav.id, fav.title, fav.posterUrl))
                        }
                    }
                }
            }
            else -> if (history.isEmpty()) {
                MessageState(Icons.Filled.History, "No watch history", "History stays on this device only.")
            } else {
                LazyColumn(contentPadding = PaddingValues(vertical = 8.dp)) {
                    items(history, key = { "${it.providerKey}:${it.id}:${it.season}:${it.episode}" }) { entry ->
                        ListItem(
                            headlineContent = { Text(entry.title) },
                            supportingContent = {
                                Text(
                                    listOfNotNull(
                                        if (entry.kind == MediaKind.SERIES) Format.episode(entry.season.toInt(), entry.episode.toInt()) else null,
                                        if (entry.completed) "watched" else entry.progressPercent?.let { "${it.toInt()}%" },
                                        entry.providerKey,
                                    ).joinToString(" · "),
                                )
                            },
                            leadingContent = { Poster(entry.posterUrl, entry.title, Modifier.width(54.dp).height(80.dp)) },
                            trailingContent = {
                                IconButton(onClick = { scope.launch { container.library.removeHistory(entry) } }) { Icon(Icons.Filled.Close, "Remove") }
                            },
                            modifier = Modifier.clickable { onOpen(DetailsRoute(entry.providerKey, entry.id, entry.title, entry.posterUrl)) },
                        )
                    }
                }
            }
        }
    }
    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            title = { Text("Clear watch history?") },
            text = { Text("Resume points and watched markers are removed. Favorites are kept.") },
            confirmButton = { TextButton(onClick = { confirmClear = false; scope.launch { container.library.clearHistory() } }) { Text("Clear") } },
            dismissButton = { TextButton(onClick = { confirmClear = false }) { Text("Cancel") } },
        )
    }
}
