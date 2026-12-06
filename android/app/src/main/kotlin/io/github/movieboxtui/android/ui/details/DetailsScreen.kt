package io.github.movieboxtui.android.ui.details

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.filled.FavoriteBorder
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.movieboxtui.android.MainActivity
import io.github.movieboxtui.android.navigation.DetailsRoute
import io.github.movieboxtui.android.ui.components.ErrorState
import io.github.movieboxtui.android.ui.components.Format
import io.github.movieboxtui.android.ui.components.Pill
import io.github.movieboxtui.android.ui.components.Poster
import io.github.movieboxtui.android.ui.components.SkeletonRow
import io.github.movieboxtui.android.ui.components.appViewModel
import io.github.movieboxtui.core.ffi.MediaKind
import io.github.movieboxtui.core.ffi.StreamOption

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun DetailsScreen(route: DetailsRoute, onBack: () -> Unit, onOpen: (DetailsRoute) -> Unit) {
    val vm = appViewModel(key = "${route.provider}:${route.id}") { DetailsViewModel(it, route) }
    val state by vm.state.collectAsState()
    val history by vm.historyEntry.collectAsState()
    val context = LocalContext.current
    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(state.message) {
        state.message?.let { snackbar.showSnackbar(it); vm.consumeMessage() }
    }
    val details = state.details
    fun play(season: Int, episode: Int, stream: StreamOption? = null) {
        vm.playbackRequest(season, episode, stream)?.let { context.startActivity(it.toIntent(context)) }
    }
    fun download(season: Int, episode: Int, stream: StreamOption?) {
        (context as? MainActivity)?.requestNotificationPermissionIfNeeded()
        vm.download(season, episode, stream)
    }

    Box(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 32.dp)) {
            item(key = "header") {
                Box(Modifier.fillMaxWidth().height(300.dp)) {
                    AsyncImage(
                        model = details?.posterUrl ?: route.poster,
                        contentDescription = null,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize().blur(18.dp),
                    )
                    Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color.Black.copy(0.35f), MaterialTheme.colorScheme.background))))
                    Row(Modifier.align(Alignment.BottomStart).padding(16.dp), verticalAlignment = Alignment.Bottom) {
                        Poster(details?.posterUrl ?: route.poster, route.title, Modifier.width(120.dp).height(180.dp))
                        Column(Modifier.padding(start = 16.dp)) {
                            Text(details?.title ?: route.title, style = MaterialTheme.typography.headlineSmall, maxLines = 3, overflow = TextOverflow.Ellipsis)
                            val meta = listOfNotNull(details?.year, details?.duration, details?.imdbRating?.let { "★ $it" }, details?.provider?.name?.lowercase()?.replace('_', ' '))
                            Text(meta.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    IconButton(onClick = onBack, modifier = Modifier.statusBarsPadding().padding(4.dp)) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back", tint = Color.White)
                    }
                }
            }
            when {
                state.loading -> item { SkeletonRow(3) }
                state.error != null && details == null -> item { ErrorState(state.error!!, onRetry = { vm.load(force = true) }) }
            }
            if (details != null) {
                item(key = "actions") {
                    val resume = history?.takeIf { it.inProgress }
                    Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                        Button(onClick = {
                            if (details.kind == MediaKind.SERIES) {
                                val target = history
                                val season = target?.season?.toInt() ?: details.seasons.firstOrNull()?.number?.toInt() ?: 1
                                val episode = target?.episode?.toInt() ?: details.seasons.firstOrNull()?.episodes?.firstOrNull()?.number?.toInt() ?: 1
                                play(season, episode)
                            } else {
                                play(0, 0)
                            }
                        }) {
                            Icon(Icons.Filled.PlayArrow, null)
                            Text(
                                when {
                                    resume != null && details.kind == MediaKind.SERIES -> "Resume ${Format.episode(resume.season.toInt(), resume.episode.toInt())}"
                                    resume != null -> "Resume"
                                    details.kind == MediaKind.SERIES -> "Play"
                                    else -> "Play"
                                },
                            )
                        }
                        if (details.kind == MediaKind.MOVIE) {
                            OutlinedButton(onClick = { download(0, 0, null) }) {
                                Icon(Icons.Filled.Download, null)
                                Text(" Download")
                            }
                        }
                        FilledTonalIconButton(onClick = vm::toggleFavorite) {
                            Icon(if (state.favorite) Icons.Filled.Favorite else Icons.Filled.FavoriteBorder, "Favorite")
                        }
                    }
                }
                item(key = "about") {
                    var expanded by rememberSaveable { mutableStateOf(false) }
                    Column(Modifier.padding(16.dp).animateContentSize()) {
                        if (details.genres.isNotEmpty()) {
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                details.genres.take(6).forEach { Pill(it) }
                            }
                            Spacer(Modifier.height(10.dp))
                        }
                        details.description?.let { text ->
                            Text(
                                text,
                                style = MaterialTheme.typography.bodyMedium,
                                maxLines = if (expanded) Int.MAX_VALUE else 4,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.clickable { expanded = !expanded },
                            )
                        }
                        listOfNotNull(details.director?.let { "Director: $it" }, details.stars?.let { "Cast: $it" }).forEach {
                            Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
                if (details.audioVariants.size > 1) {
                    item(key = "variants") {
                        Text("Audio language", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(horizontal = 16.dp))
                        LazyRow(contentPadding = PaddingValues(16.dp, 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            items(details.audioVariants, key = { it.id }) { v ->
                                FilterChip(selected = state.variantId == v.id, onClick = { vm.selectVariant(v.id) }, label = { Text(v.label.ifBlank { v.language }) })
                            }
                        }
                    }
                }
                if (details.kind == MediaKind.MOVIE) {
                    item(key = "streams-title") {
                        Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text("Quality options", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                            IconButton(onClick = { vm.loadStreams(0, 0, force = true) }) { Icon(Icons.Filled.Refresh, "Refresh streams") }
                        }
                    }
                    streamItems(state.streams, onPlay = { play(0, 0, it) }, onDownload = { download(0, 0, it) })
                } else {
                    item(key = "seasons") {
                        LazyRow(contentPadding = PaddingValues(16.dp, 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            items(details.seasons, key = { it.number.toInt() }) { s ->
                                FilterChip(selected = state.season == s.number.toInt(), onClick = { vm.selectSeason(s.number.toInt()) }, label = { Text("Season ${s.number}") })
                            }
                        }
                        Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                            val count = details.seasons.firstOrNull { it.number.toInt() == state.season }?.episodes?.size ?: 0
                            Text("$count episodes", style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                            OutlinedButton(onClick = {
                                (context as? MainActivity)?.requestNotificationPermissionIfNeeded()
                                vm.downloadSeason(state.season)
                            }, enabled = count > 0) {
                                Icon(Icons.Filled.Download, null)
                                Text(" Download season")
                            }
                        }
                    }
                    val episodes = details.seasons.firstOrNull { it.number.toInt() == state.season }?.episodes.orEmpty()
                    items(episodes, key = { "e-${it.season}-${it.number}" }) { ep ->
                        val s = ep.season.toInt()
                        val e = ep.number.toInt()
                        val isLast = history?.let { it.season.toInt() == s && it.episode.toInt() == e } == true
                        val expanded = state.streams.season == s && state.streams.episode == e
                        Column {
                            ListItem(
                                headlineContent = { Text("${e}. ${ep.title ?: "Episode $e"}", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                supportingContent = {
                                    val note = when {
                                        isLast && history?.completed == true -> "Watched"
                                        isLast && history?.progressPercent != null -> "${history?.progressPercent?.toInt()}% watched"
                                        else -> ep.overview
                                    }
                                    note?.let { Text(it, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                                },
                                leadingContent = {
                                    if (isLast && history?.completed == true) Icon(Icons.Filled.CheckCircle, null, tint = MaterialTheme.colorScheme.tertiary)
                                },
                                trailingContent = {
                                    Row {
                                        IconButton(onClick = { download(s, e, null) }) { Icon(Icons.Filled.Download, "Download episode") }
                                        IconButton(onClick = { play(s, e) }) { Icon(Icons.Filled.PlayArrow, "Play episode") }
                                    }
                                },
                                modifier = Modifier.clickable { vm.loadStreams(s, e) },
                            )
                            if (expanded) {
                                StreamList(state.streams, onPlay = { play(s, e, it) }, onDownload = { download(s, e, it) })
                            }
                        }
                    }
                }
            }
        }
        SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
    }
}

private fun androidx.compose.foundation.lazy.LazyListScope.streamItems(
    streams: StreamsState,
    onPlay: (StreamOption) -> Unit,
    onDownload: (StreamOption) -> Unit,
) {
    item(key = "streams") { StreamList(streams, onPlay, onDownload) }
}

@Composable
private fun StreamList(streams: StreamsState, onPlay: (StreamOption) -> Unit, onDownload: (StreamOption) -> Unit) {
    Column(Modifier.padding(horizontal = 8.dp)) {
        when {
            streams.loading -> Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                Text("  Finding streams…", style = MaterialTheme.typography.bodySmall)
            }
            streams.error != null -> Text(streams.error, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(16.dp))
            else -> streams.options.forEach { option ->
                ListItem(
                    headlineContent = { Text(option.label) },
                    supportingContent = { Text("${option.sourceLabel} · ${option.format.name.lowercase()}", maxLines = 1) },
                    trailingContent = {
                        Row {
                            IconButton(onClick = { onDownload(option) }) { Icon(Icons.Filled.Download, "Download this quality") }
                            IconButton(onClick = { onPlay(option) }) { Icon(Icons.Filled.PlayArrow, "Play this quality") }
                        }
                    },
                    modifier = Modifier.clickable { onPlay(option) },
                )
            }
        }
    }
}
