// A picture that fits its room, and zooms with a pinch or a double tap.

package com.childishforces.oxide.companion.ui

import androidx.compose.animation.core.animate
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import kotlin.math.abs
import kotlinx.coroutines.launch

class ZoomState {
    var scale by mutableFloatStateOf(1f)
        private set

    /** How far the picture's middle is from its room's. */
    var offset by mutableStateOf(Offset.Zero)
        private set
    internal var room = Size.Zero
    internal var picture = Size.Zero
    val zoomed: Boolean get() = scale > 1.01f

    /** To at least a pixel for each of its own. */
    private val most: Float
        get() {
            val fit = fit()
            return if (fit <= 0f) 4f else maxOf(4f, 1 / fit)
        }

    private fun fit() =
        if (picture.width <= 0 || picture.height <= 0) 0f
        else minOf(room.width / picture.width, room.height / picture.height)

    private fun kept(offset: Offset, scale: Float): Offset {
        val x = maxOf(0f, (picture.width * fit() * scale - room.width) / 2)
        val y = maxOf(0f, (picture.height * fit() * scale - room.height) / 2)
        return Offset(offset.x.coerceIn(-x, x), offset.y.coerceIn(-y, y))
    }

    /** Scales to [to] about [at], and moves by [pan]; whether it moved. */
    internal fun change(to: Float, at: Offset, pan: Offset): Boolean {
        val next = to.coerceIn(1f, most)
        val from = at - Offset(room.width / 2, room.height / 2)
        val moved = kept(from - (from - offset) * (next / scale) + pan, next)
        val did = abs(moved.x - offset.x) > 0.5f || abs(moved.y - offset.y) > 0.5f || next != scale
        scale = next
        offset = moved
        return did
    }

    suspend fun animateTo(to: Float, at: Offset) = animate(scale, to) { s, _ -> change(s, at, Offset.Zero) }

    fun reset() {
        scale = 1f
        offset = Offset.Zero
    }
}

@Composable
fun ZoomableImage(
    image: ImageBitmap, label: String, modifier: Modifier = Modifier, state: ZoomState = remember { ZoomState() },
    margin: Dp = 0.dp, tapped: () -> Unit = {},
) {
    val scope = rememberCoroutineScope()
    val tap by rememberUpdatedState(tapped)
    // The zoom stays when the next picture has the same size.
    val size = Size(image.width.toFloat(), image.height.toFloat())
    LaunchedEffect(size) {
        if (state.picture != size) state.reset()
        state.picture = size
    }
    Box(
        modifier.fillMaxSize().clipToBounds().padding(margin)
            .onSizeChanged { state.room = it.toSize() }
            .pointerInput(state) {
                detectTapGestures(
                    onTap = { tap() },
                    onDoubleTap = { at ->
                        scope.launch { state.animateTo(if (state.zoomed) 1f else 2.5f, at) }
                    })
            }
            .pointerInput(state) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    do {
                        val event = awaitPointerEvent()
                        val fingers = event.changes.count { it.pressed }
                        if (fingers > 1 || state.zoomed) {
                            val pan = event.calculatePan()
                            val did = state.change(
                                state.scale * event.calculateZoom(), event.calculateCentroid(useCurrent = false)
                                    .takeIf { it != Offset.Unspecified } ?: Offset.Zero, pan)
                            // At its edge, a finger goes on to the next one.
                            if (did || fingers > 1 || abs(pan.y) > abs(pan.x)) {
                                event.changes.forEach { if (it.positionChanged()) it.consume() }
                            }
                        }
                    } while (event.changes.any { it.pressed })
                }
            },
        Alignment.Center,
    ) {
        Image(
            image, label,
            Modifier.fillMaxSize().graphicsLayer {
                scaleX = state.scale
                scaleY = state.scale
                translationX = state.offset.x
                translationY = state.offset.y
            },
            contentScale = ContentScale.Fit, filterQuality = FilterQuality.Medium)
    }
}
