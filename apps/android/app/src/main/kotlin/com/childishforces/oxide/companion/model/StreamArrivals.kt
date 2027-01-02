// When each part of each agent reply arrived, so that what streams in can be
// revealed (D-1797604609). Kept outside the rows, which come and go as the
// transcript scrolls. Only text that arrives while the transcript is on
// screen is revealed: one that loads, or a session opened again, appears as
// it is.

package com.childishforces.oxide.companion.model

/**
 * The text of a block up to [end] (in characters, as drawn) arrived at [time]
 * (in ms); 0: it was there already.
 */
data class StreamArrival(val end: Int, val time: Long)

class StreamArrivals(
    /** What each block of a reply draws, its Markdown taken out. */
    private val drawn: (String) -> List<String>,
) {
    private class Reply(val drawn: List<String>, val blocks: List<List<StreamArrival>>)

    private val replies = mutableMapOf<ULong, Reply>()

    /**
     * A reply's text as last seen. With [live], whatever is new since then
     * arrived [now]; else all of it is old.
     */
    fun update(id: ULong, markdown: String, live: Boolean, now: Long) {
        val next = drawn(markdown)
        val before = replies[id]
        if (next == before?.drawn) return
        replies[id] = Reply(next, next.mapIndexed { i, text ->
            if (!live) return@mapIndexed listOf(StreamArrival(text.length, 0))
            val same = before?.drawn?.getOrNull(i).orEmpty().commonPrefixWith(text).length
            val kept = before?.blocks?.getOrNull(i).orEmpty().mapNotNull { a ->
                if (a.end <= same) a else if (same > 0) StreamArrival(same, a.time) else null
            }.distinctBy { it.end } // Clipped to the same end: the first.
            if (text.length > same) kept + StreamArrival(text.length, now) else kept
        })
    }

    /** Whether the reply has been seen. */
    fun knows(id: ULong): Boolean = id in replies

    /** Forgets the entries no longer in the transcript. */
    fun keep(ids: Set<ULong>) {
        replies.keys.retainAll(ids)
    }

    fun blocks(id: ULong): List<List<StreamArrival>>? = replies[id]?.blocks
}
