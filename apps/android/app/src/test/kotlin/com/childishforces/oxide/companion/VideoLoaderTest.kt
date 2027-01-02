package com.childishforces.oxide.companion

import com.childishforces.oxide.companion.core.EntryMedia
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.model.VideoLoader
import com.childishforces.oxide.companion.security.VideoCache
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class VideoLoaderTest {
    private val file = ByteArray(105) { it.toByte() }
    private val cache = ConcurrentHashMap<Long, ByteArray>()
    private val asked = CopyOnWriteArrayList<Long>()
    private val main = Executors.newSingleThreadExecutor()
    private var size = file.size.toLong()

    /** Whether the Mac can be asked, and answers. */
    @Volatile private var live = true

    private val loader: VideoLoader = VideoLoader(
        EntryMedia(1uL, "a.mov", true), SessionRef("p", "s"), 10,
        kept = { i -> cache[i]?.let { VideoCache.Kept(size.toULong(), it) } },
        keep = { offset, _, data -> cache[offset / 10] = data },
        get = { offset, len -> live && answer(offset, len) },
        main = { main.execute(it) })

    private fun answer(offset: Long, len: Long): Boolean {
        asked += offset
        val data = if (size == 0L) ByteArray(0) else file.copyOfRange(offset.toInt(), minOf(size, offset + len).toInt())
        main.execute { loader.received(offset, size, data) }
        return true
    }

    private fun all(from: Long = 0): ByteArray {
        var at = from
        var out = ByteArray(0)
        val buffer = ByteArray(7)
        while (true) {
            val n = loader.read(at, buffer, 0, buffer.size)
            if (n < 0) return out
            out += buffer.copyOf(n)
            at += n
        }
    }

    @After
    fun over() {
        loader.stop()
        main.shutdownNow()
    }

    @Test
    fun readsInOrderAndOnce() {
        assertEquals(105L, loader.length())
        assertArrayEquals(file, all())
        assertArrayEquals(file.copyOfRange(93, 105), all(93))
        assertEquals(asked.size, asked.toSet().size)
        assertEquals(11, asked.size)
    }

    @Test
    fun keptOnesAreNotAskedFor() {
        for (i in 0L..10) cache[i] = file.copyOfRange(i.toInt() * 10, minOf(105, i.toInt() * 10 + 10))
        live = false
        assertArrayEquals(file, all())
        assertTrue(asked.isEmpty())
    }

    @Test
    fun goesOnOnceConnectedAgain() {
        live = false
        val read = Executors.newSingleThreadExecutor()
        val got = read.submit<ByteArray> { all() }
        Thread.sleep(100)
        loader.lost()
        live = true
        loader.resume()
        assertArrayEquals(file, got.get(5, TimeUnit.SECONDS))
        read.shutdown()
    }

    @Test
    fun goneOrClosed() {
        size = 0
        assertThrows(IOException::class.java) { loader.length() }
        loader.stop()
        assertThrows(IOException::class.java) { loader.read(0, ByteArray(1), 0, 1) }
    }
}
