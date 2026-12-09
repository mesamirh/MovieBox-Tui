package io.github.movieboxtui.android.ui.settings

import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Error
import androidx.compose.material.icons.filled.HelpOutline
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import io.github.movieboxtui.android.BuildConfig
import io.github.movieboxtui.android.MovieBoxApplication
import io.github.movieboxtui.android.network.Reachability
import io.github.movieboxtui.android.update.UpdateState
import io.github.movieboxtui.core.ffi.coreVersionInfo
import io.github.movieboxtui.data.settings.AppSettings
import kotlinx.coroutines.launch
import java.io.File
import java.text.DateFormat
import java.util.Date

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NetworkSettingsScreen(onBack: () -> Unit, onFtpServers: () -> Unit) {
    val container = (LocalContext.current.applicationContext as MovieBoxApplication).container
    val bdix by container.network.bdix.collectAsState()
    val online by container.network.online.collectAsState()
    val settings by container.settings.settings.collectAsState(initial = AppSettings())
    val scope = rememberCoroutineScope()

    Column(Modifier.fillMaxSize()) {
        TopAppBar(title = { Text("Network & BDIX") }, navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } })
        Column(Modifier.verticalScroll(rememberScrollState())) {
            ListItem(headlineContent = { Text("Connection") }, supportingContent = { Text(if (!online) "Offline" else if (bdix.onWifi) "Wi-Fi" else "Mobile or other network") })
            SettingsGroup("BDIX providers")
            Text(
                "CircleFTP and DhakaFlix only answer on Bangladeshi ISP networks that peer with BDIX. Wi-Fi alone does not guarantee access, so the app checks whenever your network changes.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp),
            )
            ReachabilityRow("CircleFTP", bdix.circleFtp)
            ReachabilityRow("DhakaFlix", bdix.dhakaFlix)
            bdix.checkedAtMillis?.let {
                Text("Last checked ${DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(it))}", style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 16.dp))
            }
            bdix.lastMessage?.let { Text(it, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(16.dp, 4.dp)) }
            Button(onClick = { container.network.recheck() }, modifier = Modifier.padding(16.dp)) { Text("Re-check BDIX") }
            SwitchRow("Check automatically when the network changes", checked = settings.autoProbeBdix) { v ->
                scope.launch { container.settings.update { it.copy(autoProbeBdix = v) } }
            }
            SettingsGroup("Network sources")
            LinkRow("FTP servers", "Add FTP/FTPS servers on your network", onFtpServers)
        }
    }
}

@Composable
private fun ReachabilityRow(name: String, reachability: Reachability) {
    ListItem(
        headlineContent = { Text(name) },
        supportingContent = {
            Text(
                when (reachability) {
                    Reachability.REACHABLE -> "Reachable — enabled"
                    Reachability.UNREACHABLE -> "Not reachable on this network"
                    Reachability.CHECKING -> "Checking…"
                    Reachability.UNKNOWN -> "Not checked yet"
                },
            )
        },
        leadingContent = {
            when (reachability) {
                Reachability.REACHABLE -> Icon(Icons.Filled.CheckCircle, null, tint = MaterialTheme.colorScheme.tertiary)
                Reachability.UNREACHABLE -> Icon(Icons.Filled.Error, null, tint = MaterialTheme.colorScheme.error)
                Reachability.CHECKING -> CircularProgressIndicator(strokeWidth = 2.dp)
                Reachability.UNKNOWN -> Icon(Icons.Filled.HelpOutline, null)
            }
        },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AboutScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    val container = (context.applicationContext as MovieBoxApplication).container
    val info = remember { coreVersionInfo() }
    val update by container.updates.state.collectAsState()
    val scope = rememberCoroutineScope()

    Column(Modifier.fillMaxSize()) {
        TopAppBar(title = { Text("About") }, navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } })
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            ListItem(headlineContent = { Text("MovieBox-Tui for Android") }, supportingContent = { Text("Version ${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})") })
            ListItem(headlineContent = { Text("MovieBox-Tui engine") }, supportingContent = { Text("${info.upstreamVersion} · commit ${info.upstreamCommit.take(12)}") })
            ListItem(headlineContent = { Text("Android API") }, supportingContent = { Text("API ${info.apiVersion} · adapter ${info.adapterVersion}") })
            Text(
                "A native front end for the open-source MovieBox-Tui project. It contains no analytics or tracking; everything you do stays on this device. Licensed MIT OR Apache-2.0.",
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(16.dp),
            )
            SettingsGroup("App updates")
            UpdateCard(update, enabled = container.updates.enabled,
                onCheck = { scope.launch { container.updates.check(manual = true) } },
                onDownload = { r -> scope.launch { container.updates.download(r) } },
                onSkip = { r -> scope.launch { container.updates.skip(r) } },
                onInstall = { ready ->
                    if (!container.updates.canInstall()) {
                        context.startActivity(container.updates.installPermissionIntent())
                    } else {
                        scope.launch { container.updates.install(ready) }
                    }
                },
            )
            SettingsGroup("Troubleshooting")
            ListItem(
                headlineContent = { Text("Share log file") },
                supportingContent = { Text("Logs never contain cookies, signed links or passwords.") },
                modifier = Modifier.padding(0.dp),
                trailingContent = {
                    TextButton(onClick = {
                        val path = container.catalog.logFilePath() ?: return@TextButton
                        val copy = File(context.cacheDir, "share/moviebox-tui.log").apply { parentFile?.mkdirs() }
                        File(path).copyTo(copy, overwrite = true)
                        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", copy)
                        context.startActivity(
                            Intent.createChooser(
                                Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
                                "Share log",
                            ),
                        )
                    }) { Text("Share") }
                },
            )
        }
    }
}

@Composable
private fun UpdateCard(
    state: UpdateState,
    enabled: Boolean,
    onCheck: () -> Unit,
    onDownload: (io.github.movieboxtui.core.ffi.AppRelease) -> Unit,
    onSkip: (io.github.movieboxtui.core.ffi.AppRelease) -> Unit,
    onInstall: (UpdateState.Ready) -> Unit,
) {
    Card(Modifier.fillMaxWidth().padding(16.dp)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            when (state) {
                UpdateState.Idle -> Text(if (enabled) "Check GitHub for a newer release." else "This is a debug build; updates are disabled.")
                UpdateState.Checking -> LinearProgressIndicator(Modifier.fillMaxWidth())
                UpdateState.UpToDate -> Text("You have the latest version.")
                is UpdateState.Available -> {
                    Text("Version ${state.release.versionName} is available", style = MaterialTheme.typography.titleMedium)
                    if (state.release.notes.isNotBlank()) Text(state.release.notes.take(1200), style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { onDownload(state.release) }) { Text("Download") }
                        OutlinedButton(onClick = { onSkip(state.release) }) { Text("Skip this version") }
                    }
                }
                is UpdateState.Downloading -> {
                    Text("Downloading ${state.release.versionName}…")
                    LinearProgressIndicator(progress = { state.fraction }, modifier = Modifier.fillMaxWidth())
                }
                is UpdateState.Ready -> {
                    Text("Verified: same app, same signing key, checksum matches.", style = MaterialTheme.typography.bodySmall)
                    Button(onClick = { onInstall(state) }) { Text("Install update") }
                }
                UpdateState.WaitingForUser -> Text("Confirm the installation in Android's dialog.")
                is UpdateState.Failed -> {
                    Text(state.message, color = MaterialTheme.colorScheme.error)
                    state.recovery?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                }
            }
            if (enabled && state !is UpdateState.Downloading && state !is UpdateState.Checking) {
                TextButton(onClick = onCheck) { Text("Check now") }
            }
        }
    }
}
