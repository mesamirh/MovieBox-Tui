package io.github.movieboxtui.downloads

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Process-wide limit on simultaneous transfers (Settings → Downloads → Parallel downloads).
 * Workers wait here in the QUEUED state; the limit can change at runtime.
 */
object DownloadSlots {
    private val lock = Mutex()
    private var running = 0
    @Volatile var limit: Int = 2

    suspend fun tryAcquire(): Boolean = lock.withLock {
        if (running < limit.coerceIn(1, 3)) {
            running++
            true
        } else {
            false
        }
    }

    suspend fun release() = lock.withLock { running = (running - 1).coerceAtLeast(0) }

    internal suspend fun reset() = lock.withLock { running = 0 }
}
