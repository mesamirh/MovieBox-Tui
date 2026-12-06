package io.github.movieboxtui.android.player

import android.content.Context
import android.content.Intent
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

@Serializable
data class EpisodeRef(val season: Int, val episode: Int, val title: String? = null)

/**
 * What the player should open. Serialised into the Activity intent, so it survives process
 * death; stream handles are an optimisation only (re-resolved when expired).
 */
@Serializable
data class PlaybackRequest(
    val kind: Kind,
    val title: String,
    val subtitle: String? = null,
    // Catalog titles
    val provider: String? = null,
    val id: String? = null,
    val series: Boolean = false,
    val year: String? = null,
    val posterUrl: String? = null,
    val season: Int = 0,
    val episode: Int = 0,
    val streamHandle: String? = null,
    val siblingIds: List<String> = emptyList(),
    val episodes: List<EpisodeRef> = emptyList(),
    // Direct URLs (Live TV)
    val url: String? = null,
    val playlist: String? = null,
    val channelId: String? = null,
    // FTP
    val ftpServerId: Long? = null,
    val ftpPath: String? = null,
    // Downloaded files
    val localUri: String? = null,
    val localSubtitle: String? = null,
) {
    enum class Kind { TITLE, URL, FTP, LOCAL }

    private val episodeIndex: Int
        get() = if (series) episodes.indexOfFirst { it.season == season && it.episode == episode } else -1

    /** The episode after the current one, crossing into the next season. */
    fun nextEpisode(): EpisodeRef? = episodeIndex.takeIf { it >= 0 }?.let { episodes.getOrNull(it + 1) }

    /** The episode before the current one, crossing back into the previous season. */
    fun previousEpisode(): EpisodeRef? = episodeIndex.takeIf { it > 0 }?.let { episodes.getOrNull(it - 1) }

    /** The same title at another episode; the stream is resolved again for that episode. */
    fun atEpisode(ref: EpisodeRef): PlaybackRequest = copy(
        season = ref.season,
        episode = ref.episode,
        streamHandle = null,
        subtitle = episodeLabel(ref.season, ref.episode, ref.title),
    )

    fun toIntent(context: Context): Intent =
        Intent(context, PlayerActivity::class.java).putExtra(EXTRA, json.encodeToString(serializer(), this))

    companion object {
        fun episodeLabel(season: Int, episode: Int, title: String?): String {
            val code = "S%02dE%02d".format(season, episode)
            return title?.takeIf { it.isNotBlank() && !it.equals("Episode $episode", ignoreCase = true) }?.let { "$code · $it" } ?: code
        }

        private const val EXTRA = "playback_request"
        private val json = Json { ignoreUnknownKeys = true }

        fun from(intent: Intent?): PlaybackRequest? =
            intent?.getStringExtra(EXTRA)?.let { runCatching { json.decodeFromString(serializer(), it) }.getOrNull() }
    }
}
