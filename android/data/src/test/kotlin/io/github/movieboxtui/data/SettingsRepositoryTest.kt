package io.github.movieboxtui.data

import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.movieboxtui.data.settings.AppSettings
import io.github.movieboxtui.data.settings.DownloadLocation
import io.github.movieboxtui.data.settings.QualityPreference
import io.github.movieboxtui.data.settings.SettingsRepository
import io.github.movieboxtui.data.settings.VideoFit
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import java.io.File

@RunWith(AndroidJUnit4::class)
class SettingsRepositoryTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test
    fun defaultsThenPersistsUpdates() = runTest(UnconfinedTestDispatcher()) {
        val file = File(tmp.root, "settings.preferences_pb")
        val repo = SettingsRepository(PreferenceDataStoreFactory.create(scope = TestScope(testScheduler).backgroundScope) { file })
        assertEquals(AppSettings(), repo.current())

        repo.update { it.copy(defaultQuality = QualityPreference.P720, downloadConcurrency = 9, downloadLocation = DownloadLocation.CUSTOM_FOLDER, customDownloadTreeUri = "content://tree/x") }
        val updated = repo.current()
        assertEquals(QualityPreference.P720, updated.defaultQuality)
        assertEquals(3, updated.downloadConcurrency)
        assertEquals("content://tree/x", updated.customDownloadTreeUri)

        repo.update { it.copy(customDownloadTreeUri = null) }
        assertEquals(null, repo.current().customDownloadTreeUri)

        // The player's video size choice is remembered (Fit by default).
        assertEquals(VideoFit.FIT, repo.current().videoFit)
        repo.update { it.copy(videoFit = VideoFit.CROP) }
        assertEquals(VideoFit.CROP, repo.current().videoFit)
    }
}
