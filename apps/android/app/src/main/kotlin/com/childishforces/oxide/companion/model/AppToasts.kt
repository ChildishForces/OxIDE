// What the app says in toasts: what this phone sent was done, and what
// happens in sessions the user isn't looking at (one waits for a response,
// or has finished). What failed is still said in a dialog: it explains
// itself at length, and mustn't go by unseen.

package com.childishforces.oxide.companion.model

import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.core.SessionState
import com.childishforces.oxide.companion.core.SessionSummary

/** What the toasts have already told of one Mac's sessions. */
class Told {
    /**
     * Its list came since it was chosen. The first is where things stand, not
     * news.
     */
    var listed = false

    /**
     * When each session was last used, as of its last rest: a turn moves that
     * on. An agent only opening its session also counts as working, but
     * doesn't.
     */
    val rested = mutableMapOf<SessionRef, ULong>()
    val asks = mutableSetOf<String>()
}

private val AppModel.macTitle: String get() = macName ?: "your Mac"

// MARK: What this phone sent

internal fun AppModel.toastSent(act: PendingAct?) = toaster.push(
    Toast(
        key = "sent", level = Toast.Level.Done, title = "${act?.label ?: "Done"} sent to $macTitle",
        body = if (act?.prompt != null) excerpt(act.prompt, act.media.size) else ""))

/** A session started with no prompt (one sent says so itself). */
internal fun AppModel.toastStarted(start: NewSession) {
    val agent = projects.firstOrNull { it.id == start.project }?.agents?.firstOrNull { it.id == start.agent }
    toaster.push(
        Toast(
            key = "sent", level = Toast.Level.Done, title = "Session started on $macTitle",
            body = agent?.name.orEmpty()))
}

/** A prompt in a line or so, or what was sent without words. */
internal fun excerpt(prompt: String, attached: Int): String {
    val words = prompt.split(Regex("\\s+")).filter { it.isNotEmpty() }.take(40)
    return when {
        words.isNotEmpty() -> words.joinToString(" ")
        attached == 0 -> ""
        attached == 1 -> "1 attachment"
        else -> "$attached attachments"
    }
}

// MARK: What happens in sessions

/** What a change to a session is worth saying, if anything. */
internal sealed interface SessionNews {
    data class Say(val level: Toast.Level, val body: String) : SessionNews

    /** Answered on the Mac, or at work again: what was said is over. */
    data object Over : SessionNews
}

/** The news in [s], which [was] so before; it last rested at [rested]. */
internal fun newsOf(s: SessionSummary, was: SessionSummary?, rested: ULong?): SessionNews? = when {
    s.state == SessionState.WAITING ->
        // Another request while one waits is news too.
        if (was?.state != SessionState.WAITING || s.waiting > was.waiting) {
            SessionNews.Say(
                Toast.Level.Attention,
                if (s.waiting > 1u) "${s.agent} is waiting for ${s.waiting} responses."
                else "${s.agent} is waiting for a response.")
        } else {
            null
        }
    s.state == SessionState.FAILED ->
        if (was?.state != SessionState.FAILED) {
            SessionNews.Say(Toast.Level.Error, "${s.agent} stopped with an error.")
        } else {
            null
        }
    s.state == SessionState.IDLE && was?.state == SessionState.WORKING && s.updated > (rested ?: 0uL) ->
        SessionNews.Say(Toast.Level.Info, "${s.agent} has finished.")
    s.state != was?.state -> SessionNews.Over
    else -> null
}

/** The Mac's list came: what's new in sessions not on the screen. */
internal fun AppModel.toastChanges(old: List<SessionSummary>) {
    val before = old.associateBy { it.id }
    for (s in sessions) {
        val rested = told.rested[s.id]
        if (s.state == SessionState.IDLE) told.rested[s.id] = s.updated
        if (!told.listed || isOpen(s.id)) continue
        when (val news = newsOf(s, before[s.id], rested)) {
            is SessionNews.Say -> toaster.push(
                Toast(
                    key = key(s.id), level = news.level, title = s.shownTitle, body = news.body,
                    agent = s.agent, action = Toast.Action("Open") { onGoTo(s.id) }))
            SessionNews.Over -> toaster.dismiss(key(s.id))
            null -> {}
        }
    }
    val listed = sessions.mapTo(mutableSetOf()) { it.id }
    for (gone in before.keys) if (gone !in listed) toaster.dismiss(key(gone))
    told.listed = true
}

/**
 * The Mac's asks came. One for a session shows as that session waiting; one
 * of none is at the top of the list, so it's only told over a session.
 */
internal fun AppModel.toastAsks() {
    for (a in otherAsks) {
        if (told.asks.add(a.id) && hasOpenSession) {
            toaster.push(
                Toast(
                    key = "ask:${a.id}", level = Toast.Level.Attention, title = a.title, body = a.text,
                    action = Toast.Action("Show") { onGoTo(null) }))
        }
    }
    val now = asks.mapTo(mutableSetOf()) { it.id }
    for (id in told.asks) if (id !in now) toaster.dismiss("ask:$id")
    told.asks.retainAll(now)
}

/** The user opened [ref]: its news is in front of them. */
internal fun AppModel.toastsRead(ref: SessionRef) = toaster.dismiss(key(ref))

private fun key(s: SessionRef) = "session:${s.project}:${s.session}"
