package io.github.movieboxtui.android.ui.settings

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.movieboxtui.android.MovieBoxApplication
import io.github.movieboxtui.android.ui.components.Format
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.settings.AppSettings
import io.github.movieboxtui.data.settings.DownloadLocation
import io.github.movieboxtui.data.settings.QualityPreference
import io.github.movieboxtui.data.settings.ThemeMode
import io.github.movieboxtui.data.settings.UpdateChannel
import kotlinx.coroutines.launch

@Composable
fun SettingsGroup(title: String) {
    Text(title, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(start = 16.dp, top = 20.dp, bottom = 4.dp))
}

@Composable
fun SwitchRow(title: String, subtitle: String? = null, checked: Boolean, onChange: (Boolean) -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = subtitle?.let { { Text(it) } },
        trailingContent = { Switch(checked = checked, onCheckedChange = onChange) },
        modifier = Modifier.clickable { onChange(!checked) },
    )
}

@Composable
fun <T> ChoiceRow(title: String, current: T, options: List<T>, label: (T) -> String, onSelect: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(label(current)) },
        modifier = Modifier.clickable { open = true },
        trailingContent = {
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                options.forEach { option -> DropdownMenuItem(text = { Text(label(option)) }, onClick = { open = false; onSelect(option) }) }
            }
        },
    )
}

@Composable
fun LinkRow(title: String, subtitle: String? = null, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = subtitle?.let { { Text(it) } },
        trailingContent = { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null) },
        modifier = Modifier.clickable(onClick = onClick),
    )
}

private val subtitleLanguages = listOf(
    "en" to "English", "bn" to "Bengali", "hi" to "Hindi", "ar" to "Arabic", "es" to "Spanish", "fr" to "French",
    "pt" to "Portuguese", "id" to "Indonesian", "ms" to "Malay", "ta" to "Tamil", "te" to "Telugu", "ur" to "Urdu",
    "zh" to "Chinese", "ko" to "Korean", "ja" to "Japanese", "ru" to "Russian", "tr" to "Turkish", "de" to "German",
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(onBack: () -> Unit, onNetwork: () -> Unit, onFtpServers: () -> Unit, onAbout: () -> Unit) {
    val context = LocalContext.current
    val container = (context.applicationContext as MovieBoxApplication).container
    val settings by container.settings.settings.collectAsState(initial = AppSettings())
    val providers by container.catalog.providers.collectAsState()
    val scope = rememberCoroutineScope()
    var cacheBytes by remember { mutableLongStateOf(-1L) }
    var confirm by remember { mutableStateOf<Pair<String, () -> Unit>?>(null) }
    fun update(transform: (AppSettings) -> AppSettings) = scope.launch { container.settings.update(transform) }
    LaunchedEffect(Unit) {
        attempt { container.catalog.refreshProviders() }
        cacheBytes = attempt { container.catalog.cacheSize() }.getOrDefault(-1L)
    }
    val treePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri: Uri? ->
        if (uri != null) {
            context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
            update { it.copy(downloadLocation = DownloadLocation.CUSTOM_FOLDER, customDownloadTreeUri = uri.toString()) }
        }
    }

    Column(Modifier.fillMaxSize()) {
        TopAppBar(title = { Text("Settings") }, navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } })
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
            SettingsGroup("Playback")
            ChoiceRow("Default quality", settings.defaultQuality, QualityPreference.entries, { q -> q.maxHeight?.let { "${it}p" } ?: "Best available" }) { q -> update { it.copy(defaultQuality = q) } }
            ChoiceRow("Subtitle language", settings.subtitleLanguage, subtitleLanguages.map { it.first }, { code -> subtitleLanguages.firstOrNull { it.first == code }?.second ?: code }) { code -> update { it.copy(subtitleLanguage = code) } }
            SwitchRow("Subtitles on by default", checked = settings.subtitlesByDefault) { v -> update { it.copy(subtitlesByDefault = v) } }
            ChoiceRow("Default speed", settings.defaultPlaybackSpeed, listOf(0.75f, 1f, 1.25f, 1.5f, 2f), { "${it}×" }) { v -> update { it.copy(defaultPlaybackSpeed = v) } }
            SwitchRow("Resume where you left off", checked = settings.resumePlayback) { v -> update { it.copy(resumePlayback = v) } }
            SwitchRow("Play next episode automatically", checked = settings.autoPlayNextEpisode) { v -> update { it.copy(autoPlayNextEpisode = v) } }
            SwitchRow("Prefer an external player", "Open streams in VLC, MX Player or mpv when installed", settings.preferExternalPlayer) { v -> update { it.copy(preferExternalPlayer = v) } }

            SettingsGroup("Downloads")
            ChoiceRow(
                "Save finished downloads to",
                settings.downloadLocation,
                DownloadLocation.entries,
                {
                    when (it) {
                        DownloadLocation.APP_STORAGE -> "App storage (kept across updates, removed on uninstall)"
                        DownloadLocation.MOVIES_COLLECTION -> "Movies folder (Android 10+)"
                        DownloadLocation.CUSTOM_FOLDER -> "A folder you choose"
                    }
                },
            ) { loc ->
                if (loc == DownloadLocation.CUSTOM_FOLDER) treePicker.launch(null) else update { it.copy(downloadLocation = loc) }
            }
            ChoiceRow("Parallel downloads", settings.downloadConcurrency, listOf(1, 2, 3), { it.toString() }) { n -> update { it.copy(downloadConcurrency = n) } }
            SwitchRow("Download on Wi-Fi only", checked = settings.downloadOnWifiOnly) { v ->
                scope.launch { container.settings.update { it.copy(downloadOnWifiOnly = v) }; container.downloadScheduler.reschedulePending() }
            }

            SettingsGroup("Appearance")
            ChoiceRow("Theme", settings.theme, ThemeMode.entries, { it.name.lowercase().replaceFirstChar { c -> c.uppercase() } }) { t -> update { it.copy(theme = t) } }

            SettingsGroup("Providers")
            providers.forEach { p ->
                SwitchRow(
                    p.label,
                    when {
                        p.requiresBdixNetwork -> "Needs a BDIX (Bangladesh ISP) network"
                        p.id.name == "ADDONS" -> "Community Stremio-protocol addons"
                        else -> null
                    },
                    p.enabled,
                ) { v -> scope.launch { container.catalog.setProviderEnabled(p.id, v) } }
            }
            LinkRow("Network & BDIX", "Connection status and re-check", onNetwork)
            LinkRow("FTP servers", "Your own FTP/FTPS media libraries", onFtpServers)

            SettingsGroup("Storage & privacy")
            ListItem(
                headlineContent = { Text("Clear cache") },
                supportingContent = { Text(if (cacheBytes >= 0) "${Format.bytes(cacheBytes).ifEmpty { "0 KB" }} of cached pages, posters and guides" else "Cached pages, posters and guides") },
                modifier = Modifier.clickable {
                    scope.launch { attempt { container.catalog.clearCache() }; cacheBytes = attempt { container.catalog.cacheSize() }.getOrDefault(0L) }
                },
            )
            ListItem(headlineContent = { Text("Clear search history") }, modifier = Modifier.clickable { scope.launch { container.searchHistory.clear() } })
            ListItem(headlineContent = { Text("Clear watch history") }, modifier = Modifier.clickable { confirm = "Clear watch history?" to { scope.launch { container.library.clearHistory() } } })
            ListItem(headlineContent = { Text("Clear favorites") }, modifier = Modifier.clickable { confirm = "Clear all favorites?" to { scope.launch { container.library.clearFavorites() } } })
            Text(
                "No analytics or tracking. Your library, history and settings stay on this device.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(16.dp),
            )

            SettingsGroup("Updates")
            SwitchRow("Check for app updates", "Looks at the project's GitHub releases at most once a day", settings.autoCheckUpdates) { v -> update { it.copy(autoCheckUpdates = v) } }
            ChoiceRow("Update channel", settings.updateChannel, UpdateChannel.entries, { if (it == UpdateChannel.BETA) "Beta (pre-releases)" else "Stable" }) { c -> update { it.copy(updateChannel = c) } }
            HorizontalDivider()
            LinkRow("About", "Versions, updates, licenses, logs", onAbout)
        }
    }
    confirm?.let { (title, action) ->
        AlertDialog(
            onDismissRequest = { confirm = null },
            title = { Text(title) },
            text = { Text("This cannot be undone.") },
            confirmButton = { TextButton(onClick = { confirm = null; action() }) { Text("Clear") } },
            dismissButton = { TextButton(onClick = { confirm = null }) { Text("Cancel") } },
        )
    }
}
