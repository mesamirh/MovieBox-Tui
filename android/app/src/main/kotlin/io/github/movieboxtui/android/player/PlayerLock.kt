package io.github.movieboxtui.android.player

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.LockOpen
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

const val UNLOCK_BUTTON_VISIBLE_MS = 3_000L

/**
 * MX Player-style screen lock. While shown it swallows every touch on the video (no controls,
 * no seeking, no accidental taps) and the system Back gesture. Any tap reveals an Unlock button
 * for a few seconds; only that button ends the lock.
 */
@Composable
fun LockedOverlay(onUnlock: () -> Unit, modifier: Modifier = Modifier) {
    var showUnlock by remember { mutableStateOf(true) }
    var pokes by remember { mutableIntStateOf(0) }
    LaunchedEffect(pokes) {
        showUnlock = true
        delay(UNLOCK_BUTTON_VISIBLE_MS)
        showUnlock = false
    }
    BackHandler { pokes++ }
    Box(
        modifier
            .fillMaxSize()
            .testTag("player-lock")
            // Being on top is what blocks the video: Compose delivers a touch to the topmost
            // element that accepts it, never to siblings underneath. Events are only observed
            // here (not consumed) so the Unlock button's own click still works.
            .pointerInput(Unit) {
                awaitPointerEventScope {
                    while (true) {
                        if (awaitPointerEvent().type == PointerEventType.Release) pokes++
                    }
                }
            },
    ) {
        if (showUnlock) {
            FilledTonalButton(onClick = onUnlock, modifier = Modifier.align(Alignment.CenterStart).padding(24.dp).testTag("player-unlock")) {
                Icon(Icons.Filled.LockOpen, contentDescription = null, modifier = Modifier.size(20.dp))
                Spacer(Modifier.width(8.dp))
                Text("Unlock")
            }
        }
    }
}
