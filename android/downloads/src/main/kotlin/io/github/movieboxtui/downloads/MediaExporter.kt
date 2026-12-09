package io.github.movieboxtui.downloads

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.MediaStore
import io.github.movieboxtui.data.settings.AppSettings
import io.github.movieboxtui.data.settings.DownloadLocation
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/**
 * Moves finished downloads out of app storage when the user chose another location:
 * the shared Movies collection (MediaStore, Android 10+) or a folder picked with the Storage
 * Access Framework. On failure the file simply stays in app storage.
 */
object MediaExporter {
    data class Exported(val video: String, val subtitle: String?)

    suspend fun export(context: Context, video: File, subtitle: File?, settings: AppSettings): Exported? = withContext(Dispatchers.IO) {
        if (!video.exists()) return@withContext null
        val result = runCatching {
            when (settings.downloadLocation) {
                DownloadLocation.APP_STORAGE -> null
                DownloadLocation.MOVIES_COLLECTION -> {
                    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return@runCatching null
                    val videoUri = toMediaStore(context, video, mimeFor(video.name)) ?: return@runCatching null
                    val subUri = subtitle?.takeIf { it.exists() }?.let { toMediaStore(context, it, "application/x-subrip", subtitleCollection = true) }
                    Exported(videoUri.toString(), subUri?.toString())
                }
                DownloadLocation.CUSTOM_FOLDER -> {
                    val tree = settings.customDownloadTreeUri?.let(Uri::parse) ?: return@runCatching null
                    val videoUri = toTree(context, tree, video, mimeFor(video.name)) ?: return@runCatching null
                    val subUri = subtitle?.takeIf { it.exists() }?.let { toTree(context, tree, it, "application/x-subrip") }
                    Exported(videoUri.toString(), subUri?.toString())
                }
            }
        }.getOrNull()
        if (result != null) {
            video.delete()
            if (result.subtitle != null) subtitle?.delete()
        }
        result
    }

    fun delete(context: Context, uri: String) {
        runCatching {
            val parsed = Uri.parse(uri)
            if (DocumentsContract.isDocumentUri(context, parsed)) {
                DocumentsContract.deleteDocument(context.contentResolver, parsed)
            } else {
                context.contentResolver.delete(parsed, null, null)
            }
        }
    }

    private fun toMediaStore(context: Context, file: File, mime: String, subtitleCollection: Boolean = false): Uri? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return null
        val resolver = context.contentResolver
        val collection = if (subtitleCollection) {
            MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        } else {
            MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        }
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, file.name)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, if (subtitleCollection) "Download/MovieBox" else "Movies/MovieBox")
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = resolver.insert(collection, values) ?: return null
        return try {
            resolver.openOutputStream(uri)?.use { out -> file.inputStream().use { it.copyTo(out, 1 shl 20) } }
                ?: error("no output stream")
            values.clear()
            values.put(MediaStore.MediaColumns.IS_PENDING, 0)
            resolver.update(uri, values, null, null)
            uri
        } catch (e: Exception) {
            resolver.delete(uri, null, null)
            null
        }
    }

    private fun toTree(context: Context, tree: Uri, file: File, mime: String): Uri? {
        val resolver = context.contentResolver
        val parent = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
        val created = DocumentsContract.createDocument(resolver, parent, mime, file.name) ?: return null
        return try {
            resolver.openOutputStream(created)?.use { out -> file.inputStream().use { it.copyTo(out, 1 shl 20) } }
                ?: error("no output stream")
            created
        } catch (e: Exception) {
            runCatching { DocumentsContract.deleteDocument(resolver, created) }
            null
        }
    }

    fun mimeFor(name: String): String = when (name.substringAfterLast('.', "").lowercase()) {
        "mkv" -> "video/x-matroska"
        "webm" -> "video/webm"
        "avi" -> "video/x-msvideo"
        "ts" -> "video/mp2t"
        "mov" -> "video/quicktime"
        else -> "video/mp4"
    }
}
