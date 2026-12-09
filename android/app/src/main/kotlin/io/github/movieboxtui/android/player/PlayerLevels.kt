package io.github.movieboxtui.android.player

import android.app.Activity
import android.media.AudioManager
import android.provider.Settings
import android.view.WindowManager
import kotlin.math.roundToInt

/**
 * Volume and brightness for the swipe gestures, as 0..1 levels.
 *
 * Volume is the media stream volume (the same one the phone's volume buttons change).
 * Brightness only affects the player window, like MX Player: leaving the player restores the
 * phone's own brightness setting.
 */
class PlayerLevels(private val activity: Activity) {
    private val audio = activity.getSystemService(AudioManager::class.java)
    private val maxVolume get() = audio?.getStreamMaxVolume(AudioManager.STREAM_MUSIC)?.coerceAtLeast(1) ?: 1

    fun get(level: VideoGestures.Level): Float = when (level) {
        VideoGestures.Level.VOLUME -> (audio?.getStreamVolume(AudioManager.STREAM_MUSIC) ?: 0).toFloat() / maxVolume
        VideoGestures.Level.BRIGHTNESS -> activity.window.attributes.screenBrightness.takeIf { it >= 0f } ?: systemBrightness()
    }

    /** Applies [value] and returns the level actually set (volume moves in whole steps). */
    fun set(level: VideoGestures.Level, value: Float): Float = when (level) {
        VideoGestures.Level.VOLUME -> {
            val step = (value.coerceIn(0f, 1f) * maxVolume).roundToInt()
            runCatching { audio?.setStreamVolume(AudioManager.STREAM_MUSIC, step, 0) }
            step.toFloat() / maxVolume
        }
        VideoGestures.Level.BRIGHTNESS -> {
            val brightness = value.coerceIn(MIN_BRIGHTNESS, 1f)
            activity.window.attributes = activity.window.attributes.apply { screenBrightness = brightness }
            brightness
        }
    }

    /** Hands brightness back to the system setting. */
    fun resetBrightness() {
        activity.window.attributes = activity.window.attributes.apply {
            screenBrightness = WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
        }
    }

    private fun systemBrightness(): Float =
        runCatching { Settings.System.getInt(activity.contentResolver, Settings.System.SCREEN_BRIGHTNESS) / 255f }
            .getOrDefault(0.5f)
            .coerceIn(MIN_BRIGHTNESS, 1f)

    private companion object {
        /** Never fully black: the screen must stay readable to swipe back up. */
        const val MIN_BRIGHTNESS = 0.01f
    }
}
