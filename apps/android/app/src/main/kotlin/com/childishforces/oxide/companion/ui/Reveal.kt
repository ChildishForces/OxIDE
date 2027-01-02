// A streaming reply's new text fades in a moment after the text before it, a
// word at a time (the iOS app's glyphs also sharpen from a blur, which
// Android's text can't be drawn with cheaply). Only the drawing changes: the
// text is laid out once, and once all of it has settled it's plain text.

package com.childishforces.oxide.companion.ui

import android.os.SystemClock
import android.provider.Settings
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import com.childishforces.oxide.companion.model.StreamArrival

private const val DURATION = 400L

/** How long after the one before it each character starts, and at most. */
private const val STAGGER = 12L
private const val STAGGER_CAP = 200L

/** When text that arrived at [time] has settled. */
private fun settled(time: Long) = time + DURATION + STAGGER_CAP

/** How much of something that started at [from] shows at [now]: easing out. */
private fun shown(now: Long, from: Long): Float {
    val t = ((now - from).toFloat() / DURATION).coerceIn(0f, 1f)
    return 1 - (1 - t) * (1 - t) * (1 - t)
}

/** The user removed animations in the system's settings. */
@Composable
fun isStill(): Boolean {
    val context = LocalContext.current
    return remember(context) {
        Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }
}

/**
 * The time, each frame until [end], then null: a transcript that has settled
 * costs nothing.
 */
@Composable
private fun clockUntil(end: Long): Long? {
    val still = isStill()
    var now by remember { mutableLongStateOf(SystemClock.uptimeMillis()) }
    var over by remember(end) { mutableStateOf(still || end <= SystemClock.uptimeMillis()) }
    LaunchedEffect(end) {
        while (!over) {
            withFrameMillis { now = SystemClock.uptimeMillis() }
            if (now >= end) over = true
        }
    }
    return if (over) null else now
}

@Composable
fun RevealText(
    text: AnnotatedString, arrivals: List<StreamArrival>?, style: TextStyle, color: Color,
    modifier: Modifier = Modifier, softWrap: Boolean = true,
) {
    val end = settled(arrivals?.maxOfOrNull { it.time } ?: 0)
    // Read only where it's drawn.
    val time = remember { mutableLongStateOf(0) }
    val running = clock(end, time)
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    val drawn = if (!running || arrivals == null) modifier else modifier
        .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
        .drawWithContent {
            drawContent()
            layout?.takeIf { it.layoutInput.text == text }?.let { l ->
                unsettled(text.text, arrivals, time.longValue) { from, to, alpha -> fade(l, from, to, alpha) }
            }
        }
    Text(
        text, drawn, style = style, color = color, softWrap = softWrap,
        inlineContent = emptyMap<String, InlineTextContent>(), onTextLayout = { layout = it })
}

@Composable
private fun clock(end: Long, time: androidx.compose.runtime.MutableLongState): Boolean {
    val still = isStill()
    var over by remember(end) { mutableStateOf(still || end <= SystemClock.uptimeMillis()) }
    if (!over) time.longValue = SystemClock.uptimeMillis()
    LaunchedEffect(end) {
        while (!over) {
            withFrameMillis { time.longValue = SystemClock.uptimeMillis() }
            if (time.longValue >= end) over = true
        }
    }
    return !over
}

/** The words still arriving at [now], and how much of each shows. */
internal fun unsettled(
    text: String, arrivals: List<StreamArrival>, now: Long, each: (from: Int, to: Int, alpha: Float) -> Unit,
) {
    var from = 0
    for (a in arrivals) {
        val to = minOf(a.end, text.length)
        if (settled(a.time) > now) {
            var at = from
            while (at < to) {
                var next = at
                while (next < to && text[next].isWhitespace()) next++
                while (next < to && !text[next].isWhitespace()) next++
                val alpha = shown(now, a.time + minOf((at - from) * STAGGER, STAGGER_CAP))
                if (alpha < 1f) each(at, next, alpha)
                at = next
            }
        }
        from = maxOf(from, to)
    }
}

/** Leaves [alpha] of the text from [from] to [to], which may wrap. */
private fun androidx.compose.ui.graphics.drawscope.DrawScope.fade(
    layout: TextLayoutResult, from: Int, to: Int, alpha: Float,
) {
    val last = layout.getLineForOffset(maxOf(from, to - 1))
    for (line in layout.getLineForOffset(from)..last) {
        val a = maxOf(from, layout.getLineStart(line))
        val b = minOf(to, layout.getLineEnd(line, visibleEnd = true))
        if (a >= b) continue
        val first = layout.getBoundingBox(a)
        val end = layout.getBoundingBox(b - 1)
        val left = minOf(first.left, end.left)
        drawRect(
            Color.Black.copy(alpha = alpha),
            Offset(left, layout.getLineTop(line)),
            Size(maxOf(first.right, end.right) - left, layout.getLineBottom(line) - layout.getLineTop(line)),
            blendMode = BlendMode.DstIn)
    }
}

/** A block that can't be cut by words (a table): revealed whole. */
@Composable
fun Modifier.revealed(time: Long?): Modifier {
    val now = clockUntil(settled(time ?: 0)) ?: return this
    return graphicsLayer { alpha = shown(now, time ?: 0) }
}
