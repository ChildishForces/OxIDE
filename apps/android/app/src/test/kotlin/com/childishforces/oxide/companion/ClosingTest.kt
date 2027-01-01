package com.childishforces.oxide.companion

import com.childishforces.oxide.companion.ui.withClosing
import org.junit.Assert.assertEquals
import org.junit.Test

class ClosingTest {
    private fun shown(before: String, now: String, finished: String = "") =
        withClosing(before.map { "$it" }, now.map { "$it" }, finished.map { "$it" }.toSet()) { it }.joinToString("")

    @Test
    fun whatIsGoneKeepsItsPlaceUntilItHasClosed() {
        assertEquals("abc", shown("abc", "ac"))
        assertEquals("abc", shown("abc", "bc"))
        assertEquals("abc", shown("abc", "ab"))
        assertEquals("ac", shown("abc", "ac", finished = "b"))
        assertEquals("abc", shown("abc", ""))
    }

    @Test
    fun whatComesShowsInItsOwnPlace() {
        assertEquals("abc", shown("ab", "abc"))
        assertEquals("abd", shown("ab", "ad"))
        // One that's asked again is open again.
        assertEquals("ab", shown("a", "ab", finished = "b"))
    }
}
