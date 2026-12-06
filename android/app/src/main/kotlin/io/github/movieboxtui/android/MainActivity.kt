package io.github.movieboxtui.android

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.LiveTv
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.VideoLibrary
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.toRoute
import io.github.movieboxtui.android.navigation.AboutRoute
import io.github.movieboxtui.android.navigation.DetailsRoute
import io.github.movieboxtui.android.navigation.DownloadsRoute
import io.github.movieboxtui.android.navigation.FtpBrowseRoute
import io.github.movieboxtui.android.navigation.FtpEditRoute
import io.github.movieboxtui.android.navigation.FtpServersRoute
import io.github.movieboxtui.android.navigation.HomeRoute
import io.github.movieboxtui.android.navigation.LibraryRoute
import io.github.movieboxtui.android.navigation.LiveTvRoute
import io.github.movieboxtui.android.navigation.NetworkSettingsRoute
import io.github.movieboxtui.android.navigation.SearchRoute
import io.github.movieboxtui.android.navigation.SettingsRoute
import io.github.movieboxtui.android.ui.details.DetailsScreen
import io.github.movieboxtui.android.ui.downloads.DownloadsScreen
import io.github.movieboxtui.android.ui.home.HomeScreen
import io.github.movieboxtui.android.ui.library.LibraryScreen
import io.github.movieboxtui.android.ui.livetv.LiveTvScreen
import io.github.movieboxtui.android.ui.search.SearchScreen
import io.github.movieboxtui.android.ui.settings.AboutScreen
import io.github.movieboxtui.android.ui.settings.FtpBrowserScreen
import io.github.movieboxtui.android.ui.settings.FtpServerEditScreen
import io.github.movieboxtui.android.ui.settings.FtpServersScreen
import io.github.movieboxtui.android.ui.settings.NetworkSettingsScreen
import io.github.movieboxtui.android.ui.settings.SettingsScreen
import io.github.movieboxtui.android.ui.theme.MovieBoxTheme
import io.github.movieboxtui.core.ffi.AppRelease
import io.github.movieboxtui.data.settings.AppSettings
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val notificationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val container = (application as MovieBoxApplication).container
        setContent {
            val settings by container.settings.settings.collectAsState(initial = AppSettings())
            MovieBoxTheme(settings.theme) { AppRoot() }
        }
    }

    /** Asked the first time a download is queued (Android 13+), not at launch. */
    fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}

private data class Tab(val label: String, val icon: ImageVector, val route: Any)

private val tabs = listOf(
    Tab("Home", Icons.Filled.Home, HomeRoute),
    Tab("Search", Icons.Filled.Search, SearchRoute),
    Tab("Live TV", Icons.Filled.LiveTv, LiveTvRoute),
    Tab("Library", Icons.Filled.VideoLibrary, LibraryRoute),
    Tab("Downloads", Icons.Filled.Download, DownloadsRoute),
)

@Composable
fun AppRoot() {
    val nav = rememberNavController()
    val backStack by nav.currentBackStackEntryAsState()
    val destination = backStack?.destination
    val onTab = tabs.any { tab -> destination?.hasRoute(tab.route::class) == true }
    val container = (LocalContext.current.applicationContext as MovieBoxApplication).container
    val updatePrompt by container.updates.prompt.collectAsState()
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) { container.updates.maybeAutoCheck() }
    updatePrompt?.let { release ->
        UpdatePrompt(
            release,
            onView = {
                container.updates.dismissPrompt()
                nav.navigate(AboutRoute) { launchSingleTop = true }
            },
            onLater = { container.updates.dismissPrompt() },
            onSkip = { scope.launch { container.updates.skip(release) } },
        )
    }
    Scaffold(
        bottomBar = {
            if (onTab) {
                NavigationBar {
                    tabs.forEach { tab ->
                        NavigationBarItem(
                            selected = destination?.hasRoute(tab.route::class) == true,
                            onClick = {
                                nav.navigate(tab.route) {
                                    popUpTo(nav.graph.findStartDestination().id) { saveState = true }
                                    launchSingleTop = true
                                    restoreState = true
                                }
                            },
                            icon = { Icon(tab.icon, contentDescription = tab.label) },
                            label = { Text(tab.label) },
                        )
                    }
                }
            }
        },
    ) { padding ->
        NavHost(nav, startDestination = HomeRoute, modifier = Modifier.padding(bottom = padding.calculateBottomPadding())) {
            composable<HomeRoute> {
                HomeScreen(
                    onOpen = { nav.navigate(it) },
                    onSearch = { nav.navigate(SearchRoute) },
                    onSettings = { nav.navigate(SettingsRoute) },
                    onLiveTv = { nav.navigate(LiveTvRoute) },
                )
            }
            composable<SearchRoute> { SearchScreen(onOpen = { nav.navigate(it) }, onFtpBrowse = { nav.navigate(it) }) }
            composable<LiveTvRoute> { LiveTvScreen() }
            composable<LibraryRoute> { LibraryScreen(onOpen = { nav.navigate(it) }) }
            composable<DownloadsRoute> { DownloadsScreen() }
            composable<DetailsRoute> { entry -> DetailsScreen(entry.toRoute(), onBack = { nav.popBackStack() }, onOpen = { nav.navigate(it) }) }
            composable<SettingsRoute> {
                SettingsScreen(
                    onBack = { nav.popBackStack() },
                    onNetwork = { nav.navigate(NetworkSettingsRoute) },
                    onFtpServers = { nav.navigate(FtpServersRoute) },
                    onAbout = { nav.navigate(AboutRoute) },
                )
            }
            composable<NetworkSettingsRoute> { NetworkSettingsScreen(onBack = { nav.popBackStack() }, onFtpServers = { nav.navigate(FtpServersRoute) }) }
            composable<FtpServersRoute> {
                FtpServersScreen(
                    onBack = { nav.popBackStack() },
                    onEdit = { nav.navigate(FtpEditRoute(it)) },
                    onBrowse = { nav.navigate(FtpBrowseRoute(it)) },
                )
            }
            composable<FtpEditRoute> { entry -> FtpServerEditScreen(entry.toRoute<FtpEditRoute>().serverId, onDone = { nav.popBackStack() }) }
            composable<FtpBrowseRoute> { entry ->
                val route = entry.toRoute<FtpBrowseRoute>()
                FtpBrowserScreen(route.serverId, route.path, onBack = { nav.popBackStack() }, onOpenFolder = { nav.navigate(FtpBrowseRoute(route.serverId, it)) })
            }
            composable<AboutRoute> { AboutScreen(onBack = { nav.popBackStack() }) }
        }
    }
}

/** Shown once when the automatic check finds a newer release; nothing downloads without a tap. */
@Composable
private fun UpdatePrompt(release: AppRelease, onView: () -> Unit, onLater: () -> Unit, onSkip: () -> Unit) {
    AlertDialog(
        onDismissRequest = onLater,
        title = { Text("Update available") },
        text = { Text("Version ${release.versionName} is available (you have ${BuildConfig.VERSION_NAME}). Open About to read the release notes and download it.") },
        confirmButton = { TextButton(onClick = onView) { Text("View update") } },
        dismissButton = {
            TextButton(onClick = onSkip) { Text("Skip this version") }
            TextButton(onClick = onLater) { Text("Later") }
        },
    )
}
