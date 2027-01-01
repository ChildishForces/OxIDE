package com.childishforces.oxide.companion

import com.childishforces.oxide.companion.core.Entry
import com.childishforces.oxide.companion.core.EntryBody
import com.childishforces.oxide.companion.core.EntryMedia
import com.childishforces.oxide.companion.core.Field
import com.childishforces.oxide.companion.core.FieldKind
import com.childishforces.oxide.companion.core.ChoiceOption
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.core.SessionState
import com.childishforces.oxide.companion.core.SessionSummary
import com.childishforces.oxide.companion.core.StepRun
import com.childishforces.oxide.companion.model.ChatRow
import com.childishforces.oxide.companion.model.QuestionDraft
import com.childishforces.oxide.companion.model.SessionNews
import com.childishforces.oxide.companion.model.SessionSearch
import com.childishforces.oxide.companion.model.Toast
import com.childishforces.oxide.companion.model.ago
import com.childishforces.oxide.companion.model.chatRows
import com.childishforces.oxide.companion.model.clock
import com.childishforces.oxide.companion.model.excerpt
import com.childishforces.oxide.companion.model.galleryItems
import com.childishforces.oxide.companion.model.initials
import com.childishforces.oxide.companion.model.newsOf
import com.childishforces.oxide.companion.model.projectColor
import com.childishforces.oxide.companion.model.stateOf
import com.childishforces.oxide.companion.model.tokens
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionsTest {
    @Test
    fun search() {
        val s = session(title = "Fix the Café menu")
        assertTrue(SessionSearch.matches(s, SessionSearch.words("  cafe  OXIDE ")))
        assertTrue(SessionSearch.matches(s, SessionSearch.words("claude fix")))
        assertFalse(SessionSearch.matches(s, SessionSearch.words("cafe tea")))
        assertTrue(SessionSearch.matches(session(title = ""), listOf("untitled")))
    }

    @Test
    fun times() {
        assertEquals(
            listOf("now", "now", "5m", "3h", "2d", "4w"),
            listOf(-9L, 59, 300, 3 * 3600, 2 * 86_400, 30 * 86_400).map { ago((1_000_000_000 - it).toULong(), 1_000_000_000) })
        assertEquals(listOf("0:07", "12:34", "1:02:03"), listOf(7_900L, 754_000, 3_723_000).map(::clock))
        assertEquals("0:00", clock(-5))
        assertEquals(listOf("950", "24k", "1.2M", "1M"), listOf(950uL, 24_999uL, 1_200_000uL, 1_000_000uL).map(::tokens))
    }

    @Test
    fun projects() {
        assertEquals(listOf("OX", "AS", "?", "ÉÀ"), listOf("OxIDE", "axum-service", "--", "été à").map(::initials))
        assertTrue(listOf("oxide", "axum-service", "été").all { projectColor(it) in 1..6 })
        assertEquals((5381 * 33 + 'a'.code) % 6 + 1, projectColor("a"))
    }

    @Test
    fun collapsedStates() {
        val working = session(state = SessionState.WORKING)
        val waiting = session(state = SessionState.WAITING)
        assertNull(stateOf(listOf(session())))
        assertEquals("2 working", stateOf(listOf(working, working))?.second)
        assertEquals("Needs input", stateOf(listOf(working, waiting))?.second)
    }

    @Test
    fun news() {
        val idle = session(updated = 5u)
        val working = session(SessionState.WORKING, updated = 6u)
        fun say(s: SessionSummary, was: SessionSummary?, rested: ULong? = 5u) =
            (newsOf(s, was, rested) as? SessionNews.Say)?.level
        assertEquals(Toast.Level.Info, say(session(updated = 7u), working))
        // Opened by the agent, with no turn: not news.
        assertEquals(SessionNews.Over, newsOf(idle, working, 5u))
        assertEquals(Toast.Level.Error, say(session(SessionState.FAILED), working))
        val one = session(SessionState.WAITING, waiting = 1u)
        assertEquals(Toast.Level.Attention, say(one, working))
        assertNull(newsOf(one, one, 5u))
        assertEquals(Toast.Level.Attention, say(session(SessionState.WAITING, waiting = 2u), one))
        assertEquals(SessionNews.Over, newsOf(working, one, 5u))
    }

    @Test
    fun excerpts() {
        assertEquals("a b", excerpt(" a\n\n b ", 3))
        assertEquals(listOf("", "1 attachment", "2 attachments"), listOf(0, 1, 2).map { excerpt(" ", it) })
    }

    @Test
    fun rowsFoldAndNameWhoSpeaks() {
        val entries = listOf(
            user(1u), agent(2u), entry(3u, EntryBody.Thought("t")), entry(4u, EntryBody.Thought("u")), agent(5u), agent(5u))
        val rows = chatRows(listOf(ChatRow.Cached("c")), entries, emptyList(), "Working", "Claude") {
            assertEquals(6, it.size)
            listOf(StepRun(2u, 3u, "Thought twice"))
        }
        assertEquals(listOf("cached", "entry:1", "entry:2", "run:3", "entry:5", "working"), rows.map { it.key })
        assertEquals(listOf("You", "Claude", null), listOf(1, 2, 4).map { (rows[it] as ChatRow.Item).actor })
        assertFalse((rows[3] as ChatRow.Run).last)
    }

    @Test
    fun gallery() {
        val a = EntryMedia(1uL, "a.png", false)
        val b = EntryMedia(2uL, "b.mov", true)
        val entries = listOf(
            entry(1u, EntryBody.User("x", listOf(a), emptyList())), entry(2u, EntryBody.Agent("y", listOf(b, a))))
        assertEquals(listOf(a, b), galleryItems(entries, b))
        val gone = EntryMedia(9uL, "z.png", false)
        assertEquals(listOf(gone), galleryItems(entries, gone))
    }

    @Test
    fun questionDrafts() {
        val options = listOf("One", "Two", "Three").map { ChoiceOption(it, null, false) }
        val field = Field("f", "Q", null, FieldKind.Choice(options, multiple = true, other = true))
        var d = QuestionDraft()
        assertFalse(d.answers(field))
        d = d.toggle("Three", field, true).toggle("One", field, true).toggleOther(field, true)
        assertFalse(d.answers(field))
        d = d.typed(field, " Mine ")
        assertEquals(listOf("One", "Three", "Mine"), d.answer(field).values)
        // Only one of them: each pick takes the place of the last.
        d = QuestionDraft().toggle("One", field, false).toggleOther(field, false)
        assertEquals(emptySet<String>(), d.picked(field))
        d = d.toggle("Two", field, false)
        assertEquals(listOf("Two"), d.answer(field).values)
        val number = Field("n", "N", null, FieldKind.Text(number = true, multiline = false))
        assertFalse(QuestionDraft().typed(number, "x").answers(number))
        assertTrue(QuestionDraft().typed(number, "-2.5").answers(number))
    }
}

internal fun session(
    state: SessionState = SessionState.IDLE, title: String = "A session", waiting: UInt = 0u, updated: ULong = 0u,
) = SessionSummary(
    id = SessionRef("p", "s"), projectName = "oxide", title = title, agent = "Claude", state = state,
    waiting = waiting, updated = updated)

private fun entry(id: ULong, body: EntryBody) = Entry(id, body)
private fun user(id: ULong) = entry(id, EntryBody.User("hi", emptyList(), emptyList()))
private fun agent(id: ULong) = entry(id, EntryBody.Agent("hello", emptyList()))
