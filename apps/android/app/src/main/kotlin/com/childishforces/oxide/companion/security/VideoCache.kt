// Messages' videos as they were played (D-1797941083): each range that came
// from the Mac (a chunk of 512 KiB) is kept as a file, so playing a video
// again reads it from here and asks the Mac for nothing it already sent. Part
// of the Mac's cache (`TranscriptCache`): in its folder, encrypted alike,
// written on its queue, and erased with it. A video not played for 30 days
// goes too, and at most 512 MiB is kept for each Mac, the videos played
// longest ago going first, whole. Which chunks are kept, and what goes, is the
// Rust core's `VideoCacheIndex`; the files are here.
//
//     <mac>/videos                 the index (`VideoCacheIndex.encode`)
//     <mac>/Videos/<media>/<n>     chunk n of a video, the Mac's bytes

package com.childishforces.oxide.companion.security

import com.childishforces.oxide.companion.core.VideoCacheIndex
import com.childishforces.oxide.companion.core.videoCacheCap
import com.childishforces.oxide.companion.core.videoCacheChunk
import java.io.File

object VideoCache {
    /** Each Mac's index, once read. Only touched on `TranscriptCache.queue`. */
    private val indexes = mutableMapOf<String, VideoCacheIndex>()
    private val vault = Vault.Unlocked
    private val chunkSize = videoCacheChunk()
    private val now get() = (System.currentTimeMillis() / 1000).toULong()

    private fun indexFile(mac: String) = File(TranscriptCache.folder(mac), "videos")
    private fun videos(mac: String) = File(TranscriptCache.folder(mac), "Videos")
    private fun folder(mac: String, media: ULong) = File(videos(mac), media.toString())
    private fun file(mac: String, media: ULong, chunk: ULong) = File(folder(mac, media), chunk.toString())

    /**
     * The Mac's index, read the first time it's wanted. Files it doesn't list
     * (a write the app was stopped in, a video evicted then) go.
     */
    private fun index(mac: String): VideoCacheIndex = indexes.getOrPut(mac) {
        val index = VideoCacheIndex(vault.read(indexFile(mac)) ?: ByteArray(0), videoCacheCap())
        val kept = index.videos().associate { v ->
            v.media.toString() to v.chunks.mapTo(mutableSetOf()) { it.toString() }
        }
        for (dir in videos(mac).listFiles().orEmpty()) {
            val chunks = kept[dir.name]
            if (chunks == null) dir.deleteRecursively()
            else dir.listFiles().orEmpty().filter { it.name !in chunks }.forEach { it.delete() }
        }
        index
    }

    private fun save(mac: String, index: VideoCacheIndex) {
        runCatching { vault.write(indexFile(mac), index.encode()) }
    }

    private fun delete(mac: String, media: List<ULong>) {
        for (m in media) folder(mac, m).deleteRecursively()
    }

    class Kept(val size: ULong, val data: ByteArray)

    /** Chunk [chunk] of a video, if it's kept. Waits: not for the main thread. */
    fun chunk(mac: String, media: ULong, chunk: ULong): Kept? = TranscriptCache.queue.submit<Kept?> {
        val index = index(mac)
        val size = index.lookup(media, chunk, now) ?: return@submit null
        val data = vault.read(file(mac, media, chunk))
        if (data == null) index.missing(media, chunk)
        // When it was played, for which goes first.
        save(mac, index)
        data?.let { Kept(size, it) }
    }.get()

    /**
     * Keeps a range the Mac sent (`ConnectionListener.mediaRange`), and lets go
     * of what the cap or a change to the file says to.
     */
    fun store(mac: String, media: ULong, offset: ULong, size: ULong, data: ByteArray) {
        TranscriptCache.queue.execute {
            val index = index(mac)
            val plan = runCatching { index.store(media, offset, size, data.size.toULong(), now) }.getOrNull()
                ?: return@execute
            delete(mac, plan.delete)
            if (plan.keep) {
                val n = offset / chunkSize
                runCatching { vault.write(file(mac, media, n), data) }.onFailure { index.missing(media, n) }
            }
            if (plan.keep || plan.delete.isNotEmpty()) save(mac, index)
        }
    }

    /** Videos not played for `TranscriptCache.expiry` go. On the queue. */
    fun expire(mac: String) {
        val index = index(mac)
        val old = index.expire(now, (TranscriptCache.expiry / 1000).toULong())
        if (old.isEmpty()) return
        delete(mac, old)
        save(mac, index)
    }

    /** The Mac's cache was erased: its index goes too. On the queue. */
    fun forget(mac: String) {
        indexes.remove(mac)
    }
}
