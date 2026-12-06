package io.github.movieboxtui.player

import androidx.media3.common.C
import androidx.media3.common.MimeTypes
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class MediaItemsTest {
    @Test
    fun subtitleMimeTypesFollowExtensions() {
        assertEquals(MimeTypes.APPLICATION_SUBRIP, MediaItems.subtitleMimeType("/x/a.srt"))
        assertEquals(MimeTypes.TEXT_VTT, MediaItems.subtitleMimeType("/x/a.VTT"))
        assertEquals(MimeTypes.TEXT_SSA, MediaItems.subtitleMimeType("/x/a.ass"))
        assertEquals(MimeTypes.APPLICATION_SUBRIP, MediaItems.subtitleMimeType("/x/unknown"))
    }

    @Test
    fun buildsItemWithSideLoadedSubtitles() {
        val item = MediaItems.build(
            PlaybackSpec(
                url = "http://127.0.0.1:1234/https/cdn.example/index.mpd",
                mimeType = MimeTypes.APPLICATION_MPD,
                headers = emptyList(),
                headerHost = null,
                title = "Title",
                subtitle = "S01E02",
                subtitles = listOf(
                    LocalSubtitle("/data/subs/en.srt", "English", "en", isDefault = true),
                    LocalSubtitle("/data/subs/fr.vtt", "French", "fr", isDefault = false),
                ),
            ),
        )
        val configs = item.localConfiguration!!.subtitleConfigurations
        assertEquals(2, configs.size)
        assertEquals(C.SELECTION_FLAG_DEFAULT, configs[0].selectionFlags)
        assertEquals("fr", configs[1].language)
        assertEquals(MimeTypes.APPLICATION_MPD, item.localConfiguration!!.mimeType)
        assertEquals("Title", item.mediaMetadata.title.toString())
    }
}
