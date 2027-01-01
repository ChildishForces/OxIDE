// A picture or video chosen for the next prompt: a copy of it the app can
// read (in its cache folder), and a thumbnail.

package com.childishforces.oxide.companion.model

import android.content.ContentResolver
import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Size
import android.webkit.MimeTypeMap
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.childishforces.oxide.companion.core.MediaFile
import java.io.File
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class ComposerMedia(val file: File, val mediaType: String, val thumbnail: ImageBitmap?) {
    val id: String get() = file.parentFile?.name.orEmpty()
    val isVideo: Boolean get() = mediaType.startsWith("video/")
    val sent: MediaFile get() = MediaFile(path = file.path, name = file.name, mediaType = mediaType)

    /** Deletes the copy (once sent, or removed from the composer). */
    fun discard() {
        file.parentFile?.deleteRecursively()
    }

    companion object {
        /** Pictures and videos a prompt carries at most (the protocol's limit). */
        const val MOST = 8

        /** The pictures agents read; any other is made a PNG. */
        private val kept = setOf("image/png", "image/jpeg", "image/heic", "image/gif", "image/webp")
        private lateinit var folder: File

        fun install(context: Context) {
            folder = File(context.cacheDir, "outgoing")
        }

        /** Copies a run that was cut short left behind. */
        fun discardAll() {
            folder.deleteRecursively()
        }

        /** What [uri] holds, copied out; null if it can't be read. */
        suspend fun load(context: Context, uri: Uri): ComposerMedia? = withContext(Dispatchers.IO) {
            val into = File(folder, UUID.randomUUID().toString())
            runCatching { copy(context.contentResolver, uri, into) }
                .onFailure { into.deleteRecursively() }.getOrNull()
        }

        private fun copy(resolver: ContentResolver, uri: Uri, into: File): ComposerMedia? {
            val type = resolver.getType(uri)?.lowercase() ?: return null
            val video = type.startsWith("video/")
            if (!video && !type.startsWith("image/")) return null
            into.mkdirs()
            val name = name(resolver, uri, type)
            if (!video && type !in kept) {
                val file = File(into, name.substringBeforeLast('.') + ".png")
                val picture = ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, uri)) { d, _, _ ->
                    d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                }
                file.outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
                return ComposerMedia(file, "image/png", thumbnail(file, video = false))
            }
            val file = File(into, name)
            (resolver.openInputStream(uri) ?: return null).use { from -> file.outputStream().use { from.copyTo(it) } }
            return ComposerMedia(file, type, thumbnail(file, video))
        }

        /** Its name where it's from, made safe for a file here. */
        private fun name(resolver: ContentResolver, uri: Uri, type: String): String {
            val given = runCatching {
                resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                    if (it.moveToFirst()) it.getString(0) else null
                }
            }.getOrNull()
            val ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(type) ?: type.substringAfter('/')
            return fileName(given, ext, type.startsWith("video/"))
        }

        internal fun fileName(given: String?, ext: String, video: Boolean): String {
            val safe = given.orEmpty().substringAfterLast('/').filter { !it.isISOControl() }
                .trimStart('.').takeLast(100)
            return when {
                safe.isBlank() -> (if (video) "video" else "picture") + ".$ext"
                '.' in safe -> safe
                else -> "$safe.$ext"
            }
        }

        private fun thumbnail(file: File, video: Boolean): ImageBitmap? = runCatching {
            val size = Size(SIDE, SIDE)
            val shrunk = if (video) {
                android.media.ThumbnailUtils.createVideoThumbnail(file, size, null)
            } else {
                android.media.ThumbnailUtils.createImageThumbnail(file, size, null)
            }
            shrunk.asImageBitmap()
        }.getOrNull()

        private const val SIDE = 256
    }
}
