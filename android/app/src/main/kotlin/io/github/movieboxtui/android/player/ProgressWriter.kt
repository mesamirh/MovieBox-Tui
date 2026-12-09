package io.github.movieboxtui.android.player

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch

/**
 * Writes watch progress one save at a time, in the order requested, on an application-wide
 * scope.
 *
 * The player screen saves the position when it is paused, stopped and closed — exactly when
 * its ViewModel is being cleared. Saves launched in the ViewModel's scope could be cancelled
 * before they ran, so "continue watching" resumed from an older position. Here they always run,
 * and a slow earlier save can never land after a newer one.
 */
class ProgressWriter(scope: CoroutineScope) {
    private val queue = Channel<suspend () -> Unit>(Channel.UNLIMITED)

    init {
        scope.launch {
            for (write in queue) {
                try {
                    write()
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    // A failed save must not stop later ones.
                }
            }
        }
    }

    /** Queues [write]; returns immediately. */
    fun enqueue(write: suspend () -> Unit) {
        queue.trySend(write)
    }

    /** Waits until every write queued so far has finished (call before reading progress back). */
    suspend fun flush() {
        val done = CompletableDeferred<Unit>()
        queue.send { done.complete(Unit) }
        done.await()
    }
}
