package io.github.movieboxtui.android.player

import io.github.movieboxtui.data.settings.VideoFit
import kotlin.math.abs

/**
 * MX Player-style swipe and pinch rules for the video surface. Pure logic so it can be tested
 * without a device; [PlayerActivity] feeds it touch positions.
 *
 * * Vertical swipe on the left half → screen brightness, on the right half → volume. Dragging
 *   the full height of the screen spans the whole range; up raises, down lowers.
 * * Swipes starting near the top or bottom edge are ignored so the system's notification
 *   shade and gesture navigation keep working.
 * * Pinch out (zoom in) fills the screen by cropping; pinch in (zoom out) returns to Fit.
 */
object VideoGestures {
    enum class Level { BRIGHTNESS, VOLUME }

    /** Share of the height at the top and bottom where swipes are left to the system. */
    const val EDGE = 0.08f

    /** How much of the view height a drag must cover to go from 0 % to 100 %. */
    const val SWIPE_SPAN = 0.8f

    const val ZOOM_IN = 1.15f
    const val ZOOM_OUT = 0.87f

    fun levelFor(xFraction: Float): Level = if (xFraction < 0.5f) Level.BRIGHTNESS else Level.VOLUME

    /** Whether a drag of ([dx], [dy]) pixels that began at [startYFraction] is a level swipe. */
    fun isLevelSwipe(dx: Float, dy: Float, touchSlop: Float, startYFraction: Float): Boolean =
        abs(dy) > touchSlop && abs(dy) > abs(dx) * 1.5f && startYFraction in EDGE..(1f - EDGE)

    /** The level after dragging [dyPx] pixels (negative = up) from [start] on a view [heightPx] tall. */
    fun level(start: Float, dyPx: Float, heightPx: Int): Float =
        if (heightPx <= 0) start else (start - dyPx / (heightPx * SWIPE_SPAN)).coerceIn(0f, 1f)

    /** The fit after a pinch whose accumulated scale factor is [scale]. */
    fun fitAfterPinch(current: VideoFit, scale: Float): VideoFit = when {
        scale >= ZOOM_IN && current == VideoFit.FIT -> VideoFit.CROP
        scale <= ZOOM_OUT -> VideoFit.FIT
        else -> current
    }

    /** The fit button cycles Fit → Stretch → Crop → Fit. */
    fun nextFit(current: VideoFit): VideoFit = when (current) {
        VideoFit.FIT -> VideoFit.STRETCH
        VideoFit.STRETCH -> VideoFit.CROP
        VideoFit.CROP -> VideoFit.FIT
    }

    fun label(fit: VideoFit): String = when (fit) {
        VideoFit.FIT -> "Fit to screen"
        VideoFit.STRETCH -> "Stretch"
        VideoFit.CROP -> "Crop"
    }
}
