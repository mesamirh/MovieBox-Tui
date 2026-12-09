package io.github.movieboxtui.android.ui.livetv

import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.FileOpen
import androidx.compose.material.icons.filled.LiveTv
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.StarBorder
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.android.ui.components.ErrorState
import io.github.movieboxtui.android.ui.components.MessageState
import io.github.movieboxtui.android.ui.components.appViewModel
import io.github.movieboxtui.core.ffi.TvChannel
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LiveTvScreen() {
    val vm = appViewModel { LiveTvViewModel(it) }
    val state by vm.state.collectAsState()
    val favorites by vm.favorites.collectAsState()
    val recents by vm.recents.collectAsState()
    val context = LocalContext.current
    var adding by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(state.message) { state.message?.let { snackbar.showSnackbar(it); vm.consumeMessage() } }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            } ?: "playlist.m3u"
            vm.importFile(name, uri) { context.contentResolver.openInputStream(it) }
        }
    }

    fun play(channel: TvChannel) {
        vm.markWatched(channel)
        context.startActivity(
            PlaybackRequest(
                kind = PlaybackRequest.Kind.URL,
                title = channel.name,
                subtitle = channel.group,
                url = channel.streamUrl,
                playlist = state.selected,
                channelId = channel.id,
            ).toIntent(context),
        )
    }

    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            TopAppBar(
                title = {
                    Column {
                        Text("Live TV")
                        state.selected?.let { Text(playlistLabel(it), style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                    }
                },
                actions = {
                    if (state.selected != null) IconButton(onClick = { vm.select(state.selected!!, force = true) }) { Icon(Icons.Filled.Refresh, "Refresh playlist") }
                    IconButton(onClick = { menu = true }) { Icon(Icons.Filled.Add, "Playlists") }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        state.playlists.forEach { p ->
                            DropdownMenuItem(
                                text = { Text(playlistLabel(p), maxLines = 1) },
                                onClick = { menu = false; vm.select(p) },
                                trailingIcon = { IconButton(onClick = { menu = false; vm.remove(p) }) { Icon(Icons.Filled.Delete, "Remove playlist") } },
                            )
                        }
                        DropdownMenuItem(text = { Text("Add playlist URL…") }, leadingIcon = { Icon(Icons.Filled.Add, null) }, onClick = { menu = false; adding = true })
                        DropdownMenuItem(text = { Text("Import playlist file…") }, leadingIcon = { Icon(Icons.Filled.FileOpen, null) }, onClick = {
                            menu = false
                            picker.launch(arrayOf("audio/x-mpegurl", "audio/mpegurl", "application/x-mpegurl", "application/vnd.apple.mpegurl", "text/plain", "application/octet-stream"))
                        })
                    }
                },
            )
            if (state.playlists.isEmpty()) {
                MessageState(Icons.Filled.LiveTv, "Add your own playlist", "Live TV plays M3U playlists you provide — paste a link or import a file. No channels are bundled.")
                Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally)) {
                    OutlinedButton(onClick = { adding = true }) { Text("Add URL") }
                    OutlinedButton(onClick = { picker.launch(arrayOf("*/*")) }) { Text("Import file") }
                }
                return@Column
            }
            OutlinedTextField(
                value = state.query,
                onValueChange = vm::setQuery,
                placeholder = { Text("Search channels") },
                leadingIcon = { Icon(Icons.Filled.Search, null) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            )
            if (state.groups.size > 1) {
                LazyRow(contentPadding = PaddingValues(16.dp, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    item { FilterChip(selected = state.group == null, onClick = { vm.setGroup(null) }, label = { Text("All") }) }
                    items(state.groups, key = { it }) { g -> FilterChip(selected = state.group == g, onClick = { vm.setGroup(g) }, label = { Text(g) }) }
                }
            }
            when {
                state.loading -> Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
                state.error != null -> ErrorState(state.error!!, onRetry = { state.selected?.let { vm.select(it, force = true) } })
                else -> {
                    val favIds = favorites.filter { it.playlist == state.selected }.map { it.channelId }.toSet()
                    val recentChannels = recents.filter { it.playlist == state.selected }
                        .mapNotNull { r -> state.channels.firstOrNull { it.id == r.channelId } }
                    LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
                        if (state.query.isBlank() && state.group == null) {
                            val favChannels = state.channels.filter { it.id in favIds }
                            if (favChannels.isNotEmpty()) {
                                item { Text("Favorites", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(16.dp, 8.dp)) }
                                items(favChannels, key = { "fav-${it.id}" }) { ChannelRow(it, true, state.epg[it.id], { play(it) }, { f -> vm.toggleFavorite(it, f) }) }
                            }
                            if (recentChannels.isNotEmpty()) {
                                item { Text("Recently watched", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(16.dp, 8.dp)) }
                                items(recentChannels.take(5), key = { "recent-${it.id}" }) { ChannelRow(it, it.id in favIds, state.epg[it.id], { play(it) }, { f -> vm.toggleFavorite(it, f) }) }
                            }
                            item { Text("All channels (${state.channels.size})", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(16.dp, 8.dp)) }
                        }
                        items(state.visible, key = { "ch-${it.id}-${it.streamUrl.hashCode()}" }) { ch ->
                            ChannelRow(ch, ch.id in favIds, state.epg[ch.id], { play(ch) }, { f -> vm.toggleFavorite(ch, f) })
                        }
                    }
                }
            }
        }
        SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
    }
    if (adding) {
        var url by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { adding = false },
            title = { Text("Add playlist") },
            text = {
                OutlinedTextField(value = url, onValueChange = { url = it }, placeholder = { Text("https://example.com/playlist.m3u") }, singleLine = true)
            },
            confirmButton = { TextButton(onClick = { adding = false; vm.addUrl(url) }, enabled = url.startsWith("http")) { Text("Add") } },
            dismissButton = { TextButton(onClick = { adding = false }) { Text("Cancel") } },
        )
    }
}

private val timeFormat = SimpleDateFormat("HH:mm", Locale.getDefault())

@Composable
private fun ChannelRow(
    channel: TvChannel,
    favorite: Boolean,
    programmes: List<io.github.movieboxtui.core.ffi.EpgProgramme>?,
    onPlay: () -> Unit,
    onFavorite: (Boolean) -> Unit,
) {
    val now = System.currentTimeMillis() / 1000
    val current = programmes?.firstOrNull { it.startEpochSecs <= now && it.stopEpochSecs > now }
    val next = programmes?.firstOrNull { it.startEpochSecs > now }
    ListItem(
        headlineContent = { Text(channel.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = {
            Column {
                if (current != null) Text("Now: ${current.title}", maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (next != null) Text("${timeFormat.format(Date(next.startEpochSecs * 1000))} ${next.title}", maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                if (current == null && next == null) Text(channel.group, maxLines = 1)
            }
        },
        leadingContent = {
            Box(Modifier.size(48.dp).clip(RoundedCornerShape(8.dp)).background(MaterialTheme.colorScheme.surfaceVariant), contentAlignment = Alignment.Center) {
                Icon(Icons.Filled.LiveTv, null, tint = MaterialTheme.colorScheme.outline)
                if (channel.logoUrl != null) AsyncImage(channel.logoUrl, null, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize().padding(4.dp))
            }
        },
        trailingContent = {
            IconButton(onClick = { onFavorite(!favorite) }) {
                Icon(if (favorite) Icons.Filled.Star else Icons.Filled.StarBorder, if (favorite) "Unfavorite" else "Favorite")
            }
        },
        modifier = Modifier.clickable(onClick = onPlay),
    )
}

private fun playlistLabel(source: String): String =
    if (source.startsWith("http")) Uri.parse(source).let { (it.host ?: source) + (it.lastPathSegment?.let { s -> "/$s" } ?: "") } else source.substringAfterLast('/')
