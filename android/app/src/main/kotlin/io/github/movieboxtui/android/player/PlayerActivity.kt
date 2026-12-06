package io.github.movieboxtui.android.player

import android.app.PictureInPictureParams
import android.content.ActivityNotFoundException
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.util.Rational
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.annotation.OptIn
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.OpenInNew
import androidx.compose.material.icons.filled.ClosedCaption
import androidx.compose.material.icons.filled.HighQuality
import androidx.compose.material.icons.filled.PictureInPictureAlt
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.ui.PlayerView
import io.github.movieboxtui.android.MovieBoxApplication
import io.github.movieboxtui.android.ui.theme.MovieBoxTheme
import io.github.movieboxtui.player.MediaItems
import kotlinx.coroutines.delay

/**
 * Full-screen Media3 player. Owns the ExoPlayer and MediaSession so they follow the
 * Activity lifecycle; [PlayerViewModel] decides what to play.
 */
@OptIn(UnstableApi::class)
class PlayerActivity : ComponentActivity() {
    private lateinit var vm: PlayerViewModel
    private var player: ExoPlayer? = null
    private var session: MediaSession? = null
    private var loadedVersion = -1
    private val inPip = mutableStateOf(false)
    private val playerState = mutableStateOf<ExoPlayer?>(null)
    private val playbackError = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val request = PlaybackRequest.from(intent) ?: run { finish(); return }
        val container = (application as MovieBoxApplication).container
        vm = ViewModelProvider(this, viewModelFactory { initializer { PlayerViewModel(container, request) } })[PlayerViewModel::class.java]
        hideSystemBars()
        setContent {
            MovieBoxTheme {
                val ui by vm.ui.collectAsState()
                LaunchedEffect(ui.version, ui.spec) {
                    val spec = ui.spec ?: return@LaunchedEffect
                    if (ui.version != loadedVersion) {
                        loadedVersion = ui.version
                        bind(spec, ui.preferences)
                    }
                }
                LaunchedEffect(Unit) {
                    while (true) {
                        delay(10_000)
                        player?.takeIf { it.isPlaying }?.let { vm.onProgress(it.currentPosition, it.duration) }
                    }
                }
                PlayerScreen(
                    ui = ui,
                    player = playerState.value,
                    inPip = inPip.value,
                    playbackError = playbackError.value,
                    onBack = { finish() },
                    onPip = ::enterPip,
                    onExternal = ::openExternal,
                    onQuality = { option -> vm.selectStream(option, player?.currentPosition ?: 0) },
                    onSubtitle = { track -> vm.selectSubtitle(track, player?.currentPosition ?: 0) },
                    onRetry = { playbackError.value = null; vm.load(vm.request) },
                    onConsumeMessage = vm::consumeMessage,
                )
            }
        }
    }

    private fun bind(spec: io.github.movieboxtui.player.PlaybackSpec, prefs: io.github.movieboxtui.player.PlayerPreferences) {
        playbackError.value = null
        val container = (application as MovieBoxApplication).container
        releasePlayer(saveProgress = false)
        val exo = container.playerFactory.create(spec, prefs)
        exo.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_ENDED) {
                    val handled = vm.onEnded(exo.duration)
                    if (!handled) finish()
                }
            }

            override fun onIsPlayingChanged(isPlaying: Boolean) {
                if (!isPlaying) vm.onProgress(exo.currentPosition, exo.duration)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    setPictureInPictureParams(pipParams(autoEnter = isPlaying))
                }
            }

            override fun onPlayerError(error: PlaybackException) {
                playbackError.value = when (error.errorCode) {
                    PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
                    PlaybackException.ERROR_CODE_DECODER_QUERY_FAILED,
                    PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
                    PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES,
                    PlaybackException.ERROR_CODE_AUDIO_TRACK_INIT_FAILED,
                    -> "This device can't decode this stream's video or audio format (for example DTS audio). Try another quality or open it in an external player."
                    PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> "The server refused the stream. It may have expired — retry to refresh it."
                    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
                    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT,
                    -> "The connection was lost. Check your network and retry."
                    else -> "Playback failed (${error.errorCodeName})."
                }
            }
        })
        exo.setMediaItem(MediaItems.build(spec), spec.startPositionMs)
        exo.prepare()
        exo.playWhenReady = true
        player = exo
        playerState.value = exo
        session = MediaSession.Builder(this, exo).setId("moviebox-${System.nanoTime()}").build()
    }

    private fun pipParams(autoEnter: Boolean): PictureInPictureParams {
        val builder = PictureInPictureParams.Builder().setAspectRatio(Rational(16, 9))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) builder.setAutoEnterEnabled(autoEnter).setSeamlessResizeEnabled(true)
        return builder.build()
    }

    private fun enterPip() {
        if (packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_PICTURE_IN_PICTURE)) {
            runCatching { enterPictureInPictureMode(pipParams(autoEnter = true)) }
        }
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S && player?.isPlaying == true) enterPip()
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        inPip.value = isInPictureInPictureMode
    }

    private fun openExternal() {
        val intent = vm.externalIntent() ?: return
        player?.pause()
        try {
            startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            playbackError.value = "No external video player is installed."
        }
    }

    private fun hideSystemBars() {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        WindowInsetsControllerCompat(window, window.decorView).apply {
            hide(WindowInsetsCompat.Type.systemBars())
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }
    }

    override fun onStop() {
        super.onStop()
        if (!isInPictureInPictureMode) {
            player?.let { vm.onProgress(it.currentPosition, it.duration); it.pause() }
        }
    }

    override fun onDestroy() {
        releasePlayer(saveProgress = true)
        super.onDestroy()
    }

    private fun releasePlayer(saveProgress: Boolean) {
        player?.let { if (saveProgress) vm.onProgress(it.currentPosition, it.duration) }
        session?.release()
        session = null
        player?.release()
        player = null
        playerState.value = null
    }
}

@OptIn(UnstableApi::class)
@Composable
private fun PlayerScreen(
    ui: PlayerUi,
    player: ExoPlayer?,
    inPip: Boolean,
    playbackError: String?,
    onBack: () -> Unit,
    onPip: () -> Unit,
    onExternal: () -> Unit,
    onQuality: (io.github.movieboxtui.core.ffi.StreamOption) -> Unit,
    onSubtitle: (io.github.movieboxtui.core.ffi.SubtitleTrack?) -> Unit,
    onRetry: () -> Unit,
    onConsumeMessage: () -> Unit,
) {
    var controlsVisible by remember { mutableStateOf(true) }
    var qualityMenu by remember { mutableStateOf(false) }
    var subtitleMenu by remember { mutableStateOf(false) }
    LaunchedEffect(ui.message) {
        if (ui.message != null) {
            delay(6_000)
            onConsumeMessage()
        }
    }
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        AndroidView(
            factory = { context ->
                PlayerView(context).apply {
                    keepScreenOn = true
                    setShowSubtitleButton(true)
                    setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { visibility -> controlsVisible = visibility == View.VISIBLE })
                }
            },
            update = { view ->
                view.player = player
                view.useController = !inPip
                view.setShowFastForwardButton(ui.seekable)
                view.setShowRewindButton(ui.seekable)
            },
            modifier = Modifier.fillMaxSize(),
        )
        if (ui.loading) CircularProgressIndicator(Modifier.align(Alignment.Center))
        val error = ui.error ?: playbackError
        if (error != null && !inPip) {
            Column(
                Modifier.align(Alignment.Center).padding(32.dp).background(Color.Black.copy(alpha = 0.8f)).padding(20.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(error, color = Color.White)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = onRetry) { Text("Retry") }
                    if (ui.spec != null) OutlinedButton(onClick = onExternal) { Text("External player") }
                    OutlinedButton(onClick = onBack) { Text("Close") }
                }
            }
        }
        if (controlsVisible && !inPip) {
            Row(
                Modifier.fillMaxWidth().background(Color.Black.copy(alpha = 0.45f)).padding(horizontal = 8.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back", tint = Color.White) }
                Column(Modifier.weight(1f)) {
                    Text(ui.spec?.title ?: "", color = Color.White, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    ui.spec?.subtitle?.let { Text(it, color = Color.White.copy(alpha = 0.75f), style = MaterialTheme.typography.bodySmall, maxLines = 1) }
                }
                if (ui.subtitles.isNotEmpty()) {
                    Box {
                        IconButton(onClick = { subtitleMenu = true }) { Icon(Icons.Filled.ClosedCaption, "Subtitles", tint = Color.White) }
                        DropdownMenu(expanded = subtitleMenu, onDismissRequest = { subtitleMenu = false }) {
                            DropdownMenuItem(text = { Text("Off") }, onClick = { subtitleMenu = false; onSubtitle(null) })
                            ui.subtitles.forEach { track ->
                                DropdownMenuItem(
                                    text = { Text(track.label + if (track == ui.activeSubtitle) "  ✓" else "") },
                                    onClick = { subtitleMenu = false; onSubtitle(track) },
                                )
                            }
                        }
                    }
                }
                if (ui.streams.size > 1) {
                    Box {
                        IconButton(onClick = { qualityMenu = true }) { Icon(Icons.Filled.HighQuality, "Quality", tint = Color.White) }
                        DropdownMenu(expanded = qualityMenu, onDismissRequest = { qualityMenu = false }) {
                            ui.streams.forEach { option ->
                                DropdownMenuItem(
                                    text = { Text(option.label + if (option.handle == ui.currentStream?.handle) "  ✓" else "") },
                                    onClick = { qualityMenu = false; onQuality(option) },
                                )
                            }
                        }
                    }
                }
                IconButton(onClick = onExternal) { Icon(Icons.AutoMirrored.Filled.OpenInNew, "Open in external player", tint = Color.White) }
                IconButton(onClick = onPip) { Icon(Icons.Filled.PictureInPictureAlt, "Picture in picture", tint = Color.White) }
            }
        }
        ui.message?.takeIf { !inPip }?.let {
            Text(it, color = Color.White, modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 96.dp).background(Color.Black.copy(alpha = 0.7f)).padding(10.dp))
        }
    }
}
