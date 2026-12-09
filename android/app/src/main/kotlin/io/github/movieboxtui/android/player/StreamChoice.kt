package io.github.movieboxtui.android.player

import io.github.movieboxtui.core.ffi.StreamFormat
import io.github.movieboxtui.core.ffi.StreamOption
import io.github.movieboxtui.data.repo.CatalogRepository

/**
 * Choosing a full-length stream. For some titles MovieBox serves the HD (DASH) qualities as
 * 15-minute samples while the lower qualities (plain files) are complete; the native core
 * recognises those samples (`findSamples`), this decides what to play and what to say.
 */
object StreamChoice {
    /**
     * The DASH options that still need checking before [order]'s first plain file: a plain file
     * is taken as full length, so nothing after it matters.
     */
    fun toCheck(order: List<StreamOption>, checked: Set<String>): List<StreamOption> =
        order.takeWhile { it.format == StreamFormat.DASH }.filter { it.handle !in checked }

    /** The first full-length option in [order]; the first option when every one is a sample. */
    fun pick(order: List<StreamOption>, samples: Set<String>): StreamOption? =
        order.firstOrNull { it.handle !in samples } ?: order.firstOrNull()

    /** What to tell the viewer when [chosen] is not the [wanted] stream, or is itself a sample. */
    fun notice(wanted: StreamOption, chosen: StreamOption, samples: Set<String>): String? = when {
        chosen.handle in samples -> ONLY_SAMPLES
        wanted.handle in samples ->
            "${quality(wanted)} is only a 15-minute sample from MovieBox for this title. Playing ${quality(chosen)}, the full length."
        else -> null
    }

    /** The message when the viewer picks a sample themselves; [next] continues it at 15:00. */
    fun pickedSample(option: StreamOption, next: StreamOption?): String =
        "${quality(option)} is only a 15-minute sample from MovieBox for this title." +
            (next?.let { " At the end the player continues in ${quality(it)}." } ?: "")

    fun continued(sample: StreamOption, next: StreamOption): String =
        "The ${quality(sample)} sample ended. Continuing in ${quality(next)}, the full length."

    /** Options to continue with once [current], a sample, ends: nearest quality first. */
    fun continuations(streams: List<StreamOption>, current: StreamOption, samples: Set<String>): List<StreamOption> =
        CatalogRepository.preferenceOrder(streams, current.height?.toInt(), first = current)
            .filter { it.handle != current.handle && it.handle !in samples }

    fun menuLabel(option: StreamOption, samples: Set<String>): String =
        if (option.handle in samples) "${option.label} · 15-min sample" else option.label

    fun quality(option: StreamOption): String = option.quality ?: option.height?.let { "${it}p" } ?: option.label

    const val ONLY_SAMPLES = "MovieBox only sends a 15-minute sample of this title to this app."
}
