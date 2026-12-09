package io.github.movieboxtui.android.player

import android.app.Activity
import android.content.Intent
import android.app.PictureInPictureParams
import android.content.ActivityNotFoundException
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.util.Rational
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.ViewConfiguration
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.annotation.OptIn
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.OpenInNew
import androidx.compose.material.icons.automirrored.filled.VolumeUp
import androidx.compose.material.icons.filled.AspectRatio
import androidx.compose.material.icons.filled.BrightnessMedium
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.filled.ClosedCaption
import androidx.compose.material.icons.filled.FastForward
import androidx.compose.material.icons.filled.FastRewind
import androidx.compose.material.icons.filled.HighQuality
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.PictureInPictureAlt
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import io.github.movieboxtui.android.MovieBoxApplication
import io.github.movieboxtui.android.ui.theme.MovieBoxTheme
import io.github.movieboxtui.player.MediaItems
import io.github.movieboxtui.data.repo.userMessage
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import io.github.movieboxtui.data.settings.VideoFit
import kotlin.math.hypot
import kotlin.math.roundToInt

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
    /** What the UI and media session drive: the ExoPlayer wrapped for episode navigation. */
    private val playerState = mutableStateOf<Player?>(null)
    private val playbackError = mutableStateOf<String?>(null)
    private val screenOn by lazy { KeepScreenOn(window) }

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
                    onFit = vm::setVideoFit,
                    onStreamInfo = vm::streamInfo,
                )
            }
        }
    }

    private fun bind(spec: io.github.movieboxtui.player.PlaybackSpec, prefs: io.github.movieboxtui.player.PlayerPreferences) {
        playbackError.value = null
        val container = (application as MovieBoxApplication).container
        releasePlayer(saveProgress = false)
        val exo = container.playerFactory.create(spec, prefs)
        exo.addListener(screenOn)
        exo.addListener(object : Player.Listener {
            override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) {
                // Save right after a seek, so skipping ahead and leaving keeps the new position.
                if (reason == Player.DISCONTINUITY_REASON_SEEK) vm.onProgress(newPosition.positionMs, exo.duration)
            }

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
        val ui = vm.ui.value
        val controls = EpisodeAwarePlayer(
            exo,
            hasPrevious = ui.previousEpisode != null,
            hasNext = ui.nextEpisode != null,
            onPrevious = { ui.previousEpisode?.let { vm.playEpisode(it, exo.currentPosition, exo.duration) } },
            onNext = { ui.nextEpisode?.let { vm.playEpisode(it, exo.currentPosition, exo.duration) } },
        )
        player = exo
        playerState.value = controls
        session = MediaSession.Builder(this, controls).setId("moviebox-${System.nanoTime()}").build()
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
        screenOn.apply(false)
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
    player: Player?,
    inPip: Boolean,
    playbackError: String?,
    onBack: () -> Unit,
    onPip: () -> Unit,
    onExternal: () -> Unit,
    onQuality: (io.github.movieboxtui.core.ffi.StreamOption) -> Unit,
    onSubtitle: (io.github.movieboxtui.core.ffi.SubtitleTrack?) -> Unit,
    onRetry: () -> Unit,
    onConsumeMessage: () -> Unit,
    onFit: (VideoFit) -> Unit,
    onStreamInfo: suspend () -> Result<List<String>>,
) {
    var controlsVisible by remember { mutableStateOf(true) }
    val context = LocalContext.current
    val levels = remember(context) { (context as? Activity)?.let(::PlayerLevels) }
    DisposableEffect(levels) { onDispose { levels?.resetBrightness() } }
    var levelFeedback by remember { mutableStateOf<Pair<VideoGestures.Level, Float>?>(null) }
    var levelFeedbackKey by remember { mutableIntStateOf(0) }
    var fitLabel by remember { mutableStateOf<String?>(null) }
    var fitLabelKey by remember { mutableIntStateOf(0) }
    val currentFit by rememberUpdatedState(ui.videoFit)
    val changeFit: (VideoFit) -> Unit = { fit ->
        onFit(fit)
        fitLabel = VideoGestures.label(fit)
        fitLabelKey++
    }
    val currentChangeFit by rememberUpdatedState(changeFit)
    var locked by remember { mutableStateOf(false) }
    val gestures = remember { TapSeekGestures() }
    var seekFeedback by remember { mutableStateOf<TapSeekGestures.Action.Seek?>(null) }
    var seekFeedbackKey by remember { mutableIntStateOf(0) }
    val currentPlayer by rememberUpdatedState(player)
    val canSeek by rememberUpdatedState(ui.seekable)
    var qualityMenu by remember { mutableStateOf(false) }
    var streamInfo by remember { mutableStateOf<StreamInfoState?>(null) }
    val infoScope = rememberCoroutineScope()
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
                    setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { visibility -> controlsVisible = visibility == View.VISIBLE })
                    handleGestures(
                        gestures,
                        player = { currentPlayer },
                        seekable = { canSeek },
                        onSeek = { feedback -> seekFeedback = feedback; seekFeedbackKey++ },
                        levels = levels,
                        onLevel = { level, value -> levelFeedback = level to value; levelFeedbackKey++ },
                        fit = { currentFit },
                        onFit = { fit -> currentChangeFit(fit) },
                    )
                }
            },
            update = { view ->
                view.player = player
                view.resizeMode = when (ui.videoFit) {
                    VideoFit.FIT -> AspectRatioFrameLayout.RESIZE_MODE_FIT
                    VideoFit.STRETCH -> AspectRatioFrameLayout.RESIZE_MODE_FILL
                    VideoFit.CROP -> AspectRatioFrameLayout.RESIZE_MODE_ZOOM
                }
                if (locked) view.hideController()
                view.useController = !inPip && !locked
                view.setShowFastForwardButton(ui.seekable)
                view.setShowRewindButton(ui.seekable)
                // One subtitle button only: the top bar's menu when the provider offers
                // subtitles, otherwise the player's own button for subtitles inside the file.
                view.setShowSubtitleButton(ui.subtitles.isEmpty())
            },
            modifier = Modifier.fillMaxSize(),
        )
        seekFeedback?.takeIf { !inPip }?.let { feedback ->
            LaunchedEffect(seekFeedbackKey) {
                delay(gestures.streakWindowMs + 200)
                seekFeedback = null
            }
            SeekIndicator(feedback, Modifier.align(if (feedback.zone == TapSeekGestures.Zone.LEFT) Alignment.CenterStart else Alignment.CenterEnd))
        }
        levelFeedback?.takeIf { !inPip }?.let { (level, value) ->
            LaunchedEffect(levelFeedbackKey) {
                delay(800)
                levelFeedback = null
            }
            LevelIndicator(level, value, Modifier.align(Alignment.TopCenter).padding(top = 72.dp))
        }
        fitLabel?.takeIf { !inPip }?.let { label ->
            LaunchedEffect(fitLabelKey) {
                delay(1_200)
                fitLabel = null
            }
            Text(label, color = Color.White, style = MaterialTheme.typography.titleMedium, modifier = Modifier.align(Alignment.Center).background(Color.Black.copy(alpha = 0.6f), RoundedCornerShape(8.dp)).padding(horizontal = 16.dp, vertical = 8.dp))
        }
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
        if (locked && !inPip) {
            LockedOverlay(onUnlock = { locked = false })
        }
        if (controlsVisible && !inPip && !locked) {
            Row(
                Modifier.fillMaxWidth().background(Color.Black.copy(alpha = 0.45f)).padding(horizontal = 8.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back", tint = Color.White) }
                IconButton(onClick = { locked = true }) { Icon(Icons.Filled.Lock, "Lock screen", tint = Color.White) }
                Column(Modifier.weight(1f)) {
                    Text(ui.spec?.title ?: "", color = Color.White, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    ui.spec?.subtitle?.let { Text(it, color = Color.White.copy(alpha = 0.75f), style = MaterialTheme.typography.bodySmall, maxLines = 1) }
                }
                if (ui.subtitles.isNotEmpty()) {
                    Box {
                        IconButton(onClick = { subtitleMenu = true }) { Icon(Icons.Filled.ClosedCaption, "Subtitles", tint = Color.White) }
                        DropdownMenu(expanded = subtitleMenu, onDismissRequest = { subtitleMenu = false }) {
                            DropdownMenuItem(text = { Text("Off") }, onClick = { subtitleMenu = false; onSubtitle(null) })
                            val labels = PlayerViewModel.menuLabels(ui.subtitles.map { it.label })
                            ui.subtitles.forEachIndexed { index, track ->
                                DropdownMenuItem(
                                    text = { Text(labels[index] + if (track == ui.activeSubtitle) "  ✓" else "") },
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
                                    text = { Text(StreamChoice.menuLabel(option, ui.samples) + if (option.handle == ui.currentStream?.handle) "  ✓" else "") },
                                    onClick = { qualityMenu = false; onQuality(option) },
                                )
                            }
                        }
                    }
                }
                IconButton(onClick = {
                    streamInfo = StreamInfoState.Loading
                    infoScope.launch {
                        streamInfo = onStreamInfo().fold(
                            { StreamInfoState.Ready(it) },
                            { StreamInfoState.Failed(it.userMessage()) },
                        )
                    }
                }) { Icon(Icons.Outlined.Info, "Stream info", tint = Color.White) }
                IconButton(onClick = { changeFit(VideoGestures.nextFit(ui.videoFit)) }) {
                    Icon(Icons.Filled.AspectRatio, "Video size: ${VideoGestures.label(ui.videoFit)}", tint = Color.White)
                }
                IconButton(onClick = onExternal) { Icon(Icons.AutoMirrored.Filled.OpenInNew, "Open in external player", tint = Color.White) }
                IconButton(onClick = onPip) { Icon(Icons.Filled.PictureInPictureAlt, "Picture in picture", tint = Color.White) }
            }
        }
        streamInfo?.takeIf { !inPip }?.let { state -> StreamInfoDialog(state, onDismiss = { streamInfo = null }) }
        ui.message?.takeIf { !inPip }?.let {
            Text(it, color = Color.White, modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 96.dp).background(Color.Black.copy(alpha = 0.7f)).padding(10.dp))
        }
    }
}

/**
 * Touch handling for the video surface (taps on the controller's own buttons and seek bar never
 * reach it):
 *
 * * taps go through [TapSeekGestures] — double-tap a side to seek (each further tap adds 10 s),
 *   double-tap the middle to play/pause, single tap to show/hide the controls;
 * * vertical swipes change brightness (left half) or volume (right half), see [VideoGestures];
 * * pinching switches between Fit and Crop.
 *
 * Nothing reacts while the controller is disabled (screen lock, picture-in-picture).
 */
@OptIn(UnstableApi::class)
private fun PlayerView.handleGestures(
    gestures: TapSeekGestures,
    player: () -> Player?,
    seekable: () -> Boolean,
    onSeek: (TapSeekGestures.Action.Seek) -> Unit,
    levels: PlayerLevels?,
    onLevel: (VideoGestures.Level, Float) -> Unit,
    fit: () -> VideoFit,
    onFit: (VideoFit) -> Unit,
) {
    val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    val longPress = ViewConfiguration.getLongPressTimeout().toLong()
    val singleTap = Runnable { performClick() }
    var downX = 0f
    var downY = 0f
    var downAt = 0L
    var multiTouch = false
    var swipe: VideoGestures.Level? = null
    var swipeAnchorY = 0f
    var swipeStart = 0f
    var pinchScale = 1f
    val pinch = ScaleGestureDetector(
        context,
        object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
                pinchScale = 1f
                return useController
            }

            override fun onScale(detector: ScaleGestureDetector): Boolean {
                pinchScale *= detector.scaleFactor
                return true
            }

            override fun onScaleEnd(detector: ScaleGestureDetector) {
                val next = VideoGestures.fitAfterPinch(fit(), pinchScale)
                if (next != fit()) onFit(next)
            }
        },
    )
    setOnTouchListener { view, event ->
        pinch.onTouchEvent(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                downAt = event.eventTime
                multiTouch = false
                swipe = null
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                multiTouch = true
                swipe = null
                view.removeCallbacks(singleTap)
            }
            MotionEvent.ACTION_MOVE -> {
                if (!multiTouch && useController && levels != null && view.height > 0) {
                    val active = swipe
                    if (active == null) {
                        if (VideoGestures.isLevelSwipe(event.x - downX, event.y - downY, touchSlop, downY / view.height)) {
                            val level = VideoGestures.levelFor(downX / view.width.coerceAtLeast(1))
                            swipe = level
                            swipeAnchorY = event.y
                            swipeStart = levels.get(level)
                            view.removeCallbacks(singleTap)
                        }
                    } else {
                        val value = levels.set(active, VideoGestures.level(swipeStart, event.y - swipeAnchorY, view.height))
                        onLevel(active, value)
                    }
                }
            }
            MotionEvent.ACTION_UP -> {
                val wasGesture = multiTouch || swipe != null
                swipe = null
                val isTap = !wasGesture && event.eventTime - downAt < longPress && hypot(event.x - downX, event.y - downY) < touchSlop
                if (isTap && view.width > 0 && useController) {
                    view.removeCallbacks(singleTap)
                    val p = player()
                    val canSeek = seekable() && p != null &&
                        p.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM) && !p.isCurrentMediaItemLive
                    val result = gestures.onTap(event.eventTime, event.x / view.width, canSeek)
                    when (val action = result.action) {
                        is TapSeekGestures.Action.Seek -> {
                            p?.let {
                                val duration = it.duration.takeIf { d -> d != C.TIME_UNSET && d > 0 }
                                val target = (it.currentPosition + action.deltaMs).coerceAtLeast(0)
                                it.seekTo(if (duration != null) target.coerceAtMost(duration) else target)
                            }
                            onSeek(action)
                        }
                        TapSeekGestures.Action.TogglePlayPause -> p?.let { if (it.isPlaying) it.pause() else it.play() }
                        null -> Unit
                    }
                    if (result.scheduleSingleTap) view.postDelayed(singleTap, gestures.doubleTapWindowMs)
                }
            }
            MotionEvent.ACTION_CANCEL -> {
                swipe = null
                multiTouch = false
            }
        }
        true
    }
}

/** Brightness / volume level while swiping. */
@Composable
private fun LevelIndicator(level: VideoGestures.Level, value: Float, modifier: Modifier) {
    Row(
        modifier.background(Color.Black.copy(alpha = 0.6f), RoundedCornerShape(24.dp)).padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Icon(
            if (level == VideoGestures.Level.VOLUME) Icons.AutoMirrored.Filled.VolumeUp else Icons.Filled.BrightnessMedium,
            contentDescription = if (level == VideoGestures.Level.VOLUME) "Volume" else "Brightness",
            tint = Color.White,
        )
        LinearProgressIndicator(progress = { value }, modifier = Modifier.width(140.dp), color = Color.White, trackColor = Color.White.copy(alpha = 0.3f))
        Text("${(value * 100).roundToInt()}%", color = Color.White, style = MaterialTheme.typography.labelLarge)
    }
}

/** MX Player-style feedback on the side that was tapped: "10 seconds", "20 seconds", … */
@Composable
private fun SeekIndicator(feedback: TapSeekGestures.Action.Seek, modifier: Modifier) {
    val left = feedback.zone == TapSeekGestures.Zone.LEFT
    val shape = if (left) RoundedCornerShape(topEndPercent = 50, bottomEndPercent = 50) else RoundedCornerShape(topStartPercent = 50, bottomStartPercent = 50)
    Box(
        modifier.fillMaxHeight().fillMaxWidth(0.35f).background(Color.White.copy(alpha = 0.12f), shape),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Icon(if (left) Icons.Filled.FastRewind else Icons.Filled.FastForward, contentDescription = null, tint = Color.White, modifier = Modifier.size(40.dp))
            Text("${feedback.totalMs / 1000} seconds", color = Color.White, style = MaterialTheme.typography.titleMedium)
        }
    }
}

private sealed interface StreamInfoState {
    data object Loading : StreamInfoState
    data class Ready(val lines: List<String>) : StreamInfoState
    data class Failed(val message: String) : StreamInfoState
}

/** Stream info with a Share button, for diagnosing streams that look wrong (e.g. stop early). */
@Composable
private fun StreamInfoDialog(state: StreamInfoState, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val text = when (state) {
        StreamInfoState.Loading -> null
        is StreamInfoState.Ready -> state.lines.joinToString("\n")
        is StreamInfoState.Failed -> "Could not read the stream: ${state.message}"
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Stream info") },
        text = {
            if (text == null) {
                CircularProgressIndicator()
            } else {
                Text(text, style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace), modifier = Modifier.verticalScroll(rememberScrollState()))
            }
        },
        confirmButton = {
            if (text != null) {
                TextButton(onClick = {
                    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
                    context.startActivity(Intent.createChooser(send, "Share stream info"))
                }) { Text("Share") }
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Close") } },
    )
}
