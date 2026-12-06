package io.github.movieboxtui.android.ui.downloads

import android.os.StatFs
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.movieboxtui.android.MovieBoxApplication
import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.android.ui.components.Format
import io.github.movieboxtui.android.ui.components.MessageState
import io.github.movieboxtui.android.ui.components.Poster
import io.github.movieboxtui.data.db.DownloadEntity
import io.github.movieboxtui.data.repo.DownloadState
import io.github.movieboxtui.data.repo.downloadState
import io.github.movieboxtui.downloads.DownloadEnvironment
import kotlinx.coroutines.launch
import java.io.File

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DownloadsScreen() {
    val context = LocalContext.current
    val container = (context.applicationContext as MovieBoxApplication).container
    val rows by container.downloads.all.collectAsState(initial = emptyList())
    val scope = rememberCoroutineScope()
    var deleting by remember { mutableStateOf<DownloadEntity?>(null) }
    val root = remember { DownloadEnvironment.downloadRoot(context) }
    val free = remember(rows.size) { runCatching { StatFs(root.path).availableBytes }.getOrNull() }

    fun play(row: DownloadEntity) {
        val uri = row.exportedUri ?: row.filePath ?: return
        context.startActivity(
            PlaybackRequest(
                kind = PlaybackRequest.Kind.LOCAL,
                title = row.title,
                subtitle = if (row.season > 0) Format.episode(row.season, row.episode) else row.qualityLabel,
                localUri = uri,
                localSubtitle = row.subtitlePath,
                provider = row.providerKey.takeIf { row.sourceType == DownloadEntity.SOURCE_PROVIDER },
                id = row.subjectId.takeIf { row.sourceType == DownloadEntity.SOURCE_PROVIDER },
                series = row.mediaKind == "series",
                season = row.season,
                episode = row.episode,
                posterUrl = row.posterUrl,
            ).toIntent(context),
        )
    }

    Column(Modifier.fillMaxSize()) {
        TopAppBar(title = { Text("Downloads") })
        if (free != null) {
            Text(
                "${Format.bytes(free)} free · saved in app storage" + if (rows.any { it.exportedUri != null }) " or your chosen folder" else "",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp),
            )
        }
        if (rows.isEmpty()) {
            MessageState(Icons.Filled.Download, "No downloads", "Download movies and episodes to watch offline.")
            return@Column
        }
        LazyColumn(contentPadding = PaddingValues(vertical = 8.dp)) {
            items(rows, key = { it.id }) { row ->
                val state = row.downloadState
                ListItem(
                    headlineContent = { Text(row.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    supportingContent = {
                        Column(Modifier.fillMaxWidth()) {
                            val info = listOfNotNull(
                                if (row.season > 0) Format.episode(row.season, row.episode) else null,
                                row.qualityLabel,
                                when (state) {
                                    DownloadState.RUNNING, DownloadState.PAUSED, DownloadState.QUEUED ->
                                        "${Format.bytes(row.bytesDownloaded).ifEmpty { "0 MB" }}${row.bytesTotal?.let { " of ${Format.bytes(it)}" } ?: ""}"
                                    DownloadState.COMPLETED -> Format.bytes(row.bytesTotal)
                                    else -> null
                                },
                                state.name.lowercase().replaceFirstChar { it.uppercase() },
                            )
                            Text(info.joinToString(" · "), style = MaterialTheme.typography.bodySmall)
                            if (state == DownloadState.RUNNING || state == DownloadState.PAUSED || state == DownloadState.QUEUED) {
                                val total = row.bytesTotal
                                if (total != null && total > 0) {
                                    LinearProgressIndicator(progress = { row.bytesDownloaded.toFloat() / total }, modifier = Modifier.fillMaxWidth().padding(top = 6.dp))
                                } else if (state == DownloadState.RUNNING) {
                                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth().padding(top = 6.dp))
                                }
                            }
                            row.errorMessage?.takeIf { state == DownloadState.FAILED || state == DownloadState.QUEUED }?.let {
                                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    },
                    leadingContent = { Poster(row.posterUrl, row.title, Modifier.width(48.dp).height(72.dp)) },
                    trailingContent = {
                        Row {
                            when (state) {
                                DownloadState.RUNNING, DownloadState.QUEUED -> IconButton(onClick = { scope.launch { container.downloadScheduler.pause(row.id) } }) { Icon(Icons.Filled.Pause, "Pause") }
                                DownloadState.PAUSED -> IconButton(onClick = { scope.launch { container.downloadScheduler.resume(row.id) } }) { Icon(Icons.Filled.Download, "Resume") }
                                DownloadState.FAILED, DownloadState.CANCELLED -> IconButton(onClick = { scope.launch { container.downloadScheduler.retry(row.id) } }) { Icon(Icons.Filled.Refresh, "Retry") }
                                DownloadState.COMPLETED -> IconButton(onClick = { play(row) }) { Icon(Icons.Filled.PlayArrow, "Play") }
                            }
                            if (state == DownloadState.COMPLETED || state == DownloadState.FAILED || state == DownloadState.CANCELLED) {
                                IconButton(onClick = { deleting = row }) { Icon(Icons.Filled.Delete, "Delete") }
                            } else {
                                IconButton(onClick = { scope.launch { container.downloadScheduler.cancel(row.id) } }) { Icon(Icons.Filled.Close, "Cancel") }
                            }
                        }
                    },
                    modifier = Modifier.clickable(enabled = state == DownloadState.COMPLETED) { play(row) },
                )
            }
        }
    }
    deleting?.let { row ->
        val hasFile = row.filePath?.let { File(it).exists() } == true || row.exportedUri != null
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("Remove download?") },
            text = { Text(if (hasFile) "The video file is deleted from your device." else "The entry is removed from the list.") },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    scope.launch { container.downloadScheduler.delete(row.id, deleteFiles = true) }
                }) { Text("Delete") }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
}
