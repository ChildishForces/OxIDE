// Toasts: short messages that come and go over whatever the app shows, as
// the desktop's do (`crates/oxide-ui/src/kit/widgets/toasts.rs`). This is
// the owner's side: `push` a `Toast`; `ToastStack` draws them.
//
// Each toast has a key saying what it's about. A toast pushed with the key
// of one showing takes its place, and `dismiss(key)` sends one whose news
// is over (a session answered on the Mac).

package com.childishforces.oxide.companion.model

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import kotlin.math.abs
import kotlin.math.exp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

data class Toast(
    val key: String,
    val level: Level,
    val title: String,
    /** Text under the title, cut at three lines. */
    val body: String = "",
    /** The agent whose news it is: its icon, in place of the level's. */
    val agent: String? = null,
    /** Its icon is a document's. */
    val document: Boolean = false,
    /** A button under the text. Tapping the toast does it too. */
    val action: Action? = null,
) {
    /**
     * How long it shows, in ms: the desktop's times, less for what the user
     * just did.
     */
    enum class Level(val linger: Long) {
        /** Something this phone sent was done. */
        Done(3000),
        Info(4000),

        /** Something waits for the user. */
        Attention(8000),
        Error(8000),
    }

    class Action(val title: String, val run: () -> Unit)
}

class Toaster(
    private val scope: CoroutineScope,
    private val now: () -> Long,
    /** A toast was pushed while the app shows: say it aloud, and buzz. */
    private val said: (Toast) -> Unit = {},
    /** A screen reader is on: it takes a while to get to a toast. */
    private val readAloud: () -> Boolean = { false },
) {
    /** A toast in the stack, moving. Lengths are in dp. */
    data class Card(
        val id: Int,
        val toast: Toast,
        /**
         * How long it has left, counted only while it shows and nothing holds
         * the stack.
         */
        val left: Long,
        /** Its own height, once laid out (0 until then). */
        val height: Float = 0f,
        /** Going: fading as it moves away. */
        val gone: Boolean = false,
        /** Where it was in the stack when it was sent. */
        val from: Float = 0f,
        /** Moved by a finger. */
        val drag: Offset = Offset.Zero,
    )

    /** Newest first, those going included. */
    var cards by mutableStateOf<List<Card>>(emptyList())
        private set

    /** Opened out into a column by a tap. */
    var expanded by mutableStateOf(false)
        private set

    /** A finger is on a toast. */
    var held by mutableStateOf(false)
        private set

    /**
     * The app is in front and unlocked: else none show, and none count down,
     * as toasts name sessions.
     */
    var isOnScreen by mutableStateOf(false)
        private set
    private var nextId = 0
    private var countdown: Job? = null
    private var countingSince: Long? = null

    val showing: List<Card> get() = cards.filter { !it.gone }

    /** The app came to the front, or left it. */
    fun shows(on: Boolean) {
        if (on == isOnScreen) return
        settle()
        isOnScreen = on
        recount()
    }

    // MARK: The owner's side

    fun push(toast: Toast) {
        settle()
        cards.firstOrNull { !it.gone && it.toast.key == toast.key }?.let { send(it.id) }
        nextId += 1
        val left = if (toast.action != null && readAloud()) READING else toast.level.linger
        cards = listOf(Card(nextId, toast, left)) + cards
        if (isOnScreen) said(toast)
        recount()
    }

    /** Sends the toast about [key], if it's still there. */
    fun dismiss(key: String) {
        for (c in showing) if (c.toast.key == key) dismiss(c.id)
    }

    /**
     * Takes every toast away at once: what they say must not be shown any
     * longer (a Mac forgotten, or that revoked this phone).
     */
    fun clear() {
        countingSince = null
        cards = emptyList()
        expanded = false
        held = false
        recount()
    }

    // MARK: The stack's side

    fun dismiss(id: Int) {
        settle()
        send(id)
        recount()
    }

    fun act(id: Int) {
        val card = showing.firstOrNull { it.id == id } ?: return
        dismiss(id)
        card.toast.action?.run?.invoke()
    }

    fun expand(on: Boolean) {
        if (on == expanded) return
        settle()
        expanded = on
        recount()
    }

    /** A card was laid out. */
    fun measured(id: Int, height: Float) = change(id) { if (it.height == height) it else it.copy(height = height) }

    /**
     * A finger moves toast [id]: it follows up and to the sides, and gives
     * only a little when pulled down.
     */
    fun drag(id: Int, by: Offset) {
        if (showing.none { it.id == id }) return
        if (!held) {
            settle()
            held = true
            recount()
        }
        val to = when {
            abs(by.x) > abs(by.y) -> Offset(by.x, 0f)
            by.y < 0 -> Offset(0f, by.y)
            else -> Offset(0f, 12 * (1 - exp(-by.y / 60)))
        }
        change(id) { it.copy(drag = to) }
    }

    /**
     * The finger lifted at [at], on its way to [end]: far or fast enough
     * sends the toast the way it was going; pulled down, the stack opens out.
     */
    fun drop(id: Int, at: Offset, end: Offset) {
        settle()
        held = false
        val across = abs(at.x) > abs(at.y)
        val moved = if (across) abs(at.x) else -at.y
        val going = if (across) abs(end.x) else -end.y
        val sameWay = !across || (at.x < 0) == (end.x < 0)
        if (sameWay && (moved > SWIPE || going > FLICK)) {
            send(id, if (across) (if (at.x < 0) -1f else 1f) else null)
        } else {
            if (!across && at.y > 20 && showing.size > 1) expanded = true
            change(id) { it.copy(drag = Offset.Zero) }
        }
        recount()
    }

    /** The system took the touch. */
    fun cancelDrag() {
        if (!held) return
        settle()
        held = false
        cards = cards.map { if (it.gone) it else it.copy(drag = Offset.Zero) }
        recount()
    }

    private fun change(id: Int, edit: (Card) -> Card) {
        cards = cards.map { if (it.id == id) edit(it) else it }
    }

    private fun send(id: Int, across: Float? = null) {
        if (showing.none { it.id == id }) return
        val ahead = showing.takeWhile { it.id != id }
        val from = if (expanded) {
            ahead.fold(0f) { y, c -> y + c.height + GAP }
        } else {
            minOf(ahead.size, VISIBLE - 1) * PEEK
        }
        change(id) {
            it.copy(gone = true, from = from, drag = if (across != null) Offset(across * 500, 0f) else it.drag)
        }
        if (showing.size < 2) expanded = false
        scope.launch {
            delay(LEAVING)
            cards = cards.filter { it.id != id }
        }
    }

    // MARK: Counting down

    /** Takes the time passed off those that were counting. */
    private fun settle() {
        val since = countingSince ?: return
        countingSince = null
        val passed = now() - since
        val counted = showing.take(VISIBLE).map { it.id }
        cards = cards.map { if (it.id in counted) it.copy(left = it.left - passed) else it }
    }

    /**
     * Waits for the next one due to go: one timer, and none while nothing
     * counts (none showing, a finger on one, opened out, the app away).
     */
    private fun recount() {
        settle()
        countdown?.cancel()
        countdown = null
        val next = showing.take(VISIBLE).minOfOrNull { it.left }
        if (!isOnScreen || held || expanded || next == null) return
        countingSince = now()
        countdown = scope.launch {
            delay(maxOf(next, 0))
            settle()
            for (c in showing.take(VISIBLE)) if (c.left <= 20) send(c.id)
            recount()
        }
    }

    companion object {
        /** How many show at once, stacked (opened out, as many as fit). */
        const val VISIBLE = 3

        /** Between toasts opened out; how much of each one behind shows. */
        const val GAP = 10f
        const val PEEK = 10f

        /** Until a card sent away has faded and can be dropped. */
        private const val LEAVING = 450L
        private const val READING = 20_000L

        /** A swipe this far, or one that would have gone this far, sends it. */
        private const val SWIPE = 45f
        private const val FLICK = 120f
    }
}
