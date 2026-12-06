package io.github.movieboxtui.downloads

import android.content.Context
import android.os.Environment
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.data.repo.DownloadRepository
import io.github.movieboxtui.data.repo.FtpServerRepository
import io.github.movieboxtui.data.settings.SettingsRepository
import java.io.File

/**
 * What the download worker needs from the app. The Application implements
 * [DownloadEnvironment.Provider] so workers created by WorkManager can reach it.
 */
interface DownloadEnvironment {
    val core: MovieBoxCore
    val downloads: DownloadRepository
    val ftpServers: FtpServerRepository
    val settings: SettingsRepository

    interface Provider {
        val downloadEnvironment: DownloadEnvironment
    }

    companion object {
        /**
         * App-specific external storage: no storage permission, kept across app updates
         * (removed only on uninstall). Falls back to internal storage when unavailable.
         */
        fun downloadRoot(context: Context): File {
            val external = context.getExternalFilesDir(Environment.DIRECTORY_MOVIES)
            val base = if (external != null && Environment.getExternalStorageState(external) == Environment.MEDIA_MOUNTED) {
                external
            } else {
                File(context.filesDir, "downloads")
            }
            return File(base, "MovieBox").apply { mkdirs() }
        }
    }
}
