package io.github.movieboxtui.android

import android.app.Application
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.disk.directory
import coil3.memory.MemoryCache
import coil3.request.crossfade
import io.github.movieboxtui.data.repo.DataBackup
import io.github.movieboxtui.downloads.DownloadEnvironment
import io.github.movieboxtui.downloads.DownloadNotifications

class MovieBoxApplication : Application(), DownloadEnvironment.Provider, SingletonImageLoader.Factory {
    val container by lazy { AppContainer(this) }

    override val downloadEnvironment: DownloadEnvironment get() = container

    override fun onCreate() {
        super.onCreate()
        DataBackup.onAppStart(this, BuildConfig.VERSION_CODE.toLong())
        DownloadNotifications.ensureChannels(this)
        container.network.start()
    }

    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context)
            .crossfade(true)
            .memoryCache { MemoryCache.Builder().maxSizePercent(context, 0.2).build() }
            .diskCache {
                DiskCache.Builder()
                    .directory(cacheDir.resolve("images"))
                    .maxSizeBytes(150L * 1024 * 1024)
                    .build()
            }
            .build()
}
