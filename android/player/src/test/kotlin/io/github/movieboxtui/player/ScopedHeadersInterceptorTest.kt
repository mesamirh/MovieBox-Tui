package io.github.movieboxtui.player

import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test

class ScopedHeadersInterceptorTest {
    private val streamHost = MockWebServer()
    private val otherHost = MockWebServer()

    @Before fun start() {
        streamHost.start()
        otherHost.start()
    }

    @After fun stop() {
        streamHost.close()
        otherHost.close()
    }

    private val headers = listOf(
        "Cookie" to "CloudFront-Policy=secret",
        "User-Agent" to "MovieBoxTest/1.0",
        "Referer" to "https://referer.example/",
    )

    private fun client(host: String) = OkHttpClient.Builder()
        .addNetworkInterceptor(ScopedHeadersInterceptor(headers, host))
        .build()

    @Test
    fun allHeadersReachTheStreamHost() {
        streamHost.enqueue(MockResponse.Builder().body("ok").build())
        val host = "${streamHost.hostName}:${streamHost.port}"
        client(host).newCall(Request.Builder().url(streamHost.url("/movie.mp4")).build()).execute().close()

        val recorded = streamHost.takeRequest()
        assertEquals("CloudFront-Policy=secret", recorded.headers["Cookie"])
        assertEquals("MovieBoxTest/1.0", recorded.headers["User-Agent"])
        assertEquals("https://referer.example/", recorded.headers["Referer"])
    }

    @Test
    fun redirectsToOtherHostsOnlyGetUserAgentAndReferer() {
        otherHost.enqueue(MockResponse.Builder().body("ok").build())
        streamHost.enqueue(
            MockResponse.Builder().code(302).addHeader("Location", otherHost.url("/elsewhere.mp4").toString()).build(),
        )
        val host = "${streamHost.hostName}:${streamHost.port}"
        client(host).newCall(Request.Builder().url(streamHost.url("/movie.mp4")).build()).execute().close()

        assertEquals("CloudFront-Policy=secret", streamHost.takeRequest().headers["Cookie"])
        val redirected = otherHost.takeRequest()
        assertNull("cookies must not follow a cross-host redirect", redirected.headers["Cookie"])
        assertEquals("MovieBoxTest/1.0", redirected.headers["User-Agent"])
        assertEquals("https://referer.example/", redirected.headers["Referer"])
    }
}
