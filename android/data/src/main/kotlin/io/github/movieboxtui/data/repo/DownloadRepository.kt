package io.github.movieboxtui.data.repo

import io.github.movieboxtui.data.db.DownloadDao
import io.github.movieboxtui.data.db.DownloadEntity
import kotlinx.coroutines.flow.Flow

enum class DownloadState {
    QUEUED, RUNNING, PAUSED, FAILED, COMPLETED, CANCELLED;

    val isActive: Boolean get() = this == QUEUED || this == RUNNING

    companion object {
        fun of(name: String): DownloadState = entries.firstOrNull { it.name == name } ?: FAILED
    }
}

val DownloadEntity.downloadState: DownloadState get() = DownloadState.of(state)

class DownloadRepository(private val dao: DownloadDao) {
    val all: Flow<List<DownloadEntity>> = dao.observeAll()

    fun observe(id: Long): Flow<DownloadEntity?> = dao.observe(id)

    suspend fun get(id: Long): DownloadEntity? = dao.get(id)

    suspend fun insert(entity: DownloadEntity): Long = dao.insert(entity)

    suspend fun update(entity: DownloadEntity) = dao.update(entity.copy(updatedAt = System.currentTimeMillis()))

    suspend fun existing(providerKey: String, subjectId: String, season: Int, episode: Int): DownloadEntity? =
        dao.findFor(providerKey, subjectId, season, episode)

    suspend fun setState(id: Long, state: DownloadState, error: String? = null) {
        val row = dao.get(id) ?: return
        dao.update(row.copy(state = state.name, errorMessage = error, updatedAt = System.currentTimeMillis()))
    }

    suspend fun progress(id: Long, state: DownloadState, downloaded: Long, total: Long?) =
        dao.updateProgress(id, state.name, downloaded, total, null, System.currentTimeMillis())

    suspend fun runningProgress(id: Long, downloaded: Long, total: Long?) =
        dao.updateRunningProgress(id, downloaded, total, System.currentTimeMillis())

    /** Rows left RUNNING by a killed process are queued again on start. */
    suspend fun interrupted(): List<DownloadEntity> = dao.inStates(listOf(DownloadState.RUNNING.name, DownloadState.QUEUED.name))

    suspend fun delete(id: Long) = dao.delete(id)
}
