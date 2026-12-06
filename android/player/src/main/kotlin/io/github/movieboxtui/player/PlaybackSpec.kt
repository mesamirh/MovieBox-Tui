package io.github.movieboxtui.player

import android.net.Uri
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import java.io.File

/** A subtitle file already downloaded to local storage. */
data class LocalSubtitle(
    val path: String,
    val label: String,
    val languageCode: String?,
    val isDefault: Boolean,
)

/** Everything needed to build a Media3 item for one stream. */
data class PlaybackSpec(
    val url: String,
    val mimeType: String?,
    val headers: List<Pair<String, String>>,
    val headerHost: String?,
    val title: String,
    val subtitle: String?,
    val subtitles: List<LocalSubtitle> = emptyList(),
    val startPositionMs: Long = 0,
)

object MediaItems {
    fun build(spec: PlaybackSpec): MediaItem =
        MediaItem.Builder()
            .setUri(spec.url)
            .apply { spec.mimeType?.let(::setMimeType) }
            .setMediaMetadata(
                MediaMetadata.Builder()
                    .setTitle(spec.title)
                    .setSubtitle(spec.subtitle)
                    .build(),
            )
            .setSubtitleConfigurations(spec.subtitles.map(::subtitleConfiguration))
            .build()

    fun subtitleConfiguration(subtitle: LocalSubtitle): MediaItem.SubtitleConfiguration =
        MediaItem.SubtitleConfiguration.Builder(Uri.fromFile(File(subtitle.path)))
            .setMimeType(subtitleMimeType(subtitle.path))
            .setLanguage(subtitle.languageCode)
            .setLabel(subtitle.label)
            .setSelectionFlags(if (subtitle.isDefault) C.SELECTION_FLAG_DEFAULT else 0)
            .build()

    fun subtitleMimeType(path: String): String =
        when (path.substringAfterLast('.', "").lowercase()) {
            "vtt" -> MimeTypes.TEXT_VTT
            "ass", "ssa" -> MimeTypes.TEXT_SSA
            "ttml", "dfxp", "xml" -> MimeTypes.APPLICATION_TTML
            else -> MimeTypes.APPLICATION_SUBRIP
        }
}
