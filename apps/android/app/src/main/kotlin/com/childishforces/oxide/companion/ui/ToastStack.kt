// The toasts as they're drawn: cards that drop in at the top of the screen as
// Android's own notifications do, stacked as the desktop's are (D-1086). The
// newest is in front; each behind shows its bottom edge, a little narrower. A
// tap opens several out into a column; a swipe up or to a side sends one
// away.

package com.childishforces.oxide.companion.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.AnimationVector1D
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.dismiss
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.model.Toast
import com.childishforces.oxide.companion.model.Toaster
import kotlinx.coroutines.launch

/** How much smaller each one behind is (the desktop's). */
private const val SHRINK = 0.05f

/** Under a screen's own bar, so its buttons can still be tapped. */
private const val TOP = 68f

/** "+N more"'s height, and the gap over it. */
private const val MORE = 28f
private const val MORE_GAP = 8f

/** The desktop's SPRING_TOAST: stiffness 300, critically damped. */
private val move = spring<Float>(dampingRatio = 1f, stiffness = 300f)

/** Where a card is, in dp. */
internal data class Place(
    val y: Float = 0f, val scale: Float = 1f, val height: Float? = null, val opacity: Float = 1f,
    val content: Float = 1f,
)

internal class Places(val of: Map<Int, Place>, val bottom: Float, val waiting: Int)

/**
 * Each card's place in [room], the stack's bottom, and how many wait their
 * turn unseen. [above]: what's over the stack's space, the status bar.
 */
internal fun places(cards: List<Toaster.Card>, expanded: Boolean, room: Float, above: Float = 0f): Places {
    val of = mutableMapOf<Int, Place>()
    // One not laid out yet moves nothing: the others make room as it sets
    // off.
    val showing = cards.filter { !it.gone && it.height > 0 }
    val front = showing.firstOrNull()?.height ?: 0f
    val shown = if (expanded) fits(showing.map { it.height }, room) else minOf(showing.size, Toaster.VISIBLE)
    var next = 0f
    var last = 0f
    var bottom = 0f
    showing.forEachIndexed { i, card ->
        val seen = i < shown
        if (expanded) {
            if (seen) {
                last = next
                bottom = next + card.height
                next = bottom + Toaster.GAP
            }
            of[card.id] = Place(y = last, height = card.height, opacity = if (seen) 1f else 0f)
        } else {
            val k = minOf(i, Toaster.VISIBLE - 1)
            if (seen) bottom = front + k * Toaster.PEEK
            of[card.id] = Place(
                y = k * Toaster.PEEK, scale = 1 - SHRINK * k, height = front, opacity = if (seen) 1f else 0f,
                content = if (i == 0) 1f else 0f)
        }
    }
    // Those coming start from above the screen, and those going leave that
    // way (a side's swipe carries on instead).
    for (card in cards) {
        if (!card.gone && card.height > 0) continue
        val up = !card.gone || card.drag.x == 0f
        of[card.id] = Place(
            y = if (up) -card.height - TOP - above else card.from, height = card.height.takeIf { it > 0 }, opacity = 0f)
    }
    val waiting = showing.size - shown
    return Places(of, if (waiting > 0) bottom + MORE_GAP + MORE else bottom, waiting)
}

/**
 * How many of [heights] fit opened out in [room]: all, or as many as leave
 * room for "+N more" (at least one).
 */
internal fun fits(heights: List<Float>, room: Float): Int {
    if (heights.sum() + Toaster.GAP * maxOf(heights.size - 1, 0) <= room) return heights.size
    var used = MORE_GAP + MORE - Toaster.GAP
    var n = 0
    for (h in heights) {
        if (n > 0 && used + Toaster.GAP + h > room) break
        used += Toaster.GAP + h
        n += 1
    }
    return n
}

@Composable
fun ToastStack(toaster: Toaster) {
    if (!toaster.isOnScreen || toaster.cards.isEmpty()) return
    // A touch anywhere else closes an opened stack, and still goes where it
    // was meant.
    val outside = if (!toaster.expanded) Modifier else Modifier.pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(false, androidx.compose.ui.input.pointer.PointerEventPass.Final)
            if (!down.isConsumed) toaster.expand(false)
        }
    }
    BoxWithConstraints(
        Modifier.fillMaxSize().then(outside).windowInsetsPadding(WindowInsets.safeDrawing), Alignment.TopCenter,
    ) {
        // Out of sight, its shadow too.
        val above = WindowInsets.safeDrawing.asPaddingValues().calculateTopPadding().value + 16
        val at = places(toaster.cards, toaster.expanded, maxHeight.value - TOP - 16, above)
        Box(Modifier.padding(top = TOP.dp, start = 12.dp, end = 12.dp).widthIn(max = 480.dp).fillMaxWidth()) {
            if (at.waiting > 0) {
                Surface(
                    Modifier.align(Alignment.TopCenter).offset(y = (at.bottom - MORE).dp).requiredHeight(MORE.dp)
                        .clickable { toaster.expand(true) },
                    CircleShape, Oxide.colors.chosen, Oxide.colors.scheme.onSecondaryContainer,
                ) {
                    Box(Modifier.padding(horizontal = 12.dp), Alignment.Center) {
                        Text("+${at.waiting} more", style = Oxide.captionMedium)
                    }
                }
            }
            // The newest is drawn last, in front.
            for (card in toaster.cards.asReversed()) {
                key(card.id) { ToastCard(card, at.of[card.id] ?: Place(), above, toaster) }
            }
        }
    }
}

/** A value of a card's place, moving to where it should be. */
private class Moving(y: Float) {
    val y = Animatable(y)
    val x = Animatable(0f)
    val scale = Animatable(1f)
    val opacity = Animatable(0f)
    val content = Animatable(1f)
    val height = Animatable(0f)
}

@Composable
private fun ToastCard(card: Toaster.Card, place: Place, above: Float, toaster: Toaster) {
    val density = LocalDensity.current.density
    val toast = card.toast
    val at = remember { Moving(-TOP * 3) }
    val up = -card.height - TOP - above
    LaunchedEffect(place, card.drag, toaster.held) {
        suspend fun Animatable<Float, AnimationVector1D>.go(to: Float, now: Boolean = false) =
            if (now) snapTo(to) else animateTo(to, move)
        // It sets off from above its place, once its height is known.
        if (at.height.value == 0f && card.height > 0) {
            at.y.snapTo(up)
            at.height.snapTo(place.height ?: card.height)
            // Solid all the way: nothing shows through it as it comes and goes.
            at.opacity.snapTo(place.opacity)
        }
        val dragged = toaster.held && card.drag != Offset.Zero
        launch { at.y.go(place.y + card.drag.y, dragged) }
        launch { at.x.go(card.drag.x, dragged) }
        launch { at.scale.go(place.scale) }
        launch { at.content.go(place.content) }
        // One that leaves upward is out of sight by the end; aside, it fades.
        if (!card.gone || card.drag.x != 0f) {
            launch { at.opacity.animateTo(place.opacity, if (card.gone) tween(250) else move) }
        }
        if (place.height != null) launch { at.height.go(place.height) }
    }
    val tap = {
        // Several: opens them out. Else does what it offers.
        if (!toaster.expanded && toaster.showing.size > 1) toaster.expand(true)
        else if (toast.action != null) toaster.act(card.id)
    }
    val tapped by rememberUpdatedState(tap)
    val shape = OxideShape.card
    val height = at.height.value
    Surface(
        Modifier.fillMaxWidth()
            .graphicsLayer {
                translationX = at.x.value * density
                translationY = at.y.value * density
                scaleX = at.scale.value
                scaleY = at.scale.value
                transformOrigin = TransformOrigin(0.5f, 1f)
                alpha = at.opacity.value
            }
            .then(if (height > 0) Modifier.requiredHeight(height.dp) else Modifier)
            .then(if (card.gone || place.opacity == 0f) Modifier else Modifier.toastTouches(card.id, toaster) { tapped() })
            .semantics(mergeDescendants = true) {
                // Those behind are read once the stack is opened out.
                if (card.gone || place.content < 1) hideFromAccessibility()
                liveRegion = LiveRegionMode.Polite
                val send = {
                    toaster.dismiss(card.id)
                    true
                }
                dismiss(action = send)
                customActions = listOf(CustomAccessibilityAction("Dismiss", send))
            },
        // Solid, so one never shows through another.
        shape, Oxide.colors.popup, Oxide.colors.text, shadowElevation = 6.dp,
    ) {
        Row(
            Modifier.wrapContentHeight(Alignment.Top, unbounded = true)
                .onSizeChanged { toaster.measured(card.id, it.height / density) }
                .alpha(at.content.value).padding(start = 16.dp, end = 12.dp, top = 14.dp, bottom = 14.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Row(Modifier.weight(1f), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                ToastSign(toast)
                Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(toast.title, style = Oxide.smallBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    if (toast.body.isNotEmpty()) {
                        Text(
                            toast.body, style = Oxide.small, color = Oxide.colors.textSecondary, maxLines = 3,
                            overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            if (toast.action != null) {
                CardButton(toast.action.title) { toaster.act(card.id) }
            }
        }
    }
}

/** What a toast is about, on a shape that goes with it. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ToastSign(toast: Toast) {
    val s = Oxide.colors.scheme
    val (shape, color, on) = when (toast.level) {
        Toast.Level.Attention -> Triple(MaterialShapes.SoftBurst, s.tertiaryContainer, s.onTertiaryContainer)
        Toast.Level.Error -> Triple(MaterialShapes.Cookie4Sided, s.errorContainer, s.onErrorContainer)
        Toast.Level.Done -> Triple(MaterialShapes.Cookie9Sided, s.primaryContainer, s.onPrimaryContainer)
        else -> Triple(MaterialShapes.Circle, s.secondaryContainer, s.onSecondaryContainer)
    }
    ShapedSign(shape, 40.dp, color) {
        CompositionLocalProvider(LocalContentColor provides on) {
            when {
                toast.agent != null -> AgentLogo(toast.agent, 20.dp)
                toast.document -> Sign(R.drawable.sym_read, 20.dp)
                toast.level == Toast.Level.Done -> Sign(R.drawable.sym_check, 22.dp)
                toast.level == Toast.Level.Error -> Sign(R.drawable.sym_error, 22.dp)
                else -> Sign(R.drawable.sym_info, 22.dp)
            }
        }
    }
}

/** A tap, and a finger that moves it: lengths are told in dp. */
@Composable
private fun Modifier.toastTouches(id: Int, toaster: Toaster, tap: () -> Unit): Modifier = this
    .pointerInput(id) { detectTapGestures { tap() } }
    .pointerInput(id) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val speed = VelocityTracker()
            var moved = Offset.Zero
            var dragging = false
            while (true) {
                val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id }
                if (change == null || (change.isConsumed && !dragging)) break
                moved += change.positionChange()
                // Its own place moves under the finger.
                speed.addPosition(change.uptimeMillis, moved)
                val at = moved / density
                if (change.changedToUp()) {
                    if (dragging) {
                        change.consume()
                        val v = speed.calculateVelocity()
                        toaster.drop(id, at, at + Offset(v.x, v.y) / density * GLIDE)
                        dragging = false
                    }
                    break
                }
                if (!dragging && moved.getDistance() > viewConfiguration.touchSlop) dragging = true
                if (dragging) {
                    change.consume()
                    toaster.drag(id, at)
                }
            }
            if (dragging) toaster.cancelDrag()
        }
    }

/** How long a finger's speed carries on, in seconds: about as iOS has it. */
private const val GLIDE = 0.2f
