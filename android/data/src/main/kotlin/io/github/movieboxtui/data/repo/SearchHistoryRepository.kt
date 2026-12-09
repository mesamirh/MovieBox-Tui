package io.github.movieboxtui.data.repo

import io.github.movieboxtui.data.db.SearchHistoryDao
import io.github.movieboxtui.data.db.SearchHistoryEntity
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map

class SearchHistoryRepository(private val dao: SearchHistoryDao) {
    val recent: Flow<List<String>> = dao.observeRecent(30).map { rows -> rows.map { it.query } }

    suspend fun record(query: String) {
        val clean = query.trim()
        if (clean.isEmpty() || clean.length > 200) return
        dao.delete(clean)
        dao.upsert(SearchHistoryEntity(query = clean, searchedAt = System.currentTimeMillis()))
        dao.trim(KEEP)
    }

    suspend fun remove(query: String) = dao.delete(query)

    suspend fun clear() = dao.clear()

    private companion object {
        const val KEEP = 50
    }
}
