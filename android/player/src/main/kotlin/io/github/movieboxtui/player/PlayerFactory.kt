package io.github.movieboxtui.player

import android.content.Context
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.SeekParameters
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector
import okhttp3.OkHttpClient

/** Player preferences applied when the player is created. */
data class PlayerPreferences(
    val preferredSubtitleLanguage: String?,
    val maxVideoHeight: Int?,
    val playbackSpeed: Float = 1f,
)

/**
 * Builds ExoPlayer instances for one playback session: OkHttp networking (shared connection
 * pool) with per-session scoped headers, a quick-start buffer sized for phones, keyframe
 * seeking, decoder fallback for devices with partial HEVC support, and audio-focus handling.
 */
@OptIn(UnstableApi::class)
class PlayerFactory(
    private val context: Context,
    private val baseClient: OkHttpClient,
) {
    fun create(spec: PlaybackSpec, preferences: PlayerPreferences): ExoPlayer {
        val client = baseClient.newBuilder()
            .addNetworkInterceptor(ScopedHeadersInterceptor(spec.headers, spec.headerHost))
            .build()
        val httpFactory = OkHttpDataSource.Factory(client)
        val dataSourceFactory = DefaultDataSource.Factory(context, httpFactory)

        val trackSelector = DefaultTrackSelector(context).apply {
            setParameters(
                buildUponParameters()
                    .apply {
                        preferences.preferredSubtitleLanguage?.let { setPreferredTextLanguage(it) }
                        preferences.maxVideoHeight?.let { setMaxVideoSize(Int.MAX_VALUE, it) }
                    }
                    .setPreferredAudioLanguage(null),
            )
        }

        // Start after 1.5 s of media (3 s after a stall) and keep 20–60 s ahead: quicker starts
        // and seeks, and far less memory than a two-minute buffer of a 4K stream.
        val loadControl = DefaultLoadControl.Builder()
            .setBufferDurationsMs(MIN_BUFFER_MS, MAX_BUFFER_MS, START_BUFFER_MS, REBUFFER_MS)
            .setPrioritizeTimeOverSizeThresholds(true)
            .build()

        val renderers = DefaultRenderersFactory(context)
            .setEnableDecoderFallback(true)
            .setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON)

        return ExoPlayer.Builder(context, renderers)
            .setMediaSourceFactory(DefaultMediaSourceFactory(dataSourceFactory))
            .setTrackSelector(trackSelector)
            .setLoadControl(loadControl)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(C.USAGE_MEDIA)
                    .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
                    .build(),
                true,
            )
            .setHandleAudioBecomingNoisy(true)
            .setSeekBackIncrementMs(10_000)
            .setSeekForwardIncrementMs(10_000)
            .build()
            .apply {
                setPlaybackSpeed(preferences.playbackSpeed)
                // Seek to the nearest keyframe: much faster than decoding up to the exact frame,
                // especially for HEVC with long keyframe intervals.
                setSeekParameters(SeekParameters.CLOSEST_SYNC)
            }
    }

    companion object {
        const val MIN_BUFFER_MS = 20_000
        const val MAX_BUFFER_MS = 60_000
        const val START_BUFFER_MS = 1_500
        const val REBUFFER_MS = 3_000
    }
}
