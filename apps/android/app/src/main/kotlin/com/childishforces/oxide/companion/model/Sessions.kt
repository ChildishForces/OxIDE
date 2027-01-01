// What the session list says of sessions, and what its search finds.

package com.childishforces.oxide.companion.model

import com.childishforces.oxide.companion.core.OpenedFile
import com.childishforces.oxide.companion.core.Preview
import com.childishforces.oxide.companion.core.QueuedPrompt
import com.childishforces.oxide.companion.core.SessionState
import com.childishforces.oxide.companion.core.SessionSummary
import java.text.Normalizer

/** Its title as the list says it. */
val SessionSummary.shownTitle: String get() = title.ifEmpty { "Untitled session" }

/**
 * What the search field finds: the sessions with every word typed somewhere
 * in what their rows and headings say (the title, the project, the agent), in
 * any order, whatever the case and accents.
 */
object SessionSearch {
    private val marks = Regex("\\p{Mn}+")

    fun words(text: String): List<String> = text.split(Regex("\\s+")).filter { it.isNotEmpty() }

    fun matches(session: SessionSummary, words: List<String>): Boolean {
        val texts = listOf(session.shownTitle, session.projectName, session.agent).map(::plain)
        return words.all { word -> plain(word).let { w -> texts.any { w in it } } }
    }

    private fun plain(text: String) =
        marks.replace(Normalizer.normalize(text, Normalizer.Form.NFKD), "").lowercase()
}

/** How long ago [t] (seconds) was, as the desktop's list says it: now, 5m, 3h, 2d, 4w. */
fun ago(t: ULong, now: Long = System.currentTimeMillis() / 1000): String {
    val d = maxOf(0, now - t.toLong())
    return when {
        d < 60 -> "now"
        d < 3600 -> "${d / 60}m"
        d < 86_400 -> "${d / 3600}h"
        d < 604_800 -> "${d / 86_400}d"
        else -> "${d / 604_800}w"
    }
}

/**
 * What matters most of what a collapsed project's sessions are doing: it
 * mustn't hide an agent that waits.
 */
fun stateOf(sessions: List<SessionSummary>): Pair<SessionState, String>? {
    val waiting = sessions.count { it.state == SessionState.WAITING }
    if (waiting > 0) return SessionState.WAITING to if (waiting > 1) "$waiting need input" else "Needs input"
    val failed = sessions.count { it.state == SessionState.FAILED }
    if (failed > 0) return SessionState.FAILED to if (failed > 1) "$failed failed" else "Failed"
    val working = sessions.count { it.state == SessionState.WORKING }
    if (working > 0) return SessionState.WORKING to if (working > 1) "$working working" else "Working"
    return null
}

/**
 * A project's tile color, from its name, as the desktop picks it
 * (`welcome::recent::colour_index`: djb2 over the name's bytes): 1 to 6.
 */
fun projectColor(name: String): Int =
    (name.toByteArray().fold(5381u) { h, b -> h * 33u + b.toUByte() } % 6u).toInt() + 1

/**
 * A project's initials, as the desktop's tile shows them: the first letters
 * of its first two words, or the first two of its only one.
 */
fun initials(name: String): String {
    val words = name.split(Regex("[^\\p{L}\\p{N}]+")).filter { it.isNotEmpty() }
    return when (words.size) {
        0 -> "?"
        1 -> words[0].take(2)
        else -> words[0].take(1) + words[1].take(1)
    }.uppercase()
}

/** "main.x:12". */
val OpenedFile.name: String
    get() = path.substringAfterLast('/').let { file -> line?.let { "$file:$it" } ?: file }

/** The name of the one shown, else its file's. */
val Preview.name: String get() = previews.getOrNull(selected.toInt()) ?: file.substringAfterLast('/')

/** Its first line with something on it, as the desktop's row shows it. */
val QueuedPrompt.firstLine: String get() = text.lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() }.orEmpty()

/** 0:07, 12:34, 1:02:03. */
fun clock(ms: Long): String {
    val s = maxOf(0, ms) / 1000
    return if (s >= 3600) {
        "%d:%02d:%02d".format(java.util.Locale.ROOT, s / 3600, s / 60 % 60, s % 60)
    } else {
        "%d:%02d".format(java.util.Locale.ROOT, s / 60, s % 60)
    }
}

/** 950, 24k, 1.2M. */
fun tokens(n: ULong): String = when {
    n >= 1_000_000uL -> {
        val tenths = (n.toDouble() / 100_000).let(Math::round)
        if (tenths % 10 == 0L) "${tenths / 10}M" else "${tenths / 10}.${tenths % 10}M"
    }
    n >= 1000uL -> "${n / 1000uL}k"
    else -> "$n"
}
