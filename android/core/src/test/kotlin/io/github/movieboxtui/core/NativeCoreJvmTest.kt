package io.github.movieboxtui.core

import io.github.movieboxtui.core.ffi.CoreException
import io.github.movieboxtui.core.ffi.MediaCard
import io.github.movieboxtui.core.ffi.MediaKind
import io.github.movieboxtui.core.ffi.MovieBoxCore
import io.github.movieboxtui.core.ffi.ProviderId
import io.github.movieboxtui.core.ffi.WatchTarget
import io.github.movieboxtui.core.ffi.coreVersionInfo
import io.github.movieboxtui.core.ffi.providerFromKey
import io.github.movieboxtui.core.ffi.providerKey
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Test
import java.io.File
import java.nio.file.Files

/**
 * Exercises the real Rust library through the generated UniFFI bindings on the host JVM
 * (JNA loads the host build of libmoviebox_android). Nothing here is mocked; tests that
 * need the network are skipped unless -Dmoviebox.liveTests=true.
 */
class NativeCoreJvmTest {
    companion object {
        private lateinit var core: MovieBoxCore
        private lateinit var root: File

        @JvmStatic
        @BeforeClass
        fun createCore() {
            root = Files.createTempDirectory("moviebox-core-test").toFile()
            core = MovieBoxCore(NativeCore.configFor(File(root, "files"), File(root, "cache"), fileLogging = false))
        }
    }

    @Test
    fun versionInfoIsEmbedded() {
        val info = coreVersionInfo()
        assertEquals("1.0.0", info.apiVersion)
        assertTrue(info.upstreamVersion.isNotBlank())
        assertTrue(info.adapterVersion.isNotBlank())
    }

    @Test
    fun providerKeysRoundTripAcrossFfi() {
        for (provider in ProviderId.entries) {
            assertEquals(provider, providerFromKey(providerKey(provider)))
        }
        assertNull(providerFromKey("not-a-provider"))
    }

    @Test
    fun providersReportCapabilities() {
        val providers = core.providers()
        assertEquals(ProviderId.entries.size, providers.size)
        val moviebox = providers.first { it.id == ProviderId.MOVIE_BOX }
        assertTrue(moviebox.supportsHome)
        assertTrue(moviebox.supportsSuggestions)
        assertTrue(providers.first { it.id == ProviderId.BDIX_CIRCLE_FTP }.requiresBdixNetwork)
    }

    @Test
    fun invalidInputMapsToTypedException() = runTest {
        try {
            core.search(ProviderId.MOVIE_BOX, "   ", 1u)
            fail("expected InvalidInput")
        } catch (e: CoreException.InvalidInput) {
            assertTrue(e.detail.isNotBlank())
        }
        try {
            core.openPlayback("unknown-handle")
            fail("expected NotFound")
        } catch (e: CoreException.NotFound) {
            assertTrue(e.detail.contains("expired"))
        }
    }

    @Test
    fun favoritesPersistThroughRustStore() {
        val card = MediaCard(
            provider = ProviderId.MOVIE_BOX, id = "jvm-test-1", title = "JVM Test Movie",
            kind = MediaKind.MOVIE, year = "2024", posterUrl = null, backdropUrl = null,
            seasonCount = null, genre = null, rating = null,
        )
        assertFalse(core.isFavorite(card))
        assertTrue(core.setFavorite(card, true))
        assertTrue(core.isFavorite(card))
        assertEquals("jvm-test-1", core.favorites().first().id)
        assertTrue(File(root, "files/moviebox/data/favorites.json").exists())
        assertFalse(core.setFavorite(card, false))
        assertFalse(core.isFavorite(card))
    }

    @Test
    fun playbackProgressFollowsUpstreamRules() {
        val target = WatchTarget(
            provider = ProviderId.MOVIE_BOX, id = "jvm-test-2", title = "Progress Show",
            kind = MediaKind.SERIES, year = "2020", posterUrl = null, season = 1u, episode = 2u,
            streamFilename = null,
        )
        core.recordPlaybackStart(target, 0uL)
        assertFalse(core.recordPlaybackProgress(target, 600uL, 3000uL, false))
        assertEquals(600uL, core.resumePosition(target))
        assertTrue(core.continueWatching(10u).any { it.id == "jvm-test-2" && it.inProgress })
        assertTrue(core.recordPlaybackProgress(target, 2800uL, 3000uL, false))
        assertNull(core.resumePosition(target))
        assertTrue(core.isWatched(ProviderId.MOVIE_BOX, "jvm-test-2", 1u, 2u))
        core.removeHistoryEntry("moviebox", "jvm-test-2", 1u, 2u)
        assertTrue(core.watchHistory().none { it.id == "jvm-test-2" })
    }

    @Test
    fun liveSearchReturnsResults() = runTest {
        assumeTrue("live provider tests need -Pmoviebox.liveTests=true", System.getProperty("moviebox.liveTests") == "true")
        val results = core.search(ProviderId.MOVIE_BOX, "Inception", 1u)
        assertNotNull(results.firstOrNull())
    }
}
