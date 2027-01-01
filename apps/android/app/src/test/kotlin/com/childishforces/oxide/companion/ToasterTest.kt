package com.childishforces.oxide.companion

import androidx.compose.ui.geometry.Offset
import com.childishforces.oxide.companion.model.Toast
import com.childishforces.oxide.companion.model.Toaster
import com.childishforces.oxide.companion.ui.fits
import com.childishforces.oxide.companion.ui.places
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class ToasterTest {
    private fun TestScope.toaster(reads: Boolean = false) =
        Toaster(backgroundScope, { currentTime }, readAloud = { reads }).also { it.shows(true) }

    private fun toast(key: String, level: Toast.Level = Toast.Level.Info, act: (() -> Unit)? = null) =
        Toast(key, level, key, action = act?.let { Toast.Action("Open", it) })

    private val Toaster.keys get() = showing.map { it.toast.key }

    @Test
    fun goesByItself() = runTest {
        val t = toaster()
        t.push(toast("a"))
        t.push(toast("b", Toast.Level.Error))
        advanceTimeBy(3900)
        assertEquals(listOf("b", "a"), t.keys)
        advanceTimeBy(200)
        assertEquals(listOf("b"), t.keys)
        advanceTimeBy(4500)
        assertTrue(t.cards.isEmpty())
    }

    /** A toast about the same thing takes the old one's place. */
    @Test
    fun sameKey() = runTest {
        val t = toaster()
        t.push(toast("a"))
        t.push(toast("a", Toast.Level.Error))
        assertEquals(listOf(Toast.Level.Error), t.showing.map { it.toast.level })
    }

    @Test
    fun waitsWhileHeldOpenedOrAway() = runTest {
        val t = toaster()
        t.push(toast("a"))
        advanceTimeBy(3000)
        t.expand(true)
        advanceTimeBy(60_000)
        t.expand(false)
        t.drag(t.showing[0].id, Offset(3f, 0f))
        advanceTimeBy(60_000)
        t.cancelDrag()
        t.shows(false)
        advanceTimeBy(60_000)
        t.shows(true)
        assertEquals(listOf("a"), t.keys)
        advanceTimeBy(1100)
        assertTrue(t.keys.isEmpty())
    }

    @Test
    fun swipes() = runTest {
        val t = toaster()
        for (k in listOf("a", "b", "c", "d")) t.push(toast(k))
        fun id(key: String) = t.showing.first { it.toast.key == key }.id
        t.drop(id("d"), Offset(0f, -50f), Offset(0f, -50f))
        // Flung back: it stays.
        t.drop(id("c"), Offset(50f, 0f), Offset(-200f, 0f))
        assertEquals(listOf("c", "b", "a"), t.keys)
        t.drop(id("c"), Offset(10f, 0f), Offset(130f, 0f))
        assertEquals(listOf("b", "a"), t.keys)
        assertTrue(t.cards.first { it.toast.key == "c" }.drag.x > 0)
        // Pulled down: the stack opens out.
        t.drop(id("b"), Offset(0f, 30f), Offset(0f, 30f))
        assertTrue(t.expanded)
    }

    @Test
    fun actsOnce() = runTest {
        var acted = 0
        val t = toaster()
        t.push(toast("a") { acted++ })
        val id = t.showing[0].id
        t.act(id)
        t.act(id)
        assertEquals(1, acted)
    }

    /** One with a button waits for a screen reader to get to it. */
    @Test
    fun readAloud() = runTest {
        val t = toaster(reads = true)
        t.push(toast("a") {})
        advanceTimeBy(19_000)
        assertEquals(listOf("a"), t.keys)
    }

    @Test
    fun stack() = runTest {
        val t = toaster()
        for (k in listOf("a", "b", "c", "d")) t.push(toast(k))
        for (c in t.cards) t.measured(c.id, 60f)
        val closed = places(t.cards, false, 600f)
        assertEquals(listOf(0f, 10f, 20f, 20f), t.cards.map { closed.of[it.id]!!.y })
        assertEquals(listOf(1f, 1f, 1f, 0f), t.cards.map { closed.of[it.id]!!.opacity })
        assertEquals(1, closed.waiting)
        val open = places(t.cards, true, 600f)
        assertEquals(listOf(0f, 70f, 140f, 210f), t.cards.map { open.of[it.id]!!.y })
        assertEquals(0, open.waiting)
        // No room for all: "+N more" needs some too.
        assertEquals(2, fits(List(4) { 60f }, 180f))
        assertEquals(1, fits(List(4) { 60f }, 10f))
    }
}
