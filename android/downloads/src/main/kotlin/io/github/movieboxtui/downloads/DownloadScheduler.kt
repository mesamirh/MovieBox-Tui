package io.github.movieboxtui.downloads

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.workDataOf
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.data.db.DownloadEntity
import io.github.movieboxtui.data.repo.DownloadRepository
import io.github.movieboxtui.data.repo.DownloadState
import io.github.movieboxtui.data.repo.FtpServer
import io.github.movieboxtui.data.repo.downloadState
import io.github.movieboxtui.data.repo.io
import io.github.movieboxtui.data.settings.SettingsRepository
import java.io.File
import java.util.concurrent.TimeUnit

/** What to download for a catalog title or episode. */
data class TitleDownload(
    val providerKey: String,
    val subjectId: String,
    val title: String,
    val series: Boolean,
    val year: String?,
    val posterUrl: String?,
    val season: Int,
    val episode: Int,
    val episodeTitle: String?,
    val qualityLabel: String?,
    val preferredHeight: Int?,
    val releaseFilename: String?,
    val subtitleLanguage: String?,
)

/** Queue operations: one unique WorkManager job per download row. */
class DownloadScheduler(
    private val context: Context,
    private val repo: DownloadRepository,
    private val settings: SettingsRepository,
    private val core: MovieBoxCore,
) {
    private val workManager: WorkManager get() = WorkManager.getInstance(context)

    /** Queues a title; returns the existing row when it is already queued or finished. */
    suspend fun enqueue(item: TitleDownload): Long {
        repo.existing(item.providerKey, item.subjectId, item.season, item.episode)?.let { existing ->
            when (existing.downloadState) {
                DownloadState.COMPLETED, DownloadState.RUNNING, DownloadState.QUEUED -> return existing.id
                else -> {
                    repo.setState(existing.id, DownloadState.QUEUED)
                    schedule(existing.id)
                    return existing.id
                }
            }
        }
        val now = System.currentTimeMillis()
        val id = repo.insert(
            DownloadEntity(
                providerKey = item.providerKey,
                subjectId = item.subjectId,
                title = item.title,
                mediaKind = if (item.series) "series" else "movie",
                year = item.year,
                posterUrl = item.posterUrl,
                season = item.season,
                episode = item.episode,
                episodeTitle = item.episodeTitle,
                qualityLabel = item.qualityLabel,
                preferredHeight = item.preferredHeight,
                releaseFilename = item.releaseFilename,
                subtitleLanguage = item.subtitleLanguage,
                state = DownloadState.QUEUED.name,
                bytesDownloaded = 0,
                bytesTotal = null,
                filePath = null,
                exportedUri = null,
                subtitlePath = null,
                errorMessage = null,
                createdAt = now,
                updatedAt = now,
            ),
        )
        schedule(id)
        return id
    }

    suspend fun enqueueAll(items: List<TitleDownload>): List<Long> = items.map { enqueue(it) }

    suspend fun enqueueFtp(server: FtpServer, remotePath: String, size: Long?, qualityLabel: String?): Long {
        val now = System.currentTimeMillis()
        val name = remotePath.substringAfterLast('/')
        val id = repo.insert(
            DownloadEntity(
                sourceType = DownloadEntity.SOURCE_FTP,
                ftpServerId = server.id,
                remotePath = remotePath,
                providerKey = "ftp",
                subjectId = "${server.id}:$remotePath",
                title = name,
                mediaKind = "movie",
                year = null,
                posterUrl = null,
                season = 0,
                episode = 0,
                episodeTitle = server.label,
                qualityLabel = qualityLabel,
                preferredHeight = null,
                releaseFilename = name,
                subtitleLanguage = null,
                state = DownloadState.QUEUED.name,
                bytesDownloaded = 0,
                bytesTotal = size,
                filePath = null,
                exportedUri = null,
                subtitlePath = null,
                errorMessage = null,
                createdAt = now,
                updatedAt = now,
            ),
        )
        schedule(id)
        return id
    }

    suspend fun pause(id: Long) {
        repo.setState(id, DownloadState.PAUSED)
        workManager.cancelUniqueWork(workName(id))
    }

    suspend fun resume(id: Long) {
        repo.setState(id, DownloadState.QUEUED)
        schedule(id)
    }

    suspend fun retry(id: Long) = resume(id)

    /** Stops the download and removes its partial data. */
    suspend fun cancel(id: Long) {
        val row = repo.get(id) ?: return
        repo.setState(id, DownloadState.CANCELLED)
        workManager.cancelUniqueWork(workName(id))
        discardPartial(row)
    }

    /**
     * Deletes several downloads with their files, one after another (running ones are
     * cancelled first). One failure does not stop the rest.
     */
    suspend fun deleteAll(ids: Collection<Long>) {
        for (id in ids) {
            try {
                delete(id, deleteFiles = true)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (_: Exception) {
                // Keep going; the entry stays in the list and can be removed again.
            }
        }
    }

    /** Removes the row and, when asked, the downloaded file and its subtitle. */
    suspend fun delete(id: Long, deleteFiles: Boolean) {
        val row = repo.get(id) ?: return
        workManager.cancelUniqueWork(workName(id))
        discardPartial(row)
        if (deleteFiles) {
            io {
                row.filePath?.let { File(it).delete() }
                row.subtitlePath?.let { if (!it.startsWith("content:")) File(it).delete() }
                row.exportedUri?.let { MediaExporter.delete(context, it) }
                row.subtitlePath?.takeIf { it.startsWith("content:") }?.let { MediaExporter.delete(context, it) }
            }
        }
        repo.delete(id)
    }

    /** Re-applies constraints (e.g. after the Wi-Fi-only setting changed). */
    suspend fun reschedulePending() {
        repo.interrupted().forEach { schedule(it.id) }
    }

    private suspend fun discardPartial(row: DownloadEntity) {
        io {
            if (row.sourceType == DownloadEntity.SOURCE_FTP) {
                val dest = row.remotePath?.let { path ->
                    DownloadWorker.ftpDestination(DownloadEnvironment.downloadRoot(context), row.episodeTitle ?: "server", path)
                }
                dest?.let { File(it.path + ".part").delete() }
            } else {
                runCatching { core.discardPartialFor(DownloadWorker.requestFor(row, DownloadEnvironment.downloadRoot(context))) }
            }
        }
    }

    private suspend fun schedule(id: Long) {
        val wifiOnly = settings.current().downloadOnWifiOnly
        val request = OneTimeWorkRequestBuilder<DownloadWorker>()
            .setInputData(workDataOf(DownloadWorker.KEY_ID to id))
            .setConstraints(
                Constraints.Builder()
                    .setRequiredNetworkType(if (wifiOnly) NetworkType.UNMETERED else NetworkType.CONNECTED)
                    .setRequiresStorageNotLow(true)
                    .build(),
            )
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
            .addTag(TAG)
            .build()
        workManager.enqueueUniqueWork(workName(id), ExistingWorkPolicy.REPLACE, request)
    }

    companion object {
        const val TAG = "moviebox-download"
        fun workName(id: Long) = "download-$id"
    }
}
