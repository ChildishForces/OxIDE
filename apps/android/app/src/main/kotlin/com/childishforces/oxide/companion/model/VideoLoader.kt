// A message's video, read from the file on the Mac as it's played: in ranges
// (`Connection.getMedia`, at most a chunk of 512 KiB each), so it starts
// before the whole file is here and seeks anywhere in it (D-1797746235).
// Each chunk that comes is kept in the Mac's cache (`VideoCache`), and a
// chunk kept there is read from it instead of being asked for again
// (D-1797941083). A few dozen chunks are held in memory as it plays.
//
// The player reads on a thread of its own and waits there for the bytes;
// everything else happens on the main one.

package com.childishforces.oxide.companion.model

import com.childishforces.oxide.companion.core.EntryMedia
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.security.VideoCache
import com.childishforces.oxide.companion.support.onMain
import java.io.IOException
import java.util.concurrent.Executors
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

class VideoLoader(
    val media: EntryMedia,
    val session: SessionRef,
    private val chunk: Long,
    /** A chunk as the cache has it. Waits. */
    private val kept: (Long) -> VideoCache.Kept?,
    private val keep: (offset: Long, size: Long, data: ByteArray) -> Unit,
    /** Asks the Mac for a range, on the main thread; false when it can't now. */
    private val get: (offset: Long, len: Long) -> Boolean,
    private val main: (() -> Unit) -> Unit = ::onMain,
) {
    constructor(media: EntryMedia, session: SessionRef, app: AppModel, mac: String, chunk: Long = app.mediaChunk) :
        this(
            media, session, chunk,
            kept = { VideoCache.chunk(mac, media.id, it.toULong()) },
            keep = { offset, size, data -> VideoCache.store(mac, media.id, offset.toULong(), size.toULong(), data) },
            get = { offset, len -> app.getMedia(session, media.id, offset, len) })

    private val lock = ReentrantLock()
    private val changed = lock.newCondition()

    /** The file's size, once the first range says it; 0: there's none. */
    private var size = -1L

    /** What came, by chunk, the least recently used first. */
    private val chunks = object : LinkedHashMap<Long, ByteArray>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: Map.Entry<Long, ByteArray>) = size > KEPT
    }

    /** Chunks asked for and not yet come. */
    private val asked = mutableSetOf<Long>()

    /** The chunk the player waits for. */
    private var wanted: Long? = null
    private var stopped = false

    /** The file's size, once it's known. Waits. */
    fun length(): Long = lock.withLock {
        while (size < 0) await(0)
        if (size == 0L) throw IOException(GONE)
        size
    }

    /** Copies bytes from [position] on; how many, or -1 at its end. Waits. */
    fun read(position: Long, into: ByteArray, offset: Int, length: Int): Int = lock.withLock {
        while (true) {
            if (size == 0L) throw IOException(GONE)
            if (size in 0..position) return -1
            val index = position / chunk
            val data = chunks[index]
            val from = (position - index * chunk).toInt()
            if (data != null && from < data.size) {
                val n = minOf(length, data.size - from)
                data.copyInto(into, offset, from, from + n)
                ahead(index)
                return n
            }
            await(index)
        }
        @Suppress("UNREACHABLE_CODE") -1
    }

    private fun await(index: Long) {
        if (stopped) throw IOException("The video was closed.")
        wanted = index
        ask(index)
        ahead(index)
        try {
            changed.await()
        } finally {
            wanted = null
        }
        if (stopped) throw IOException("The video was closed.")
    }

    /** The chunks after [index], which the player needs next. */
    private fun ahead(index: Long) {
        for (i in index + 1 until index + AT_ONCE) if (size >= 0 && i * chunk < size) ask(i)
    }

    /**
     * Reads a chunk from the cache, or asks the Mac for it when it isn't
     * kept.
     */
    private fun ask(index: Long) {
        if (stopped || chunks.containsKey(index) || index in asked || asked.size >= AT_ONCE) return
        asked += index
        reads.execute {
            val had = kept(index)
            if (had != null) {
                arrived(index * chunk, had.size.toLong(), had.data)
            } else {
                main {
                    // Dropped meanwhile (`lost`, `stop`): asked again when wanted.
                    val still = lock.withLock { !stopped && index in asked }
                    if (still && !get(index * chunk, chunk)) lock.withLock { asked -= index }
                }
            }
        }
    }

    /** A range the Mac sent: kept in the cache, and played. */
    fun received(offset: Long, size: Long, data: ByteArray) {
        if (lock.withLock { stopped }) return
        keep(offset, size, data)
        arrived(offset, size, data)
    }

    private fun arrived(offset: Long, size: Long, data: ByteArray): Unit = lock.withLock {
        if (stopped) return
        asked -= offset / chunk
        // The file changed on the Mac: what came of it before doesn't fit.
        if (this.size in 0..Long.MAX_VALUE && this.size != size) chunks.clear()
        this.size = size
        if (size > 0 && data.isNotEmpty()) chunks[offset / chunk] = data
        changed.signalAll()
    }

    /** The connection dropped: what was asked won't come. */
    fun lost() = lock.withLock { asked.clear() }

    /** The session is live again: asks for what's still wanted. */
    fun resume() = lock.withLock { wanted?.let { ask(it) } ?: Unit }

    /** Fails what the player still waits for, and forgets what came. */
    fun stop() = lock.withLock {
        stopped = true
        chunks.clear()
        asked.clear()
        changed.signalAll()
    }

    private companion object {
        const val GONE = "The video is no longer on your Mac."

        /** Chunks kept: 24 MiB. */
        const val KEPT = 48

        /** Chunks asked for at once, and how far ahead of what's read. */
        const val AT_ONCE = 3
        val reads = Executors.newCachedThreadPool { Thread(it, "video-reads") }
    }
}
