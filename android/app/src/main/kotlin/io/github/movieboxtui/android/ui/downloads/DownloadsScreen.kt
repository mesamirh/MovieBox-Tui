package io.github.movieboxtui.android.ui.downloads

import android.os.StatFs
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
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
import androidx.compose.material.icons.filled.Deselect
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.SelectAll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
import androidx.compose.ui.platform.testTag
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

@Composable
fun DownloadsScreen() {
    val context = LocalContext.current
    val container = (context.applicationContext as MovieBoxApplication).container
    val rows by container.downloads.all.collectAsState(initial = emptyList())
    val scope = rememberCoroutineScope()
    val scheduler = container.downloadScheduler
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

    DownloadsContent(
        rows = rows,
        freeBytes = free,
        onPlay = ::play,
        onPause = { id -> scope.launch { scheduler.pause(id) } },
        onResume = { id -> scope.launch { scheduler.resume(id) } },
        onRetry = { id -> scope.launch { scheduler.retry(id) } },
        onCancel = { id -> scope.launch { scheduler.cancel(id) } },
        // Application scope: leaving the screen must not stop a bulk delete half-way.
        onDelete = { ids -> container.appScope.launch { scheduler.deleteAll(ids) } },
    )
}

/**
 * The downloads list. Long-press an item (or ⋮ → Select) to select several and delete them
 * together; ⋮ → Delete all removes every download. Deleting always asks first.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DownloadsContent(
    rows: List<DownloadEntity>,
    freeBytes: Long?,
    onPlay: (DownloadEntity) -> Unit,
    onPause: (Long) -> Unit,
    onResume: (Long) -> Unit,
    onRetry: (Long) -> Unit,
    onCancel: (Long) -> Unit,
    onDelete: (List<Long>) -> Unit,
) {
    var selecting by remember { mutableStateOf(false) }
    var selectedIds by remember { mutableStateOf(emptySet<Long>()) }
    var menu by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf<DeleteRequest?>(null) }
    val selected = selectedIds.filterTo(mutableSetOf()) { id -> rows.any { it.id == id } }

    fun exitSelection() {
        selecting = false
        selectedIds = emptySet()
    }

    fun toggle(id: Long) {
        selectedIds = if (id in selected) selected - id else selected + id
    }

    BackHandler(enabled = selecting) { exitSelection() }

    Column(Modifier.fillMaxSize()) {
        if (selecting) {
            val allSelected = rows.isNotEmpty() && selected.size == rows.size
            TopAppBar(
                navigationIcon = { IconButton(onClick = ::exitSelection) { Icon(Icons.Filled.Close, "Stop selecting") } },
                title = { Text("${selected.size} selected") },
                actions = {
                    IconButton(
                        onClick = { selectedIds = if (allSelected) emptySet() else rows.mapTo(mutableSetOf()) { it.id } },
                        modifier = Modifier.testTag("downloads-select-all"),
                    ) {
                        Icon(if (allSelected) Icons.Filled.Deselect else Icons.Filled.SelectAll, if (allSelected) "Select none" else "Select all")
                    }
                    IconButton(
                        onClick = { confirm = DeleteRequest(rows.filter { it.id in selected }, all = false) },
                        enabled = selected.isNotEmpty(),
                        modifier = Modifier.testTag("downloads-delete-selected"),
                    ) { Icon(Icons.Filled.Delete, "Delete selected") }
                },
            )
        } else {
            TopAppBar(
                title = { Text("Downloads") },
                actions = {
                    if (rows.isNotEmpty()) {
                        Box {
                            IconButton(onClick = { menu = true }, modifier = Modifier.testTag("downloads-menu")) { Icon(Icons.Filled.MoreVert, "More") }
                            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                DropdownMenuItem(
                                    text = { Text("Select") },
                                    leadingIcon = { Icon(Icons.Filled.SelectAll, null) },
                                    onClick = { menu = false; selecting = true },
                                )
                                DropdownMenuItem(
                                    text = { Text("Delete all") },
                                    leadingIcon = { Icon(Icons.Filled.Delete, null) },
                                    onClick = { menu = false; confirm = DeleteRequest(rows, all = true) },
                                    modifier = Modifier.testTag("downloads-delete-all"),
                                )
                            }
                        }
                    }
                },
            )
        }
        if (freeBytes != null && !selecting) {
            Text(
                "${Format.bytes(freeBytes)} free · saved in app storage" + if (rows.any { it.exportedUri != null }) " or your chosen folder" else "",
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
                DownloadRow(
                    row = row,
                    selecting = selecting,
                    selected = row.id in selected,
                    onClick = {
                        when {
                            selecting -> toggle(row.id)
                            row.downloadState == DownloadState.COMPLETED -> onPlay(row)
                        }
                    },
                    onLongClick = {
                        selecting = true
                        selectedIds = selected + row.id
                    },
                    onPause = onPause,
                    onResume = onResume,
                    onRetry = onRetry,
                    onCancel = onCancel,
                    onDelete = { confirm = DeleteRequest(listOf(row), all = false) },
                )
            }
        }
    }

    confirm?.let { request ->
        val count = request.rows.size
        val anyRunning = request.rows.any { it.downloadState in IN_PROGRESS }
        AlertDialog(
            onDismissRequest = { confirm = null },
            title = {
                Text(
                    when {
                        request.all -> "Delete all downloads?"
                        count == 1 -> "Remove download?"
                        else -> "Delete $count downloads?"
                    },
                )
            },
            text = {
                Text(
                    buildString {
                        append(if (count == 1) "The video file is deleted from your device." else "$count videos are deleted from your device.")
                        if (anyRunning) append(" Downloads still in progress are cancelled.")
                    },
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirm = null
                        onDelete(request.rows.map { it.id })
                        exitSelection()
                    },
                    modifier = Modifier.testTag("downloads-confirm-delete"),
                ) { Text("Delete") }
            },
            dismissButton = { TextButton(onClick = { confirm = null }) { Text("Cancel") } },
        )
    }
}

private data class DeleteRequest(val rows: List<DownloadEntity>, val all: Boolean)

private val IN_PROGRESS = setOf(DownloadState.RUNNING, DownloadState.QUEUED, DownloadState.PAUSED)

@Composable
private fun DownloadRow(
    row: DownloadEntity,
    selecting: Boolean,
    selected: Boolean,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    onPause: (Long) -> Unit,
    onResume: (Long) -> Unit,
    onRetry: (Long) -> Unit,
    onCancel: (Long) -> Unit,
    onDelete: () -> Unit,
) {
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
                if (state in IN_PROGRESS) {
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
            if (selecting) {
                Checkbox(checked = selected, onCheckedChange = { onClick() })
            } else {
                Row {
                    when (state) {
                        DownloadState.RUNNING, DownloadState.QUEUED -> IconButton(onClick = { onPause(row.id) }) { Icon(Icons.Filled.Pause, "Pause") }
                        DownloadState.PAUSED -> IconButton(onClick = { onResume(row.id) }) { Icon(Icons.Filled.Download, "Resume") }
                        DownloadState.FAILED, DownloadState.CANCELLED -> IconButton(onClick = { onRetry(row.id) }) { Icon(Icons.Filled.Refresh, "Retry") }
                        DownloadState.COMPLETED -> IconButton(onClick = onClick) { Icon(Icons.Filled.PlayArrow, "Play") }
                    }
                    if (state in IN_PROGRESS) {
                        IconButton(onClick = { onCancel(row.id) }) { Icon(Icons.Filled.Close, "Cancel") }
                    } else {
                        IconButton(onClick = onDelete) { Icon(Icons.Filled.Delete, "Delete") }
                    }
                }
            }
        },
        modifier = Modifier
            .testTag("download-${row.id}")
            .combinedClickable(onClick = onClick, onLongClick = onLongClick),
    )
}
