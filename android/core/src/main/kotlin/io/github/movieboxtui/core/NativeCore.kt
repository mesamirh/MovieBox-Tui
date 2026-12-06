package io.github.movieboxtui.core

import android.content.Context
import io.github.movieboxtui.core.ffi.CoreConfig
import io.github.movieboxtui.core.ffi.MovieBoxCore
import java.io.File

/**
 * Owns the single native engine instance for the process.
 *
 * All upstream state (config.json, history.json, favorites.json, provider caches) lives in
 * app-private storage. `filesDir` survives app updates; `cacheDir` may be cleared by the OS.
 */
object NativeCore {
    @Volatile
    private var instance: MovieBoxCore? = null

    fun get(context: Context): MovieBoxCore =
        instance ?: synchronized(this) {
            instance ?: MovieBoxCore(configFor(context.applicationContext)).also { instance = it }
        }

    fun configFor(context: Context): CoreConfig = configFor(context.filesDir, context.cacheDir)

    fun configFor(filesDir: File, cacheDir: File, fileLogging: Boolean = true): CoreConfig =
        CoreConfig(
            configDir = File(filesDir, "moviebox/config").absolutePath,
            dataDir = File(filesDir, "moviebox/data").absolutePath,
            cacheDir = File(cacheDir, "moviebox").absolutePath,
            fileLogging = fileLogging,
        )
}
