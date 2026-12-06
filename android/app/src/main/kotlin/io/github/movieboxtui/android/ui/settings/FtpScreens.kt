package io.github.movieboxtui.android.ui.settings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.LockOpen
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Storage
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.movieboxtui.android.MainActivity
import io.github.movieboxtui.android.MovieBoxApplication
import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.android.ui.components.ErrorState
import io.github.movieboxtui.android.ui.components.MessageState
import io.github.movieboxtui.android.ui.search.FtpFileRow
import io.github.movieboxtui.core.ffi.CoreException
import io.github.movieboxtui.core.ffi.FtpEntry
import io.github.movieboxtui.core.ffi.FtpEntryKind
import io.github.movieboxtui.core.ffi.FtpServerInfo
import io.github.movieboxtui.data.repo.FtpServer
import io.github.movieboxtui.data.repo.FtpServerDraft
import io.github.movieboxtui.data.repo.FtpServerRepository
import io.github.movieboxtui.data.repo.attempt
import io.github.movieboxtui.data.repo.userMessage
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FtpServersScreen(onBack: () -> Unit, onEdit: (Long) -> Unit, onBrowse: (Long) -> Unit) {
    val container = (LocalContext.current.applicationContext as MovieBoxApplication).container
    val servers by container.ftpServers.servers.collectAsState(initial = emptyList())
    val scope = rememberCoroutineScope()
    var deleting by remember { mutableStateOf<FtpServer?>(null) }
    Scaffold(
        topBar = { TopAppBar(title = { Text("FTP servers") }, navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } }) },
        floatingActionButton = { FloatingActionButton(onClick = { onEdit(-1) }) { Icon(Icons.Filled.Add, "Add server") } },
    ) { padding ->
        if (servers.isEmpty()) {
            MessageState(
                Icons.Filled.Storage,
                "No FTP servers yet",
                "Add a home NAS, ISP or campus FTP library. The app only connects to servers you add.",
                modifier = Modifier.padding(padding),
            )
        } else {
            LazyColumn(Modifier.padding(padding)) {
                items(servers, key = { it.id }) { server ->
                    ListItem(
                        headlineContent = { Text(server.label) },
                        supportingContent = {
                            Text("${server.host}:${server.port}${server.rootDir} · " + when {
                                server.useTls -> "FTPS (encrypted)"
                                server.isAnonymous -> "FTP, anonymous"
                                else -> "FTP, unencrypted"
                            })
                        },
                        leadingContent = { Icon(if (server.useTls) Icons.Filled.Lock else Icons.Filled.LockOpen, null) },
                        trailingContent = {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Switch(checked = server.enabled, onCheckedChange = { scope.launch { container.ftpServers.setEnabled(server.id, it) } })
                                IconButton(onClick = { onEdit(server.id) }) { Icon(Icons.Filled.Edit, "Edit") }
                                IconButton(onClick = { deleting = server }) { Icon(Icons.Filled.Delete, "Remove") }
                            }
                        },
                        modifier = Modifier.clickable { onBrowse(server.id) },
                    )
                }
            }
        }
    }
    deleting?.let { server ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("Remove ${server.label}?") },
            text = { Text("Its saved password is deleted too. Downloaded files stay on your device.") },
            confirmButton = { TextButton(onClick = { deleting = null; scope.launch { container.ftpServers.delete(server.id) } }) { Text("Remove") } },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FtpServerEditScreen(serverId: Long, onDone: () -> Unit) {
    val container = (LocalContext.current.applicationContext as MovieBoxApplication).container
    val scope = rememberCoroutineScope()
    var loaded by remember { mutableStateOf(serverId < 0) }
    var name by remember { mutableStateOf("") }
    var host by remember { mutableStateOf("") }
    var port by remember { mutableStateOf("21") }
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var hasStoredPassword by remember { mutableStateOf(false) }
    var tls by remember { mutableStateOf(false) }
    var pinned by remember { mutableStateOf<String?>(null) }
    var rootDir by remember { mutableStateOf("/") }
    var latin1 by remember { mutableStateOf(false) }
    var acknowledged by remember { mutableStateOf(false) }
    var testing by remember { mutableStateOf(false) }
    var testResult by remember { mutableStateOf<String?>(null) }
    var testInfo by remember { mutableStateOf<FtpServerInfo?>(null) }
    var untrusted by remember { mutableStateOf<String?>(null) }
    var warnCleartext by remember { mutableStateOf(false) }

    LaunchedEffect(serverId) {
        if (serverId >= 0) {
            container.ftpServers.get(serverId)?.let { s ->
                name = s.name; host = s.host; port = s.port.toString(); username = s.username.orEmpty()
                hasStoredPassword = s.hasPassword; tls = s.useTls; pinned = s.pinnedCertSha256; rootDir = s.rootDir
                latin1 = s.latin1; acknowledged = s.cleartextAcknowledged
            }
            loaded = true
        }
    }

    fun draft(ack: Boolean = acknowledged) = FtpServerDraft(
        id = serverId.takeIf { it >= 0 },
        name = name.ifBlank { host },
        host = host,
        port = port.toIntOrNull()?.coerceIn(1, 65535) ?: 21,
        username = username.ifBlank { null },
        password = password.takeIf { it.isNotEmpty() },
        useTls = tls,
        pinnedCertSha256 = pinned,
        rootDir = rootDir,
        latin1 = latin1,
        cleartextAcknowledged = ack,
    )

    fun test() {
        testing = true
        testResult = null
        testInfo = null
        scope.launch {
            val config = if (password.isEmpty() && hasStoredPassword && serverId >= 0) {
                container.ftpServers.connectionConfig(serverId)?.copy(host = host.trim(), port = (port.toIntOrNull() ?: 21).toUShort(), useTls = tls, pinnedCertSha256 = pinned, rootDir = FtpServerRepository.normaliseDir(rootDir))
            } else {
                null
            } ?: FtpServerRepository.configFor(draft())
            attempt { container.core.ftpTestConnection(config) }
                .onSuccess { testInfo = it; testResult = "Connected" }
                .onFailure { e ->
                    testResult = e.userMessage()
                    if (e is CoreException.UntrustedCertificate) untrusted = e.sha256
                }
            testing = false
        }
    }

    fun save(ack: Boolean) {
        scope.launch {
            container.ftpServers.save(draft(ack))
            onDone()
        }
    }

    Column(Modifier.fillMaxSize()) {
        TopAppBar(
            title = { Text(if (serverId >= 0) "Edit FTP server" else "Add FTP server") },
            navigationIcon = { IconButton(onClick = onDone) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
        )
        if (!loaded) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            return@Column
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            OutlinedTextField(name, { name = it }, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(host, { host = it.trim() }, label = { Text("Server address") }, placeholder = { Text("192.168.0.10 or ftp.example.lan") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(port, { port = it.filter(Char::isDigit).take(5) }, label = { Text("Port") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.fillMaxWidth())
            OutlinedTextField(username, { username = it }, label = { Text("User name (empty for anonymous)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(
                password,
                { password = it },
                label = { Text(if (hasStoredPassword) "Password (saved — leave empty to keep)" else "Password") },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                enabled = username.isNotBlank(),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(rootDir, { rootDir = it }, label = { Text("Start folder") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            SwitchRow("Use TLS (FTPS)", "Encrypts the password and the video data. Recommended.", tls) { tls = it }
            if (pinned != null) {
                ListItem(
                    headlineContent = { Text("Trusted certificate") },
                    supportingContent = { Text(pinned!!.chunked(2).take(8).joinToString(":") + "…", maxLines = 1) },
                    leadingContent = { Icon(Icons.Filled.PushPin, null) },
                    trailingContent = { TextButton(onClick = { pinned = null }) { Text("Forget") } },
                )
            }
            SwitchRow("Legacy file names (Latin-1)", "Turn on if folder names look garbled", latin1) { latin1 = it }
            if (!tls && username.isNotBlank()) {
                Text(
                    "Without TLS, FTP sends your password and videos unencrypted. Use this only on networks you trust.",
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                OutlinedButton(onClick = ::test, enabled = host.isNotBlank() && !testing) { Text("Test connection") }
                if (testing) CircularProgressIndicator(Modifier.padding(4.dp), strokeWidth = 2.dp)
            }
            testResult?.let { result ->
                Text(result, color = if (testInfo != null) MaterialTheme.colorScheme.tertiary else MaterialTheme.colorScheme.error)
                testInfo?.let { info ->
                    Text(
                        listOfNotNull(
                            if (info.encrypted) "Encrypted" else "Not encrypted",
                            if (info.supportsResume) "Seeking & resume supported" else "No seeking/resume (server lacks REST)",
                            info.homeDir?.let { "Home: $it" },
                        ).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
            Button(
                onClick = {
                    if (!tls && username.isNotBlank() && !acknowledged) warnCleartext = true else save(acknowledged)
                },
                enabled = host.isNotBlank(),
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Save") }
        }
    }
    if (warnCleartext) {
        AlertDialog(
            onDismissRequest = { warnCleartext = false },
            title = { Text("Save an unencrypted login?") },
            text = { Text("This server doesn't use TLS, so your user name and password travel over the network in plain text. Anyone on the same network could read them. The password is stored encrypted on this phone.") },
            confirmButton = { TextButton(onClick = { warnCleartext = false; save(true) }) { Text("I understand, save") } },
            dismissButton = { TextButton(onClick = { warnCleartext = false }) { Text("Cancel") } },
        )
    }
    untrusted?.let { sha ->
        AlertDialog(
            onDismissRequest = { untrusted = null },
            title = { Text("Trust this server's certificate?") },
            text = {
                Text("The server's certificate isn't issued by a trusted authority (common for home servers). Only trust it if this fingerprint matches the one on your server:\n\n${sha.chunked(2).joinToString(":")}")
            },
            confirmButton = { TextButton(onClick = { pinned = sha; untrusted = null; test() }) { Text("Trust") } },
            dismissButton = { TextButton(onClick = { untrusted = null }) { Text("Cancel") } },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FtpBrowserScreen(serverId: Long, path: String, onBack: () -> Unit, onOpenFolder: (String) -> Unit) {
    val context = LocalContext.current
    val container = (context.applicationContext as MovieBoxApplication).container
    val scope = rememberCoroutineScope()
    var server by remember { mutableStateOf<FtpServer?>(null) }
    var entries by remember { mutableStateOf<List<FtpEntry>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var reload by remember { mutableStateOf(0) }
    var message by remember { mutableStateOf<String?>(null) }
    val current = path.ifBlank { server?.rootDir ?: "/" }

    LaunchedEffect(serverId, path, reload) {
        server = container.ftpServers.get(serverId)
        val s = server ?: run { error = "This server was removed."; return@LaunchedEffect }
        val dir = path.ifBlank { s.rootDir }
        entries = null
        error = null
        val config = container.ftpServers.connectionConfig(serverId)
        if (config == null) {
            error = "The saved password can't be read anymore. Edit the server and enter it again."
            return@LaunchedEffect
        }
        attempt { container.core.ftpList(config, dir) }
            .onSuccess { entries = it }
            .onFailure { error = it.userMessage() }
    }

    Column(Modifier.fillMaxSize()) {
        TopAppBar(
            title = {
                Column {
                    Text(server?.label ?: "FTP", maxLines = 1)
                    Text(current, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.StartEllipsis)
                }
            },
            navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            actions = {
                IconButton(onClick = { reload++ }) { Icon(Icons.Filled.Refresh, "Refresh") }
                IconButton(onClick = {
                    scope.launch { container.ftpServers.setDefaultDirectory(serverId, current); message = "Start folder set to $current" }
                }) { Icon(Icons.Filled.PushPin, "Use as start folder") }
            },
        )
        message?.let { Text(it, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(16.dp, 4.dp)) }
        when {
            error != null -> ErrorState(error!!, onRetry = { reload++ })
            entries == null -> Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            entries!!.isEmpty() -> MessageState(Icons.Filled.FolderOpen, "This folder is empty")
            else -> LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
                items(entries!!, key = { it.path }) { entry ->
                    if (entry.kind == FtpEntryKind.FOLDER) {
                        ListItem(
                            headlineContent = { Text(entry.name) },
                            leadingContent = { Icon(Icons.Filled.Folder, null) },
                            modifier = Modifier.clickable { onOpenFolder(entry.path) },
                        )
                    } else {
                        val s = server
                        FtpFileRow(
                            entry,
                            onPlay = {
                                if (s != null && (entry.kind == FtpEntryKind.VIDEO || entry.kind == FtpEntryKind.AUDIO)) {
                                    context.startActivity(
                                        PlaybackRequest(PlaybackRequest.Kind.FTP, title = entry.media?.title ?: entry.name, subtitle = s.label, ftpServerId = s.id, ftpPath = entry.path).toIntent(context),
                                    )
                                }
                            },
                            onDownload = {
                                if (s != null) {
                                    (context as? MainActivity)?.requestNotificationPermissionIfNeeded()
                                    scope.launch {
                                        container.downloadScheduler.enqueueFtp(s, entry.path, entry.size?.toLong(), entry.media?.quality)
                                        message = "Added ${entry.name} to downloads"
                                    }
                                }
                            },
                        )
                    }
                }
            }
        }
    }
}
