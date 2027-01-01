// A transcript as the chat's rows: which entries fold into one line, and who
// speaks from where (the iOS app's `ChatViewController.show`).

package com.childishforces.oxide.companion.model

import com.childishforces.oxide.companion.core.Ask
import com.childishforces.oxide.companion.core.Entry
import com.childishforces.oxide.companion.core.EntryBody
import com.childishforces.oxide.companion.core.EntryMedia
import com.childishforces.oxide.companion.core.FoldEntry
import com.childishforces.oxide.companion.core.LastEntry
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.core.SessionState
import com.childishforces.oxide.companion.core.StepRun
import com.childishforces.oxide.companion.core.foldSteps
import com.childishforces.oxide.companion.core.workingLabel

/** A row of the transcript. */
sealed interface ChatRow {
    val key: String

    /** What's shown is a saved copy, and why. */
    data class Cached(val text: String) : ChatRow {
        override val key get() = "cached"
    }

    /** "Loading…" or "Nothing saved", when there are no entries. */
    data class Placeholder(val text: String) : ChatRow {
        override val key get() = "placeholder"
    }

    /** An entry, and who speaks from it on when it starts their part. */
    data class Item(val entry: Entry, val actor: String?) : ChatRow {
        override val key get() = "entry:${entry.id}"
    }

    /** Two or more steps in a row as one line: what they did. */
    data class Run(
        val entries: List<Entry>,
        val summary: String,
        val actor: String?,
        /**
         * It's the transcript's end, so the steps are going on while the
         * agent works.
         */
        val last: Boolean,
    ) : ChatRow {
        override val key get() = "run:${entries[0].id}"
    }

    /** What OxIDE asks for the session's agent, after its entries. */
    data class Asked(val ask: Ask) : ChatRow {
        override val key get() = "ask:${ask.id}"
    }

    /** What the agent is doing, last while it works. */
    data class Working(val label: String) : ChatRow {
        override val key get() = "working"
    }
}

/**
 * The rows of [entries]; [fold] finds the runs of steps (the Rust core's
 * `foldSteps`, which folds as the desktop does).
 */
fun chatRows(
    notices: List<ChatRow>, entries: List<Entry>, asks: List<Ask>, working: String?, agent: String,
    fold: (List<FoldEntry>) -> List<StepRun> = ::foldSteps,
): List<ChatRow> {
    // The usage line is always last, and isn't part of the work.
    val end = entries.indexOfLast { it.body !is EntryBody.Usage }
    val runs = fold(
        entries.map {
            when (val b = it.body) {
                is EntryBody.Thought -> FoldEntry.Thought
                is EntryBody.Tool -> FoldEntry.Tool(b.tool, b.title)
                is EntryBody.Diff -> FoldEntry.Diff
                else -> FoldEntry.Other
            }
        }).associateBy { it.first.toInt() }
    val rows = notices.toMutableList()
    val seen = mutableSetOf<ULong>()
    var speaking: String? = null
    var folded = -1
    entries.forEachIndexed { i, entry ->
        if (!seen.add(entry.id)) return@forEachIndexed
        val actor = when (entry.body) {
            is EntryBody.Notice, is EntryBody.Usage -> null
            is EntryBody.User -> YOU.also { speaking = it }
            else -> if (speaking != agent) agent.also { speaking = it } else null
        }
        val run = runs[i]
        if (run != null) {
            folded = run.last.toInt()
            rows += ChatRow.Run(entries.subList(i, folded + 1).toList(), run.summary, actor, folded == end)
        } else if (i > folded) {
            rows += ChatRow.Item(entry, actor)
        }
    }
    asks.distinctBy { it.id }.mapTo(rows) { ChatRow.Asked(it) }
    working?.let { rows += ChatRow.Working(it) }
    return rows
}

private const val YOU = "You"

/** The pictures and videos in the session's messages, oldest first, each once. */
fun galleryItems(entries: List<Entry>, opening: EntryMedia): List<EntryMedia> {
    val items = entries.flatMap { it.media }.distinctBy { it.id }
    return if (items.any { it.id == opening.id }) items else listOf(opening)
}

val Entry.media: List<EntryMedia>
    get() = when (val b = body) {
        is EntryBody.User -> b.media
        is EntryBody.Agent -> b.media
        else -> emptyList()
    }

/** The rows above the entries. */
internal fun AppModel.notices(ref: SessionRef): List<ChatRow> = buildList {
    val connected = link == LinkState.Connected
    val noProjects = listing == Listing.NoProjects
    if (ref in cachedOnly) {
        add(
            ChatRow.Cached(
                when {
                    !connected -> "Saved copy. Your Mac can't be reached right now."
                    noProjects -> "Saved copy. No project is open on your Mac."
                    else -> "Saved copy. Your Mac is loading the session."
                }))
    }
    val entries = transcripts[ref]
    when {
        entries == null && connected && noProjects ->
            add(ChatRow.Placeholder("Open a project in OxIDE on your Mac to load this session."))
        entries == null -> add(ChatRow.Placeholder(if (connected) "Loading…" else "Nothing saved for this session."))
        entries.isEmpty() -> add(ChatRow.Placeholder("Nothing here yet. Send a prompt to start."))
    }
}

/**
 * What the agent is doing, for the line at the transcript's end. Not said of
 * a saved copy, or once the Mac can't be reached: it isn't known then.
 */
internal fun AppModel.working(ref: SessionRef): String? {
    val entries = transcripts[ref] ?: return null
    if (ref in cachedOnly || !(link == LinkState.Connected || resuming)) return null
    val state = summary(ref)?.state
    if (state != SessionState.WORKING && state != SessionState.WAITING) return null
    // The usage line is always last, and a call's changes come after it.
    val step = when (val b = entries.lastOrNull { it.body !is EntryBody.Usage && it.body !is EntryBody.Diff }?.body) {
        is EntryBody.Thought -> LastEntry.Thought
        is EntryBody.Agent -> LastEntry.Agent
        is EntryBody.Tool -> LastEntry.Tool(b.tool, b.status)
        else -> LastEntry.Other
    }
    return workingLabel(step, state == SessionState.WAITING)
}
