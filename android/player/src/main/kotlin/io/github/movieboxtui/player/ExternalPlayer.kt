package io.github.movieboxtui.player

import android.content.Context
import android.content.Intent
import android.net.Uri

/**
 * Hands a stream to another installed player (VLC, MX Player, mpv, ...) for formats the
 * built-in player cannot decode (for example DTS audio). Only `User-Agent`/`Referer` are
 * passed, via the MX Player "headers" extra that several players understand; cookies are
 * never handed to another app.
 */
object ExternalPlayer {
    fun intent(url: String, mimeType: String?, title: String, headers: List<Pair<String, String>>): Intent {
        val view = Intent(Intent.ACTION_VIEW)
            .setDataAndType(Uri.parse(url), mimeType ?: "video/*")
            .putExtra("title", title)
            .putExtra(Intent.EXTRA_TITLE, title)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val safeHeaders = headers.filter { (name, _) -> ScopedHeadersInterceptor.isAlwaysForwarded(name) }
        if (safeHeaders.isNotEmpty()) {
            view.putExtra("headers", safeHeaders.flatMap { listOf(it.first, it.second) }.toTypedArray())
        }
        return Intent.createChooser(view, title).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }

    fun canOpen(context: Context, url: String, mimeType: String?): Boolean {
        val view = Intent(Intent.ACTION_VIEW).setDataAndType(Uri.parse(url), mimeType ?: "video/*")
        return view.resolveActivity(context.packageManager) != null
    }
}
