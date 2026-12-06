package io.github.movieboxtui.player

import okhttp3.Interceptor
import okhttp3.Response

/**
 * Adds a stream's request headers with the same scoping as upstream's
 * `proxy::should_forward_header`: every header goes to [headerHost] (the stream's own
 * host); any other host — including redirect targets — only receives `User-Agent` and
 * `Referer`. Installed as a *network* interceptor so it also runs for redirects.
 *
 * Header values are never logged.
 */
class ScopedHeadersInterceptor(
    headers: List<Pair<String, String>>,
    private val headerHost: String?,
) : Interceptor {
    private val headers = headers.filter { (name, _) -> name.isNotBlank() }

    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        if (headers.isEmpty()) return chain.proceed(request)
        val url = request.url
        val authority = if (url.port == defaultPort(url.scheme)) url.host else "${url.host}:${url.port}"
        val sameHost = headerHost != null &&
            (authority.equals(headerHost, ignoreCase = true) || url.host.equals(headerHost, ignoreCase = true))
        val builder = request.newBuilder()
        for ((name, value) in headers) {
            if (sameHost || isAlwaysForwarded(name)) builder.header(name, value)
        }
        return chain.proceed(builder.build())
    }

    companion object {
        fun isAlwaysForwarded(name: String) =
            name.equals("User-Agent", ignoreCase = true) || name.equals("Referer", ignoreCase = true)

        private fun defaultPort(scheme: String) = if (scheme == "https") 443 else 80
    }
}
