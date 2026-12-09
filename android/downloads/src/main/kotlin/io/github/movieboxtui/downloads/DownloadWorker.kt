package io.github.movieboxtui.downloads

import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import androidx.work.CoroutineWorker
import androidx.work.ForegroundInfo
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import io.github.movieboxtui.core.ffi.DownloadControl
import io.github.movieboxtui.core.ffi.DownloadRequest
import io.github.movieboxtui.core.ffi.DownloadResult
import io.github.movieboxtui.core.ffi.MediaKind
import io.github.movieboxtui.core.ffi.providerFromKey
import io.github.movieboxtui.data.db.DownloadEntity
import io.github.movieboxtui.data.repo.DownloadState
import io.github.movieboxtui.data.repo.downloadState
import io.github.movieboxtui.data.repo.isTransient
import io.github.movieboxtui.data.repo.userMessage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File

/**
 * Runs one download in a WorkManager foreground worker (`dataSync`). The transfer itself is
 * the native engine's resumable download; this class handles queueing, progress reporting,
 * notifications, export and retry policy. Pause/cancel cancel the work: the native task is
 * aborted at its next await point and partial data stays resumable.
 */
class DownloadWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {

    override suspend fun doWork(): Result {
        val env = (applicationContext as? DownloadEnvironment.Provider)?.downloadEnvironment ?: return Result.failure()
        val id = inputData.getLong(KEY_ID, -1)
        val row = env.downloads.get(id) ?: return Result.success()
        if (row.downloadState in setOf(DownloadState.COMPLETED, DownloadState.CANCELLED, DownloadState.PAUSED)) {
            return Result.success()
        }
        DownloadNotifications.ensureChannels(applicationContext)
        val settings = env.settings.current()
        DownloadSlots.limit = settings.downloadConcurrency

        env.downloads.setState(id, DownloadState.QUEUED)
        while (!DownloadSlots.tryAcquire()) {
            delay(1_500)
        }
        try {
            setForegroundSafely(row.title, row.bytesDownloaded, row.bytesTotal)
            env.downloads.setState(id, DownloadState.RUNNING)
            val control = DownloadControl()
            val result = coroutineScope {
                val poller = launch {
                    while (isActive) {
                        delay(1_000)
                        val snap = control.snapshot()
                        val downloaded = snap.downloadedBytes.toLong()
                        val total = snap.totalBytes?.toLong()
                        env.downloads.runningProgress(id, downloaded, total)
                        setProgress(workDataOf(KEY_DOWNLOADED to downloaded, KEY_TOTAL to (total ?: -1L)))
                        setForegroundSafely(row.title, downloaded, total)
                    }
                }
                try {
                    transfer(env, row, control)
                } finally {
                    poller.cancel()
                }
            }
            if (!result.completed) {
                env.downloads.setState(id, DownloadState.PAUSED)
                return Result.success()
            }
            val fresh = env.downloads.get(id) ?: return Result.success()
            val exported = MediaExporter.export(applicationContext, File(result.filePath), result.subtitlePath?.let(::File), settings)
            env.downloads.update(
                fresh.copy(
                    state = DownloadState.COMPLETED.name,
                    filePath = if (exported == null) result.filePath else null,
                    exportedUri = exported?.video,
                    subtitlePath = if (exported == null) result.subtitlePath else exported.subtitle,
                    bytesDownloaded = result.bytes.toLong(),
                    bytesTotal = result.bytes.toLong(),
                    releaseFilename = result.releaseFilename,
                    qualityLabel = result.qualityLabel ?: fresh.qualityLabel,
                    errorMessage = null,
                ),
            )
            DownloadNotifications.result(applicationContext, id, row.title, result.note?.let { "Download complete. $it" } ?: "Download complete", null)
            return Result.success()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            val message = e.userMessage()
            return if (e.isTransient() && runAttemptCount < MAX_RETRIES) {
                env.downloads.setState(id, DownloadState.QUEUED, message)
                Result.retry()
            } else {
                env.downloads.setState(id, DownloadState.FAILED, message)
                DownloadNotifications.result(applicationContext, id, row.title, "Download failed: $message", null)
                Result.failure()
            }
        } finally {
            DownloadSlots.release()
        }
    }

    private suspend fun transfer(env: DownloadEnvironment, row: DownloadEntity, control: DownloadControl): DownloadResult {
        val root = DownloadEnvironment.downloadRoot(applicationContext)
        if (row.sourceType == DownloadEntity.SOURCE_FTP) {
            val serverId = row.ftpServerId ?: error("Missing FTP server.")
            val path = row.remotePath ?: error("Missing FTP path.")
            val server = env.ftpServers.get(serverId) ?: error("This FTP server was removed.")
            val config = env.ftpServers.connectionConfig(serverId, timeoutSecs = 20)
                ?: error("The saved password for ${server.label} can no longer be read. Enter it again.")
            val destination = ftpDestination(root, server.label, path)
            return env.core.ftpDownload(config, path, destination.absolutePath, control)
        }
        return env.core.download(requestFor(row, root), control)
    }

    private suspend fun setForegroundSafely(title: String, downloaded: Long, total: Long?) {
        val notification = DownloadNotifications.progress(applicationContext, title, downloaded, total, null, null)
        val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            ForegroundInfo(NOTIFICATION_ID_BASE + id.hashCode(), notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            ForegroundInfo(NOTIFICATION_ID_BASE + id.hashCode(), notification)
        }
        try {
            setForeground(info)
        } catch (e: IllegalStateException) {
            // Foreground start not allowed right now (background restrictions); the download
            // continues as a regular worker.
        }
    }

    companion object {
        const val KEY_ID = "download_id"
        const val KEY_DOWNLOADED = "downloaded"
        const val KEY_TOTAL = "total"
        private const val MAX_RETRIES = 3
        private const val NOTIFICATION_ID_BASE = 40_000

        fun requestFor(row: DownloadEntity, root: File) = DownloadRequest(
            provider = providerFromKey(row.providerKey) ?: error("Unknown provider ${row.providerKey}."),
            id = row.subjectId,
            title = row.title,
            kind = if (row.mediaKind == "series") MediaKind.SERIES else MediaKind.MOVIE,
            season = row.season.coerceAtLeast(0).toUInt(),
            episode = row.episode.coerceAtLeast(0).toUInt(),
            releaseFilename = row.releaseFilename,
            preferredHeight = row.preferredHeight?.coerceAtLeast(0)?.toUInt(),
            outputDir = root.absolutePath,
            subtitleLanguage = row.subtitleLanguage,
            siblingIds = emptyList(),
        )

        fun ftpDestination(root: File, serverLabel: String, remotePath: String): File =
            File(File(File(root, "FTP"), safeSegment(serverLabel)), safeSegment(remotePath.substringAfterLast('/')))

        private const val MAX_NAME = 120

        /** One path segment from server-supplied text: no separators, no dot-only names, extension kept. */
        private fun safeSegment(text: String): String {
            val cleaned = text.replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), "_").trim(' ', '.')
            if (cleaned.isEmpty()) return "file"
            if (cleaned.length <= MAX_NAME) return cleaned
            val ext = cleaned.substringAfterLast('.', "").takeIf { it.isNotEmpty() && it.length <= 10 }?.let { ".$it" }.orEmpty()
            return cleaned.take(MAX_NAME - ext.length).trimEnd(' ', '.') + ext
        }
    }
}
