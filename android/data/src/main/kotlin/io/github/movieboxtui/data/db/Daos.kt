package io.github.movieboxtui.data.db

import androidx.room.Dao
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.Query
import androidx.room.Update
import kotlinx.coroutines.flow.Flow

@Dao
interface DownloadDao {
    @Query("SELECT * FROM downloads ORDER BY created_at DESC")
    fun observeAll(): Flow<List<DownloadEntity>>

    @Query("SELECT * FROM downloads WHERE id = :id")
    suspend fun get(id: Long): DownloadEntity?

    @Query("SELECT * FROM downloads WHERE id = :id")
    fun observe(id: Long): Flow<DownloadEntity?>

    @Query("SELECT * FROM downloads WHERE state IN (:states) ORDER BY created_at ASC")
    suspend fun inStates(states: List<String>): List<DownloadEntity>

    @Query(
        "SELECT * FROM downloads WHERE provider_key = :providerKey AND subject_id = :subjectId " +
            "AND season = :season AND episode = :episode ORDER BY created_at DESC LIMIT 1",
    )
    suspend fun findFor(providerKey: String, subjectId: String, season: Int, episode: Int): DownloadEntity?

    @Insert
    suspend fun insert(entity: DownloadEntity): Long

    @Update
    suspend fun update(entity: DownloadEntity)

    @Query(
        "UPDATE downloads SET state = :state, bytes_downloaded = :downloaded, bytes_total = :total, " +
            "error_message = :error, updated_at = :now WHERE id = :id",
    )
    suspend fun updateProgress(id: Long, state: String, downloaded: Long, total: Long?, error: String?, now: Long)

    /** Progress only while still RUNNING, so a late tick never overrides a pause or cancel. */
    @Query(
        "UPDATE downloads SET bytes_downloaded = :downloaded, bytes_total = :total, updated_at = :now " +
            "WHERE id = :id AND state = 'RUNNING'",
    )
    suspend fun updateRunningProgress(id: Long, downloaded: Long, total: Long?, now: Long)

    @Query("DELETE FROM downloads WHERE id = :id")
    suspend fun delete(id: Long)
}

@Dao
interface SearchHistoryDao {
    @Query("SELECT * FROM search_history ORDER BY searched_at DESC LIMIT :limit")
    fun observeRecent(limit: Int): Flow<List<SearchHistoryEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun upsert(entity: SearchHistoryEntity)

    @Query("DELETE FROM search_history WHERE query = :query")
    suspend fun delete(query: String)

    @Query("DELETE FROM search_history")
    suspend fun clear()

    @Query("DELETE FROM search_history WHERE id NOT IN (SELECT id FROM search_history ORDER BY searched_at DESC LIMIT :keep)")
    suspend fun trim(keep: Int)
}

@Dao
interface TvDao {
    @Query("SELECT * FROM tv_favorites ORDER BY added_at DESC")
    fun observeFavorites(): Flow<List<TvFavoriteEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun addFavorite(entity: TvFavoriteEntity)

    @Query("DELETE FROM tv_favorites WHERE playlist = :playlist AND channel_id = :channelId")
    suspend fun removeFavorite(playlist: String, channelId: String)

    @Query("SELECT * FROM tv_recents ORDER BY watched_at DESC LIMIT :limit")
    fun observeRecents(limit: Int): Flow<List<TvRecentEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun addRecent(entity: TvRecentEntity)

    @Query("DELETE FROM tv_recents WHERE rowid NOT IN (SELECT rowid FROM tv_recents ORDER BY watched_at DESC LIMIT :keep)")
    suspend fun trimRecents(keep: Int)

    @Query("DELETE FROM tv_favorites WHERE playlist = :playlist")
    suspend fun removeFavoritesForPlaylist(playlist: String)

    @Query("DELETE FROM tv_recents WHERE playlist = :playlist")
    suspend fun removeRecentsForPlaylist(playlist: String)
}

@Dao
interface FtpServerDao {
    @Query("SELECT * FROM ftp_servers ORDER BY name COLLATE NOCASE")
    fun observeAll(): Flow<List<FtpServerEntity>>

    @Query("SELECT * FROM ftp_servers WHERE id = :id")
    suspend fun get(id: Long): FtpServerEntity?

    @Insert
    suspend fun insert(entity: FtpServerEntity): Long

    @Update
    suspend fun update(entity: FtpServerEntity)

    @Query("DELETE FROM ftp_servers WHERE id = :id")
    suspend fun delete(id: Long)
}
