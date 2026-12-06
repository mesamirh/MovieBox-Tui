package io.github.movieboxtui.android

import io.github.movieboxtui.android.ui.search.SearchViewModel
import io.github.movieboxtui.android.ui.search.SourceResult
import io.github.movieboxtui.android.ui.search.TypeFilter
import io.github.movieboxtui.core.ffi.MediaCard
import io.github.movieboxtui.core.ffi.MediaKind
import io.github.movieboxtui.core.ffi.ProviderId
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.atomic.AtomicInteger

/** Unified search across catalog providers and FTP servers (pure logic, virtual time). */
class SearchFanOutTest {
    @Test
    fun neverRunsMoreThanTheLimitAndReportsEverySource() = runTest {
        val inFlight = AtomicInteger()
        var peak = 0
        val results = mutableMapOf<Int, SourceResult>()
        SearchViewModel.searchAll(
            sources = (1..10).toList(),
            concurrency = 3,
            skip = { null },
            search = { n ->
                peak = maxOf(peak, inFlight.incrementAndGet())
                delay(100L * n)
                inFlight.decrementAndGet()
                SourceResult.Titles(emptyList())
            },
            onResult = { n, r -> results[n] = r },
        )
        assertEquals(3, peak)
        assertEquals((1..10).toSet(), results.keys)
        // Ten 100–1000 ms searches, three at a time: well under the 5.5 s a serial run takes.
        assertTrue("took ${currentTime} ms", currentTime < 2_500)
    }

    @Test
    fun aFailingSourceDoesNotCancelTheOthers() = runTest {
        val results = mutableMapOf<String, SourceResult>()
        SearchViewModel.searchAll(
            sources = listOf("ok-1", "boom", "ok-2"),
            concurrency = 3,
            skip = { null },
            search = { name ->
                delay(10)
                if (name == "boom") throw IllegalStateException("server closed the connection")
                SourceResult.Titles(emptyList())
            },
            onResult = { name, r -> results[name] = r },
        )
        assertEquals(SourceResult.Failed("server closed the connection"), results["boom"])
        assertTrue(results["ok-1"] is SourceResult.Titles)
        assertTrue(results["ok-2"] is SourceResult.Titles)
    }

    @Test
    fun skippedSourcesReportAReasonAndTakeNoSlot() = runTest {
        val searched = mutableListOf<String>()
        val results = mutableMapOf<String, SourceResult>()
        SearchViewModel.searchAll(
            sources = listOf("circleftp", "moviebox"),
            concurrency = 1,
            skip = { if (it == "circleftp") "Not reachable on this network (BDIX)." else null },
            search = { searched += it; SourceResult.Titles(emptyList()) },
            onResult = { name, r -> results[name] = r },
        )
        assertEquals(listOf("moviebox"), searched)
        assertEquals(SourceResult.Skipped("Not reachable on this network (BDIX)."), results["circleftp"])
    }

    @Test
    fun cancellingTheSearchStopsPendingSources() = runTest {
        val started = mutableListOf<Int>()
        val reported = mutableListOf<Int>()
        val job = launch {
            SearchViewModel.searchAll(
                sources = (1..6).toList(),
                concurrency = 2,
                skip = { null },
                search = { n -> started += n; delay(1_000); SourceResult.Titles(emptyList()) },
                onResult = { n, _ -> reported += n },
            )
        }
        delay(500)
        job.cancel()
        advanceUntilIdle()
        assertEquals(listOf(1, 2), started)
        assertTrue("a cancelled search must not report results: $reported", reported.isEmpty())
    }

    @Test
    fun titleKeyMatchesTheSameTitleAcrossProviders() {
        val a = card("Dune: Part Two", "2024")
        val b = card("dune part two (2024) [4K]", "2024")
        assertEquals(SearchViewModel.titleKey(a), SearchViewModel.titleKey(b))
        assertEquals(SearchViewModel.titleKey(card("Amélie", "2001")), SearchViewModel.titleKey(card("Amelie", "2001")))
        assertNotEquals(SearchViewModel.titleKey(a), SearchViewModel.titleKey(card("Dune: Part Two", "2021")))
        assertNotEquals(SearchViewModel.titleKey(a), SearchViewModel.titleKey(a.copy(kind = MediaKind.SERIES)))
    }

    @Test
    fun typeFilterAndDedupe() {
        val movie = card("A", "2020")
        val show = card("B", "2021").copy(id = "b", kind = MediaKind.SERIES)
        val items = listOf(movie, show, movie.copy(title = "A (Season listing)"))
        assertEquals(listOf(movie, show), SearchViewModel.dedupe(items))
        assertEquals(listOf(show), SearchViewModel.filterByType(items, TypeFilter.SERIES))
        assertEquals(2, SearchViewModel.filterByType(items, TypeFilter.MOVIES).size)
        assertEquals(items, SearchViewModel.filterByType(items, TypeFilter.ALL))
    }

    private fun card(title: String, year: String?) = MediaCard(
        provider = ProviderId.MOVIE_BOX,
        id = "a",
        title = title,
        kind = MediaKind.MOVIE,
        year = year,
        posterUrl = null,
        backdropUrl = null,
        seasonCount = null,
        genre = null,
        rating = null,
    )
}
