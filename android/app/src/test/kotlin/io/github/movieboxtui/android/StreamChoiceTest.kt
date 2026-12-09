package io.github.movieboxtui.android

import io.github.movieboxtui.android.player.PlaybackRequest
import io.github.movieboxtui.android.player.PlayerViewModel
import io.github.movieboxtui.android.player.StreamChoice
import io.github.movieboxtui.core.ffi.ProviderId
import io.github.movieboxtui.core.ffi.StreamFormat
import io.github.movieboxtui.core.ffi.StreamOption
import io.github.movieboxtui.data.repo.CatalogRepository
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Falling back from MovieBox's 15-minute HD samples to a full-length quality. */
class StreamChoiceTest {
    private fun option(handle: String, height: Int?, format: StreamFormat) = StreamOption(
        handle = handle,
        provider = ProviderId.MOVIE_BOX,
        label = height?.let { "${it}p" } ?: "Auto",
        quality = height?.let { "${it}p" },
        height = height?.toUInt(),
        codec = null,
        language = null,
        sizeBytes = null,
        filename = "$handle.mp4",
        sourceLabel = "MovieBox",
        format = format,
        season = 0u,
        episode = 0u,
        hasExternalSubtitles = false,
    )

    // As MovieBox lists a title whose HD is a sample: DASH 1080/720, plain 480/360.
    private val dash1080 = option("d1080", 1080, StreamFormat.DASH)
    private val dash720 = option("d720", 720, StreamFormat.DASH)
    private val plain480 = option("p480", 480, StreamFormat.PROGRESSIVE)
    private val plain360 = option("p360", 360, StreamFormat.PROGRESSIVE)
    private val streams = listOf(plain360, dash720, plain480, dash1080)

    private fun handles(list: List<StreamOption>) = list.map { it.handle }

    @Test
    fun preferenceOrderStartsWithThePickThenGoesDown() {
        assertEquals(listOf("d1080", "d720", "p480", "p360"), handles(CatalogRepository.preferenceOrder(streams, 1080)))
        assertEquals(listOf("d720", "p480", "p360", "d1080"), handles(CatalogRepository.preferenceOrder(streams, 720)))
        assertEquals(listOf("p480", "p360", "d720", "d1080"), handles(CatalogRepository.preferenceOrder(streams, 480)))
        assertEquals(listOf("p360", "p480", "d720", "d1080"), handles(CatalogRepository.preferenceOrder(streams, 1080, first = plain360)))
        assertEquals(emptyList<String>(), handles(CatalogRepository.preferenceOrder(emptyList(), 1080)))
    }

    @Test
    fun onlyDashOptionsBeforeThePlainFileAreChecked() {
        val order = CatalogRepository.preferenceOrder(streams, 1080)
        assertEquals(listOf("d1080", "d720"), handles(StreamChoice.toCheck(order, emptySet())))
        assertEquals(listOf("d720"), handles(StreamChoice.toCheck(order, setOf("d1080"))))
        assertEquals(emptyList<String>(), handles(StreamChoice.toCheck(CatalogRepository.preferenceOrder(streams, 480), emptySet())))
    }

    @Test
    fun samplesFallBackToTheNearestFullLengthQuality() {
        val order = CatalogRepository.preferenceOrder(streams, 1080)
        val samples = setOf("d1080", "d720")
        val chosen = StreamChoice.pick(order, samples)!!
        assertEquals("p480", chosen.handle)
        assertEquals(
            "1080p is only a 15-minute sample from MovieBox for this title. Playing 480p, the full length.",
            StreamChoice.notice(order.first(), chosen, samples),
        )
        // Full-length HD stays the choice, silently.
        assertEquals("d1080", StreamChoice.pick(order, emptySet())!!.handle)
        assertNull(StreamChoice.notice(dash1080, dash1080, emptySet()))
    }

    @Test
    fun whenEverythingIsASampleThePreferredOnePlaysWithANotice() {
        val onlyDash = listOf(dash1080, dash720)
        val order = CatalogRepository.preferenceOrder(onlyDash, 1080)
        val samples = setOf("d1080", "d720")
        val chosen = StreamChoice.pick(order, samples)!!
        assertEquals("d1080", chosen.handle)
        assertEquals(StreamChoice.ONLY_SAMPLES, StreamChoice.notice(order.first(), chosen, samples))
        assertEquals(emptyList<String>(), handles(StreamChoice.continuations(onlyDash, dash1080, samples)))
    }

    @Test
    fun aSampleContinuesInTheNearestFullLengthQuality() {
        val samples = setOf("d1080", "d720")
        assertEquals(listOf("p480", "p360"), handles(StreamChoice.continuations(streams, dash720, samples)))
        assertEquals(
            "720p is only a 15-minute sample from MovieBox for this title. At the end the player continues in 480p.",
            StreamChoice.pickedSample(dash720, plain480),
        )
        assertEquals("The 720p sample ended. Continuing in 480p, the full length.", StreamChoice.continued(dash720, plain480))
    }

    @Test
    fun theTopBarShowsTheQualityBeingPlayed() {
        val movie = PlaybackRequest(kind = PlaybackRequest.Kind.TITLE, title = "Maatrubhumi", provider = "moviebox", id = "1")
        assertEquals("720p", PlayerViewModel.subtitleLine(movie, dash720))
        // After switching quality the line follows the new stream, not the previous one.
        assertEquals("480p", PlayerViewModel.subtitleLine(movie, plain480))
        assertNull(PlayerViewModel.subtitleLine(movie, null))
        val episode = movie.copy(series = true, season = 1, episode = 2)
        assertEquals(PlaybackRequest.episodeLabel(1, 2, null), PlayerViewModel.subtitleLine(episode, plain480))
    }

    @Test
    fun theQualityMenuMarksSamples() {
        assertEquals("720p · 15-min sample", StreamChoice.menuLabel(dash720, setOf("d720")))
        assertEquals("480p", StreamChoice.menuLabel(plain480, setOf("d720")))
    }
}
