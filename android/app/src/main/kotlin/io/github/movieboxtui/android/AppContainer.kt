package io.github.movieboxtui.android

import android.content.Context
import io.github.movieboxtui.android.network.NetworkMonitor
import io.github.movieboxtui.android.player.ProgressWriter
import io.github.movieboxtui.android.update.UpdateManager
import io.github.movieboxtui.core.NativeCore
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.data.db.AppDatabase
import io.github.movieboxtui.data.db.DatabaseFactory
import io.github.movieboxtui.data.repo.CatalogRepository
import io.github.movieboxtui.data.repo.DownloadRepository
import io.github.movieboxtui.data.repo.FtpServerRepository
import io.github.movieboxtui.data.repo.LibraryRepository
import io.github.movieboxtui.data.repo.SearchHistoryRepository
import io.github.movieboxtui.data.repo.TvRepository
import io.github.movieboxtui.data.security.AndroidKeystoreKeyProvider
import io.github.movieboxtui.data.security.SecretCipher
import io.github.movieboxtui.data.settings.SettingsRepository
import io.github.movieboxtui.downloads.DownloadEnvironment
import io.github.movieboxtui.downloads.DownloadScheduler
import io.github.movieboxtui.player.PlayerFactory
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import okhttp3.OkHttpClient
import java.io.File
import java.util.concurrent.TimeUnit

/** Manual dependency container: one instance per process, created lazily. */
class AppContainer(private val context: Context) : DownloadEnvironment {
    val appScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    override val core: MovieBoxCore by lazy { NativeCore.get(context) }
    val database: AppDatabase by lazy { DatabaseFactory.open(context) }
    override val settings: SettingsRepository by lazy { SettingsRepository(context) }

    val okHttp: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .retryOnConnectionFailure(true)
            .build()
    }

    val catalog by lazy { CatalogRepository(core) }
    val library by lazy { LibraryRepository(core) }
    val searchHistory by lazy { SearchHistoryRepository(database.searchHistory()) }
    val tv by lazy { TvRepository(core, database.tv(), File(context.filesDir, "playlists")) }
    override val ftpServers by lazy {
        FtpServerRepository(database.ftpServers(), SecretCipher(AndroidKeystoreKeyProvider()))
    }
    override val downloads by lazy { DownloadRepository(database.downloads()) }
    val downloadScheduler by lazy { DownloadScheduler(context, downloads, settings, core) }
    val playerFactory by lazy { PlayerFactory(context, okHttp) }

    /** Watch-progress saves outlive the player screen and run strictly in order. */
    val progressWriter by lazy { ProgressWriter(appScope) }
    val network by lazy { NetworkMonitor(context, core, settings, catalog, appScope) }
    val updates by lazy { UpdateManager(context, core, settings) }
}
