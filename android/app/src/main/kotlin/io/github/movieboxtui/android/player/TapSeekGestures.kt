package io.github.movieboxtui.android.player

/**
 * MX Player-style taps on the video:
 *
 * * double-tap the left or right side → seek back / forward [stepMs] (10 s);
 * * each further tap on the same side while the streak lasts adds another step (20 s, 30 s, …),
 *   applied immediately;
 * * double-tap the middle → play/pause;
 * * a single tap (no second tap within [doubleTapWindowMs]) shows or hides the controls.
 *
 * Pure logic with explicit timestamps so it can be tested without a device.
 */
class TapSeekGestures(
    val stepMs: Long = 10_000,
    val doubleTapWindowMs: Long = 300,
    val streakWindowMs: Long = 800,
) {
    enum class Zone { LEFT, CENTER, RIGHT }

    sealed interface Action {
        /** Seek by [deltaMs] now; [totalMs] is the streak's accumulated amount to display. */
        data class Seek(val zone: Zone, val deltaMs: Long, val totalMs: Long) : Action
        data object TogglePlayPause : Action
    }

    /** [action] to perform now; [scheduleSingleTap]: toggle the controls unless another tap arrives within [doubleTapWindowMs]. */
    data class Result(val action: Action?, val scheduleSingleTap: Boolean)

    private var lastTapAt = NEVER
    private var lastZone: Zone? = null
    private var streakZone: Zone? = null
    private var streakTotal = 0L
    private var lastSeekAt = NEVER

    fun zoneOf(xFraction: Float): Zone = when {
        xFraction < 0.35f -> Zone.LEFT
        xFraction > 0.65f -> Zone.RIGHT
        else -> Zone.CENTER
    }

    fun onTap(nowMs: Long, xFraction: Float, seekable: Boolean): Result {
        val zone = zoneOf(xFraction)
        // Continuing a seek streak on the same side: every tap counts.
        if (seekable && streakZone == zone && nowMs - lastSeekAt <= streakWindowMs) {
            return seek(zone, nowMs, streakTotal + stepMs)
        }
        streakZone = null
        // Second tap of a double tap.
        if (lastZone == zone && nowMs - lastTapAt <= doubleTapWindowMs) {
            lastZone = null
            lastTapAt = NEVER
            return when {
                zone == Zone.CENTER -> Result(Action.TogglePlayPause, scheduleSingleTap = false)
                seekable -> seek(zone, nowMs, stepMs)
                else -> Result(null, scheduleSingleTap = false)
            }
        }
        lastZone = zone
        lastTapAt = nowMs
        return Result(null, scheduleSingleTap = true)
    }

    /** Whether the seek indicator should still show at [nowMs]. */
    fun streakActive(nowMs: Long): Boolean = streakZone != null && nowMs - lastSeekAt <= streakWindowMs

    private fun seek(zone: Zone, nowMs: Long, total: Long): Result {
        streakZone = zone
        streakTotal = total
        lastSeekAt = nowMs
        val delta = if (zone == Zone.LEFT) -stepMs else stepMs
        return Result(Action.Seek(zone, delta, total), scheduleSingleTap = false)
    }

    private companion object {
        const val NEVER = Long.MIN_VALUE / 2
    }
}
