package io.github.movieboxtui.data.repo

import android.content.Context
import android.util.Log
import java.io.File

/**
 * Keeps a copy of the upstream JSON stores (config, history, favourites, playlists, addons)
 * whenever the installed app version changes, in `files/moviebox/backups/<versionCode>/`.
 * Upstream evolves these files with serde defaults and never deletes unreadable ones (they are
 * rotated to `*.corrupt.<ts>`), so the copies are a belt-and-braces rollback point.
 */
object DataBackup {
    private const val TAG = "DataBackup"
    private const val MARKER = "last_backup_version"
    private const val KEEP = 3

    fun onAppStart(context: Context, versionCode: Long) {
        val root = File(context.filesDir, "moviebox")
        val marker = File(root, MARKER)
        val previous = marker.takeIf { it.exists() }?.readText()?.trim()?.toLongOrNull()
        if (previous == versionCode) return
        if (previous != null) {
            runCatching { snapshot(root, previous) }.onFailure { Log.w(TAG, "backup failed", it) }
        }
        runCatching {
            root.mkdirs()
            marker.writeText(versionCode.toString())
        }
    }

    /** Copies the JSON stores that exist into `backups/<label>/`. */
    fun snapshot(root: File, label: Long): File? {
        val sources = listOf("config", "data").map { File(root, it) }.filter { it.isDirectory }
        if (sources.isEmpty()) return null
        val target = File(root, "backups/$label")
        for (dir in sources) {
            dir.listFiles { f -> f.isFile && f.name.endsWith(".json") }?.forEach { file ->
                val dest = File(target, "${dir.name}/${file.name}")
                dest.parentFile?.mkdirs()
                file.copyTo(dest, overwrite = true)
            }
        }
        File(root, "backups").listFiles()?.sortedByDescending { it.lastModified() }?.drop(KEEP)?.forEach { it.deleteRecursively() }
        return target
    }
}
