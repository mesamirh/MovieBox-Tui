package io.github.movieboxtui.downloads

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

object DownloadNotifications {
    const val CHANNEL_PROGRESS = "downloads"
    const val CHANNEL_RESULTS = "download_results"

    fun ensureChannels(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_PROGRESS, "Downloads in progress", NotificationManager.IMPORTANCE_LOW),
        )
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_RESULTS, "Finished downloads", NotificationManager.IMPORTANCE_DEFAULT),
        )
    }

    fun progress(context: Context, title: String, downloaded: Long, total: Long?, contentIntent: PendingIntent?, cancelIntent: PendingIntent?): Notification {
        val builder = NotificationCompat.Builder(context, CHANNEL_PROGRESS)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title)
            .setContentText(formatProgress(downloaded, total))
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setContentIntent(contentIntent)
        if (total != null && total > 0) {
            builder.setProgress(1000, ((downloaded * 1000) / total).toInt().coerceIn(0, 1000), false)
        } else {
            builder.setProgress(0, 0, true)
        }
        if (cancelIntent != null) builder.addAction(0, "Pause", cancelIntent)
        return builder.build()
    }

    fun result(context: Context, id: Long, title: String, message: String, contentIntent: PendingIntent?) {
        val notification = NotificationCompat.Builder(context, CHANNEL_RESULTS)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle(title)
            .setContentText(message)
            .setStyle(NotificationCompat.BigTextStyle().bigText(message))
            .setAutoCancel(true)
            .setContentIntent(contentIntent)
            .build()
        val manager = NotificationManagerCompat.from(context)
        if (manager.areNotificationsEnabled()) {
            try {
                manager.notify((RESULT_BASE + id).toInt(), notification)
            } catch (_: SecurityException) {
                // Notification permission revoked: the Downloads screen still shows the result.
            }
        }
    }

    fun formatProgress(downloaded: Long, total: Long?): String {
        val done = formatBytes(downloaded)
        return if (total != null && total > 0) "$done of ${formatBytes(total)}" else done
    }

    fun formatBytes(bytes: Long): String = when {
        bytes >= 1L shl 30 -> String.format(java.util.Locale.US, "%.1f GB", bytes / (1L shl 30).toDouble())
        bytes >= 1L shl 20 -> String.format(java.util.Locale.US, "%.1f MB", bytes / (1L shl 20).toDouble())
        bytes >= 1L shl 10 -> String.format(java.util.Locale.US, "%.0f KB", bytes / (1L shl 10).toDouble())
        else -> "$bytes B"
    }

    private const val RESULT_BASE = 50_000L
}
