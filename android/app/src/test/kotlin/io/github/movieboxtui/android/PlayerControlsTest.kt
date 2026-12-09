package io.github.movieboxtui.android

import android.app.Application
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.movieboxtui.android.player.EpisodeAwarePlayer
import io.github.movieboxtui.android.player.EpisodeRef
import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.android.player.TapSeekGestures
import io.github.movieboxtui.android.player.TapSeekGestures.Action.Seek
import io.github.movieboxtui.android.player.TapSeekGestures.Zone
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

@RunWith(AndroidJUnit4::class)
@Config(application = Application::class)
class PlayerControlsTest {
    // ---- double-tap seeking --------------------------------------------------------------

    private val left = 0.1f
    private val middle = 0.5f
    private val right = 0.9f

    @Test
    fun doubleTapSeeksTenSecondsAndEachFurtherTapAddsTen() {
        val g = TapSeekGestures()
        assertEquals(TapSeekGestures.Result(null, scheduleSingleTap = true), g.onTap(1_000, right, seekable = true))
        assertEquals(Seek(Zone.RIGHT, 10_000, 10_000), g.onTap(1_200, right, true).action)
        assertEquals(Seek(Zone.RIGHT, 10_000, 20_000), g.onTap(1_700, right, true).action)
        assertEquals(Seek(Zone.RIGHT, 10_000, 30_000), g.onTap(2_300, right, true).action)
        assertTrue(g.streakActive(2_900))
        assertFalse(g.streakActive(3_200))
    }

    @Test
    fun leftSideSeeksBackward() {
        val g = TapSeekGestures()
        g.onTap(0, left, true)
        assertEquals(Seek(Zone.LEFT, -10_000, 10_000), g.onTap(250, left, true).action)
        assertEquals(Seek(Zone.LEFT, -10_000, 20_000), g.onTap(600, left, true).action)
    }

    @Test
    fun singleTapsOnlyToggleControls() {
        val g = TapSeekGestures()
        val first = g.onTap(0, right, true)
        assertNull(first.action)
        assertTrue(first.scheduleSingleTap)
        // Too slow for a double tap: another single tap.
        val second = g.onTap(1_000, right, true)
        assertNull(second.action)
        assertTrue(second.scheduleSingleTap)
    }

    @Test
    fun theStreakEndsAfterAPauseOrOnTheOtherSide() {
        val g = TapSeekGestures()
        g.onTap(0, right, true)
        g.onTap(200, right, true) // +10
        // A tap long after the streak starts over (single tap, no seek).
        assertNull(g.onTap(5_000, right, true).action)
        // Switching sides mid-streak: the left tap is a fresh first tap.
        g.onTap(6_000, right, true)
        g.onTap(6_200, right, true)
        assertNull(g.onTap(6_400, left, true).action)
        assertEquals(Seek(Zone.LEFT, -10_000, 10_000), g.onTap(6_600, left, true).action)
    }

    @Test
    fun middleDoubleTapPausesAndUnseekableStreamsNeverSeek() {
        val g = TapSeekGestures()
        g.onTap(0, middle, true)
        assertEquals(TapSeekGestures.Action.TogglePlayPause, g.onTap(200, middle, true).action)
        val live = TapSeekGestures()
        live.onTap(0, right, seekable = false)
        val second = live.onTap(200, right, seekable = false)
        assertNull(second.action)
        assertFalse(second.scheduleSingleTap)
    }

    // ---- episode navigation --------------------------------------------------------------

    private val episodes = listOf(EpisodeRef(1, 1, "Pilot"), EpisodeRef(1, 2, "Two"), EpisodeRef(2, 1, "New season"))

    private fun at(season: Int, episode: Int) = PlaybackRequest(
        kind = PlaybackRequest.Kind.TITLE,
        title = "Show",
        provider = "moviebox",
        id = "1",
        series = true,
        season = season,
        episode = episode,
        streamHandle = "old-handle",
        episodes = episodes,
    )

    @Test
    fun previousAndNextFollowTheEpisodeListAcrossSeasons() {
        assertNull(at(1, 1).previousEpisode())
        assertEquals(EpisodeRef(1, 2, "Two"), at(1, 1).nextEpisode())
        assertEquals(EpisodeRef(1, 1, "Pilot"), at(1, 2).previousEpisode()) // S1E2 → S1E1, not a restart
        assertEquals(EpisodeRef(2, 1, "New season"), at(1, 2).nextEpisode())
        assertEquals(EpisodeRef(1, 2, "Two"), at(2, 1).previousEpisode())
        assertNull(at(2, 1).nextEpisode())
        assertNull(at(1, 1).copy(series = false).nextEpisode())
    }

    @Test
    fun movingToAnEpisodeResolvesAFreshStream() {
        val next = at(1, 2).atEpisode(EpisodeRef(2, 1, "New season"))
        assertEquals(2, next.season)
        assertEquals(1, next.episode)
        assertNull(next.streamHandle)
        assertEquals("S02E01 · New season", next.subtitle)
        assertEquals("S01E03", PlaybackRequest.episodeLabel(1, 3, "Episode 3"))
    }

    @Test
    fun playerButtonsMoveBetweenEpisodes() {
        val exo = ExoPlayer.Builder(ApplicationProvider.getApplicationContext()).build()
        try {
            val calls = mutableListOf<String>()
            val middleEpisode = EpisodeAwarePlayer(exo, hasPrevious = true, hasNext = true, onPrevious = { calls += "previous" }, onNext = { calls += "next" })
            assertTrue(middleEpisode.isCommandAvailable(Player.COMMAND_SEEK_TO_NEXT))
            assertTrue(middleEpisode.isCommandAvailable(Player.COMMAND_SEEK_TO_PREVIOUS))
            assertTrue(middleEpisode.availableCommands.contains(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM))
            middleEpisode.seekToNext()
            middleEpisode.seekToPrevious()
            middleEpisode.seekToNextMediaItem()
            middleEpisode.seekToPreviousMediaItem()
            assertEquals(listOf("next", "previous", "next", "previous"), calls)

            val lastEpisode = EpisodeAwarePlayer(exo, hasPrevious = true, hasNext = false, onPrevious = {}, onNext = { calls += "unexpected" })
            assertFalse(lastEpisode.isCommandAvailable(Player.COMMAND_SEEK_TO_NEXT))
            lastEpisode.seekToNext()
            assertFalse("unexpected" in calls)
        } finally {
            exo.release()
        }
    }
}
