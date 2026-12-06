package io.github.movieboxtui.android.player

import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi

/**
 * The player holds one episode at a time, so on its own Media3 disables "next" and turns
 * "previous" into "restart". This wrapper makes the controller's previous/next buttons (and
 * media-session / headset commands) move between episodes of the series instead:
 *
 * * next is enabled whenever a following episode exists (crossing seasons);
 * * previous opens the previous episode; on the first episode it keeps Media3's restart.
 */
@UnstableApi
class EpisodeAwarePlayer(
    player: Player,
    private val hasPrevious: Boolean,
    private val hasNext: Boolean,
    private val onPrevious: () -> Unit,
    private val onNext: () -> Unit,
) : ForwardingPlayer(player) {
    override fun getAvailableCommands(): Player.Commands =
        super.getAvailableCommands().buildUpon()
            .addIf(Player.COMMAND_SEEK_TO_NEXT, hasNext)
            .addIf(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM, hasNext)
            .addIf(Player.COMMAND_SEEK_TO_PREVIOUS, hasPrevious)
            .addIf(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM, hasPrevious)
            .build()

    override fun isCommandAvailable(command: Int): Boolean = availableCommands.contains(command)

    override fun hasNextMediaItem(): Boolean = hasNext || super.hasNextMediaItem()

    override fun hasPreviousMediaItem(): Boolean = hasPrevious || super.hasPreviousMediaItem()

    override fun seekToNext() = if (hasNext) onNext() else super.seekToNext()

    override fun seekToNextMediaItem() = if (hasNext) onNext() else super.seekToNextMediaItem()

    override fun seekToPrevious() = if (hasPrevious) onPrevious() else super.seekToPrevious()

    override fun seekToPreviousMediaItem() = if (hasPrevious) onPrevious() else super.seekToPreviousMediaItem()
}
