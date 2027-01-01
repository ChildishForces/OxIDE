// How what asks for an answer comes and goes: it closes up, and what's under it
// follows its edge, so nothing jumps or slides over what is still fading.

package com.childishforces.oxide.companion.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateSetOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.core.Ask
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/** An edge that moves what's under it: no bounce, which would shake all of it. */
private const val STIFFNESS = 500f

/** An answer that takes longer than this says it's being sent. */
private const val SLOW = 300L

/** The asks to show: those there are ([open]), and those closing. */
class Asks internal constructor(
    val shown: List<Ask>, private val open: Set<String>, private val finished: MutableSet<String>,
) {
    /** One is closing: what's under it must follow it, with no motion of its own. */
    val moving: Boolean get() = shown.any(::closes)

    fun closes(ask: Ask): Boolean = ask.id !in open

    fun closed(ask: Ask) {
        finished += ask.id
    }
}

/** [now], and those gone from it until they've closed; [key]: whose they are. */
@Composable
fun rememberAsks(now: List<Ask>, key: Any?): Asks {
    val finished = remember(key) { mutableStateSetOf<String>() }
    val before = remember(key) { arrayOf(emptyList<Ask>()) }
    val shown = withClosing(before[0], now, finished) { it.id }
    SideEffect { before[0] = shown }
    return Asks(shown, now.mapTo(mutableSetOf()) { it.id }, finished)
}

/** [now] with those of [before] that are gone but not [finished], in their places. */
internal fun <T> withClosing(before: List<T>, now: List<T>, finished: Set<String>, id: (T) -> String): List<T> {
    val there = now.mapTo(mutableSetOf(), id)
    val all = now.toMutableList()
    before.forEachIndexed { i, one ->
        if (id(one) !in there && id(one) !in finished) all.add(minOf(i, all.size), one)
    }
    return all
}

/**
 * A card that closes up when it's [closing], its [above] and [below] gaps with
 * it, then calls [closed]. [opens]: it opens the same way as it appears.
 */
@Composable
fun ClosingCard(
    closing: Boolean, closed: () -> Unit, modifier: Modifier = Modifier, above: Dp = 0.dp, below: Dp = 0.dp,
    opens: Boolean = false, content: @Composable () -> Unit,
) {
    val open = remember { Animatable(if (opens) 0f else 1f) }
    val done by rememberUpdatedState(closed)
    LaunchedEffect(closing) {
        open.animateTo(if (closing) 0f else 1f, spring(stiffness = STIFFNESS))
        if (closing) done()
    }
    Box(
        modifier
            .layout { card, constraints ->
                val p = card.measure(constraints)
                val part = open.value.coerceIn(0f, 1f)
                val top = (above.toPx() * part).roundToInt()
                layout(p.width, top + p.height + (below.toPx() * part).roundToInt()) { p.placeRelative(0, top) }
            }
            .graphicsLayer {
                alpha = ((open.value - 0.3f) / 0.7f).coerceIn(0f, 1f)
                // Its corners stay round as its edge comes up.
                shape = OxideShape.card
                clip = open.value < 1f
            }
            .layout { card, constraints ->
                val p = card.measure(constraints)
                layout(p.width, (p.height * open.value.coerceIn(0f, 1f)).roundToInt()) { p.placeRelative(0, 0) }
            }
            .then(if (closing) Modifier.clearAndSetSemantics {} else Modifier)
    ) { content() }
}

/** A [card] that asks, until it's [answered]: then it closes into its [note]. */
@Composable
fun Answerable(
    answered: Boolean, follow: suspend () -> Unit, note: @Composable () -> Unit, card: @Composable () -> Unit,
) {
    val was = remember { booleanArrayOf(answered) }
    LaunchedEffect(answered) {
        if (was[0] != answered) {
            was[0] = answered
            follow()
        }
    }
    AnimatedContent(
        answered, Modifier.fillMaxWidth(),
        transitionSpec = {
            fadeIn(tween(200, 120)) togetherWith fadeOut(tween(120)) using
                SizeTransform { _, _ -> spring(stiffness = STIFFNESS, visibilityThreshold = IntSize(1, 1)) }
        },
        contentAlignment = Alignment.TopStart, label = "answer",
    ) { Box(Modifier.fillMaxWidth()) { if (it) note() else card() } }
}

/**
 * Whether what's being sent is taking long enough to say so. Most answers are
 * there in a few frames, in which "Sending…" would only flicker. Once
 * [closing], it stays as it was.
 */
@Composable
fun rememberSlow(sending: Boolean, closing: Boolean = false): Boolean {
    var slow by remember { mutableStateOf(false) }
    LaunchedEffect(sending, closing) {
        if (closing) return@LaunchedEffect
        // Sent, its card is still there for a moment.
        delay(SLOW)
        slow = sending
    }
    return slow
}

/** Buttons, or "Sending…" in their place and as tall, so nothing under them moves. */
@Composable
fun Answers(slow: Boolean, modifier: Modifier = Modifier, buttons: @Composable () -> Unit) {
    val shown by animateFloatAsState(if (slow) 0f else 1f, tween(150), label = "buttons")
    Box(modifier, contentAlignment = Alignment.CenterStart) {
        Box(
            Modifier.graphicsLayer { alpha = shown }.then(if (slow) Modifier.clearAndSetSemantics {} else Modifier)
        ) { buttons() }
        if (shown < 1f) Sending(Modifier.graphicsLayer { alpha = 1 - shown })
    }
}
