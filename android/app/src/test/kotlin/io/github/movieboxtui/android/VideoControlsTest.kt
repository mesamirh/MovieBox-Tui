package io.github.movieboxtui.android

import android.app.Application
import android.media.AudioManager
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.movieboxtui.android.player.PlayerLevels
import io.github.movieboxtui.android.player.VideoGestures
import io.github.movieboxtui.android.player.VideoGestures.Level
import io.github.movieboxtui.android.ui.downloads.DownloadsContent
import io.github.movieboxtui.data.db.DownloadEntity
import io.github.movieboxtui.data.repo.DownloadState
import io.github.movieboxtui.data.settings.VideoFit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.annotation.Config

@RunWith(AndroidJUnit4::class)
@Config(application = Application::class)
class VideoControlsTest {
    @get:Rule val compose = createComposeRule()

    // ---- swipe and pinch rules ------------------------------------------------------------

    @Test
    fun leftSideIsBrightnessRightSideIsVolume() {
        assertEquals(Level.BRIGHTNESS, VideoGestures.levelFor(0.2f))
        assertEquals(Level.VOLUME, VideoGestures.levelFor(0.8f))
    }

    @Test
    fun onlyClearlyVerticalSwipesAwayFromTheEdgesCount() {
        assertTrue(VideoGestures.isLevelSwipe(dx = 5f, dy = -60f, touchSlop = 16f, startYFraction = 0.5f))
        assertFalse(VideoGestures.isLevelSwipe(dx = 5f, dy = -10f, touchSlop = 16f, startYFraction = 0.5f)) // too short
        assertFalse(VideoGestures.isLevelSwipe(dx = 80f, dy = -60f, touchSlop = 16f, startYFraction = 0.5f)) // sideways
        assertFalse(VideoGestures.isLevelSwipe(dx = 0f, dy = 60f, touchSlop = 16f, startYFraction = 0.03f)) // notification shade
        assertFalse(VideoGestures.isLevelSwipe(dx = 0f, dy = -60f, touchSlop = 16f, startYFraction = 0.97f)) // gesture navigation
    }

    @Test
    fun swipingUpRaisesAndTheLevelStaysInRange() {
        val height = 1_000
        assertEquals(0.75f, VideoGestures.level(0.5f, dyPx = -200f, heightPx = height), 0.001f) // up by 25 % of the span
        assertEquals(0.25f, VideoGestures.level(0.5f, dyPx = 200f, heightPx = height), 0.001f)
        assertEquals(1f, VideoGestures.level(0.9f, dyPx = -2_000f, heightPx = height), 0f)
        assertEquals(0f, VideoGestures.level(0.1f, dyPx = 2_000f, heightPx = height), 0f)
    }

    @Test
    fun pinchSwitchesBetweenFitAndCropAndTheButtonCycles() {
        assertEquals(VideoFit.CROP, VideoGestures.fitAfterPinch(VideoFit.FIT, 1.4f)) // zoom in: fill the screen
        assertEquals(VideoFit.FIT, VideoGestures.fitAfterPinch(VideoFit.CROP, 0.7f)) // zoom out: normal
        assertEquals(VideoFit.FIT, VideoGestures.fitAfterPinch(VideoFit.STRETCH, 0.7f))
        assertEquals(VideoFit.FIT, VideoGestures.fitAfterPinch(VideoFit.FIT, 1.05f)) // too small to count
        assertEquals(VideoFit.STRETCH, VideoGestures.nextFit(VideoFit.FIT))
        assertEquals(VideoFit.CROP, VideoGestures.nextFit(VideoFit.STRETCH))
        assertEquals(VideoFit.FIT, VideoGestures.nextFit(VideoFit.CROP))
    }

    // ---- brightness and volume on a real window / audio service --------------------------

    @Test
    fun brightnessOnlyAffectsThePlayerWindowAndCanBeHandedBack() {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        val levels = PlayerLevels(activity)
        assertEquals(0.7f, levels.set(Level.BRIGHTNESS, 0.7f), 0.001f)
        assertEquals(0.7f, activity.window.attributes.screenBrightness, 0.001f)
        assertEquals(0.01f, levels.set(Level.BRIGHTNESS, 0f), 0.001f) // never fully black
        levels.resetBrightness()
        assertEquals(WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE, activity.window.attributes.screenBrightness, 0f)
    }

    @Test
    fun volumeMovesTheMediaVolumeInWholeSteps() {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        val audio = activity.getSystemService(AudioManager::class.java)
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        val levels = PlayerLevels(activity)
        val applied = levels.set(Level.VOLUME, 0.5f)
        assertEquals(Math.round(0.5f * max), audio.getStreamVolume(AudioManager.STREAM_MUSIC))
        assertEquals(applied, levels.get(Level.VOLUME), 0.001f)
        levels.set(Level.VOLUME, 1.5f)
        assertEquals(max, audio.getStreamVolume(AudioManager.STREAM_MUSIC))
    }

    // ---- downloads: select several, delete selected, delete all -------------------------

    private fun download(id: Long, title: String, state: DownloadState = DownloadState.COMPLETED) = DownloadEntity(
        id = id, providerKey = "moviebox", subjectId = "s$id", title = title, mediaKind = "movie", year = null,
        posterUrl = null, season = 0, episode = 0, episodeTitle = null, qualityLabel = "1080p", preferredHeight = 1080,
        releaseFilename = null, subtitleLanguage = null, state = state.name, bytesDownloaded = 100, bytesTotal = 100,
        filePath = null, exportedUri = null, subtitlePath = null, errorMessage = null, createdAt = 0, updatedAt = 0,
    )

    private val rows = listOf(download(1, "Alpha"), download(2, "Bravo"), download(3, "Charlie", DownloadState.RUNNING))

    private fun showDownloads(deleted: MutableList<List<Long>>, played: MutableList<Long> = mutableListOf()) {
        compose.setContent {
            DownloadsContent(
                rows = rows, freeBytes = null, onPlay = { played += it.id }, onPause = {}, onResume = {},
                onRetry = {}, onCancel = {}, onDelete = { deleted += it },
            )
        }
    }

    @Test
    fun longPressSelectsAndSeveralDownloadsAreDeletedTogether() {
        val deleted = mutableListOf<List<Long>>()
        val played = mutableListOf<Long>()
        showDownloads(deleted, played)
        compose.onNodeWithTag("download-1").performTouchInput { longClick() }
        compose.onNodeWithText("1 selected").assertIsDisplayed()
        compose.onNodeWithTag("download-3").performClick() // in selection mode a tap selects, never plays
        compose.onNodeWithText("2 selected").assertIsDisplayed()
        compose.onNodeWithTag("downloads-delete-selected").performClick()
        compose.onNodeWithText("Delete 2 downloads?").assertIsDisplayed()
        compose.onNodeWithText("2 videos are deleted from your device. Downloads still in progress are cancelled.").assertIsDisplayed()
        compose.onNodeWithTag("downloads-confirm-delete").performClick()
        assertEquals(listOf(listOf(1L, 3L)), deleted)
        assertTrue(played.isEmpty())
        compose.onNodeWithText("Downloads").assertIsDisplayed() // back to the normal list
    }

    @Test
    fun selectAllThenDeleteAndDeleteAllFromTheMenu() {
        val deleted = mutableListOf<List<Long>>()
        showDownloads(deleted)
        compose.onNodeWithTag("download-2").performTouchInput { longClick() }
        compose.onNodeWithTag("downloads-select-all").performClick()
        compose.onNodeWithText("3 selected").assertIsDisplayed()
        compose.onNodeWithTag("downloads-select-all").performClick() // again: select none
        compose.onNodeWithText("0 selected").assertIsDisplayed()
        compose.onNodeWithContentDescriptionStopSelecting()

        compose.onNodeWithTag("downloads-menu").performClick()
        compose.onNodeWithTag("downloads-delete-all").performClick()
        compose.onNodeWithText("Delete all downloads?").assertIsDisplayed()
        compose.onNodeWithTag("downloads-confirm-delete").performClick()
        assertEquals(listOf(listOf(1L, 2L, 3L)), deleted)
    }

    @Test
    fun cancellingTheConfirmationDeletesNothing() {
        val deleted = mutableListOf<List<Long>>()
        showDownloads(deleted)
        compose.onNodeWithTag("downloads-menu").performClick()
        compose.onNodeWithTag("downloads-delete-all").performClick()
        compose.onNodeWithText("Cancel").performClick()
        assertTrue(deleted.isEmpty())
    }

    private fun androidx.compose.ui.test.junit4.ComposeContentTestRule.onNodeWithContentDescriptionStopSelecting() {
        onNode(androidx.compose.ui.test.hasContentDescription("Stop selecting")).performClick()
        onNodeWithText("Downloads").assertIsDisplayed()
    }
}
