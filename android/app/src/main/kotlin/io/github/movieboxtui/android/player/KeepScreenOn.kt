package io.github.movieboxtui.android.player

import android.view.Window
import android.view.WindowManager
import androidx.media3.common.Player

/**
 * Keeps the display awake while a video is playing or about to play (buffering after a seek),
 * and lets the normal screen timeout apply again when it is paused, finished or failed.
 *
 * Uses the window's FLAG_KEEP_SCREEN_ON, which the system always honours for the foreground
 * activity — unlike View.keepScreenOn on a view nested inside Compose.
 */
class KeepScreenOn(private val window: Window) : Player.Listener {
    override fun onEvents(player: Player, events: Player.Events) {
        if (events.containsAny(
                Player.EVENT_PLAY_WHEN_READY_CHANGED,
                Player.EVENT_PLAYBACK_STATE_CHANGED,
                Player.EVENT_PLAYBACK_SUPPRESSION_REASON_CHANGED,
                Player.EVENT_PLAYER_ERROR,
            )
        ) {
            update(player)
        }
    }

    fun update(player: Player) = apply(
        shouldKeepOn(player.playWhenReady, player.playbackState, player.playbackSuppressionReason, player.playerError != null),
    )

    fun apply(keepOn: Boolean) {
        if (keepOn) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    companion object {
        fun shouldKeepOn(playWhenReady: Boolean, playbackState: Int, suppressionReason: Int, failed: Boolean): Boolean =
            playWhenReady && !failed &&
                suppressionReason == Player.PLAYBACK_SUPPRESSION_REASON_NONE &&
                (playbackState == Player.STATE_READY || playbackState == Player.STATE_BUFFERING)
    }
}
