package io.github.movieboxtui.data.repo

import io.github.movieboxtui.core.ffi.CoreException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Runs a synchronous native call off the main thread. */
suspend fun <T> io(block: () -> T): T = withContext(Dispatchers.IO) { block() }

/**
 * Like `runCatching`, but never swallows coroutine cancellation (a cancelled screen must not
 * show "error" states).
 */
suspend inline fun <T> attempt(block: suspend () -> T): Result<T> =
    try {
        Result.success(block())
    } catch (e: CancellationException) {
        throw e
    } catch (e: Throwable) {
        Result.failure(e)
    }

/** A short message suitable for the UI. Native errors already carry user-facing text. */
fun Throwable.userMessage(): String = when (this) {
    is CoreException.Network -> detail
    is CoreException.RateLimited -> detail
    is CoreException.NotFound -> detail
    is CoreException.Parsing -> detail
    is CoreException.Unavailable -> detail
    is CoreException.InvalidInput -> detail
    is CoreException.Storage -> detail
    is CoreException.Cancelled -> detail
    is CoreException.Internal -> detail
    is CoreException.AuthenticationFailed -> detail
    is CoreException.UntrustedCertificate -> detail
    is java.net.UnknownHostException, is java.net.ConnectException -> "You appear to be offline."
    else -> message?.takeIf { it.isNotBlank() } ?: "Something went wrong."
}

/** Whether retrying later could help (network-type failures). */
fun Throwable.isTransient(): Boolean = this is CoreException.Network || this is CoreException.RateLimited ||
    this is CoreException.Unavailable || this is java.io.IOException
