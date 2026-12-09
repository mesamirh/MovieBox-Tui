package io.github.movieboxtui.android

import android.app.Application
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.media3.common.Player
import androidx.media3.exoplayer.SeekParameters
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.movieboxtui.android.player.KeepScreenOn
import io.github.movieboxtui.android.player.LockedOverlay
import io.github.movieboxtui.android.player.PlayerViewModel
import io.github.movieboxtui.android.player.ProgressWriter
import io.github.movieboxtui.android.player.UNLOCK_BUTTON_VISIBLE_MS
import io.github.movieboxtui.player.PlaybackSpec
import io.github.movieboxtui.player.PlayerFactory
import io.github.movieboxtui.player.PlayerPreferences
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import okhttp3.OkHttpClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.annotation.Config
import java.util.Collections

@RunWith(AndroidJUnit4::class)
@Config(application = Application::class)
class PlayerBehaviourTest {
    @get:Rule val compose = createComposeRule()

    // ---- the screen stays on while playing, and only then ----------------------------------

    @Test
    fun screenStaysOnOnlyWhilePlayingOrBuffering() {
        val none = Player.PLAYBACK_SUPPRESSION_REASON_NONE
        assertTrue(KeepScreenOn.shouldKeepOn(true, Player.STATE_READY, none, failed = false))
        assertTrue(KeepScreenOn.shouldKeepOn(true, Player.STATE_BUFFERING, none, failed = false)) // e.g. after a seek
        assertFalse(KeepScreenOn.shouldKeepOn(false, Player.STATE_READY, none, failed = false)) // paused
        assertFalse(KeepScreenOn.shouldKeepOn(true, Player.STATE_ENDED, none, failed = false))
        assertFalse(KeepScreenOn.shouldKeepOn(true, Player.STATE_IDLE, none, failed = false))
        assertFalse(KeepScreenOn.shouldKeepOn(true, Player.STATE_READY, none, failed = true))
        assertFalse(KeepScreenOn.shouldKeepOn(true, Player.STATE_READY, Player.PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS, failed = false))
    }

    @Test
    fun keepScreenOnDrivesTheWindowFlag() {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        val keep = KeepScreenOn(activity.window)
        fun flagged() = activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON != 0
        keep.apply(true)
        assertTrue(flagged())
        keep.apply(false)
        assertFalse(flagged())
    }

    // ---- progress saves survive the screen closing and stay in order ------------------------

    @Test
    fun progressSavesRunInOrderEvenAfterTheScreenScopeIsCancelled() = runBlocking {
        val appScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val writer = ProgressWriter(appScope)
        val written = Collections.synchronizedList(mutableListOf<Int>())
        val screenScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        screenScope.launch {
            writer.enqueue { delay(50); written += 1_800 } // slow write
            writer.enqueue { written += 3_000 }
        }.join()
        screenScope.cancel() // the player closes right away
        writer.enqueue { error("disk full") } // a failing write does not block the next
        writer.enqueue { written += 3_010 }
        withTimeout(5_000) { writer.flush() }
        assertEquals(listOf(1_800, 3_000, 3_010), written.toList())
        appScope.cancel()
    }

    // ---- lock -----------------------------------------------------------------------------

    @Test
    fun lockSwallowsTouchesAndOnlyTheUnlockButtonEndsIt() {
        var underneathClicks by mutableIntStateOf(0)
        var locked by mutableStateOf(true)
        compose.setContent {
            Box(Modifier.fillMaxSize().clickable { underneathClicks++ }) { Text("video") }
            if (locked) LockedOverlay(onUnlock = { locked = false })
        }
        compose.onRoot().performTouchInput { click(center) }
        compose.waitForIdle()
        assertEquals(0, underneathClicks) // the video never sees the tap
        compose.onNodeWithTag("player-unlock").assertIsDisplayed()

        compose.mainClock.advanceTimeBy(UNLOCK_BUTTON_VISIBLE_MS + 500)
        compose.waitForIdle()
        compose.onNodeWithTag("player-unlock").assertDoesNotExist() // hides itself
        compose.onRoot().performTouchInput { click(centerLeft) } // any tap brings it back
        compose.waitForIdle()
        compose.onNodeWithTag("player-unlock").assertIsDisplayed().performClick()
        compose.waitForIdle()
        assertFalse(locked)
        compose.onNodeWithTag("player-lock").assertDoesNotExist()
        assertEquals(0, underneathClicks)
    }

    // ---- subtitles and player tuning ------------------------------------------------------

    @Test
    fun repeatedSubtitleNamesAreNumbered() {
        assertEquals(
            listOf("English", "Bangla", "English 2", "English 3"),
            PlayerViewModel.menuLabels(listOf("English", "Bangla", "English", "English")),
        )
    }

    @Test
    fun playerSeeksToKeyframesAndStartsOnASmallBuffer() {
        val spec = PlaybackSpec("http://127.0.0.1/video.mp4", null, emptyList(), null, "t", null, emptyList(), 0)
        val player = PlayerFactory(ApplicationProvider.getApplicationContext(), OkHttpClient()).create(spec, PlayerPreferences(null, null))
        try {
            assertEquals(SeekParameters.CLOSEST_SYNC, player.seekParameters)
            assertTrue(PlayerFactory.START_BUFFER_MS < 2_500 && PlayerFactory.MAX_BUFFER_MS <= 60_000)
        } finally {
            player.release()
        }
    }
}
