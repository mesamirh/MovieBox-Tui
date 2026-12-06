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
 * pool) with per-session scoped headers, larger buffers for high-bitrate VOD, decoder
 * fallback for devices with partial HEVC support, and audio-focus handling.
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

        val loadControl = DefaultLoadControl.Builder()
            .setBufferDurationsMs(30_000, 120_000, 2_500, 5_000)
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
            .apply { setPlaybackSpeed(preferences.playbackSpeed) }
    }
}
