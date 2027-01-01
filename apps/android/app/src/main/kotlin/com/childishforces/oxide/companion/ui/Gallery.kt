// A session's pictures and videos over the whole screen: opened from a
// message's tile, out of which the picture grows, and back into which the one
// shown shrinks as the gallery closes (Close, Back, or swiping it down).
// Swiping sideways goes through every picture and video in the session's
// messages, oldest first; a pinch or a double tap zooms a picture, a video
// plays (`Video.kt`), a tap hides the controls.

package com.childishforces.oxide.companion.ui

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.EntryMedia
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.Thumbnail
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.abs
import kotlinx.coroutines.launch

/** What the chat under the gallery knows of it. */
object GalleryMotion {
    /** The picture shown: its message scrolls into view. */
    var current by mutableStateOf<ULong?>(null)
        internal set

    /** The one between its tile and the gallery: its tile is empty. */
    var away by mutableStateOf<ULong?>(null)
        internal set
}

@Composable
fun Gallery(items: List<EntryMedia>, opening: EntryMedia, session: SessionRef, app: AppModel) {
    // Always dark, as what it shows is best seen.
    CompanionTheme(dark = true) { GalleryContent(items, opening, session, app) }
}

@Composable
private fun GalleryContent(items: List<EntryMedia>, opening: EntryMedia, session: SessionRef, app: AppModel) {
    val pager = rememberPagerState(items.indexOfFirst { it.id == opening.id }.coerceAtLeast(0)) { items.size }
    val current = items[pager.settledPage.coerceIn(items.indices)]
    val scope = rememberCoroutineScope()
    var chrome by remember { mutableStateOf(true) }
    val zoom = remember { mutableMapOf<ULong, ZoomState>() }
    // From the tile (0) to the whole screen (1).
    val grown = remember { Animatable(0f) }
    var moving by remember { mutableStateOf(true) }
    var closing by remember { mutableStateOf(false) }
    var tile by remember { mutableStateOf(MediaTiles.of(opening.id)) }
    var room by remember { mutableStateOf(Size.Zero) }
    // How far it has been pulled down, and back is swiped.
    val pulled = remember { Animatable(0f) }
    var backing by remember { mutableFloatStateOf(0f) }
    val motion = MaterialTheme.motionScheme

    LaunchedEffect(Unit) {
        GalleryMotion.away = opening.id
        grown.animateTo(1f, motion.slowEffectsSpec())
        moving = false
        GalleryMotion.away = null
    }
    LaunchedEffect(current.id) { GalleryMotion.current = current.id }
    LaunchedEffect(pager.currentPage) {
        items.forEachIndexed { i, m -> if (i != pager.currentPage) zoom[m.id]?.reset() }
    }
    DisposableEffect(Unit) {
        onDispose {
            GalleryMotion.current = null
            GalleryMotion.away = null
        }
    }
    val close = {
        if (!closing) {
            closing = true
            scope.launch {
                tile = MediaTiles.of(current.id)
                zoom[current.id]?.reset()
                GalleryMotion.away = current.id
                moving = true
                // From where the finger left it, into the tile.
                launch { pulled.animateTo(0f, motion.defaultEffectsSpec()) }
                grown.animateTo(0f, motion.defaultEffectsSpec())
                app.viewedMedia = null
            }
        }
    }
    PredictiveBackHandler { events ->
        try {
            events.collect { backing = it.progress }
            close()
        } catch (e: CancellationException) {
            backing = 0f
            throw e
        }
    }
    HideBars(!chrome)

    val image = (app.thumbnails[current.id] as? Thumbnail.Image)?.image
    val showing = grown.value * (1 - (abs(pulled.value) / 1200).coerceIn(0f, 0.6f))
    Box(
        Modifier.fillMaxSize().onSizeChanged { room = it.toSize() }.semantics { paneTitle = "Pictures" }
            .drawBehind { drawRect(Color.Black, alpha = showing) }
    ) {
        val pull = Modifier.graphicsLayer {
            translationY = pulled.value
            val s = 1 - (abs(pulled.value) / 4000).coerceIn(0f, 0.25f) - backing * 0.1f
            scaleX = s
            scaleY = s
        }
        if (moving && image != null && room != Size.Zero) {
            // Between its tile, where it's cropped and rounded, and its place
            // fitted in the screen.
            val p = grown.value
            val whole = fitted(Size(image.width.toFloat(), image.height.toFloat()), room)
            val from = tile ?: whole
            val corner = 20.dp
            Box(Modifier.fillMaxSize().then(pull).graphicsLayer { alpha = if (tile == null) p else 1f }.drawBehind {
                val at = lerp(from, whole, p)
                val radius = corner.toPx() * (1 - p)
                val path = Path().apply {
                    addRoundRect(RoundRect(at, androidx.compose.ui.geometry.CornerRadius(radius)))
                }
                clipPath(path) {
                    // Covering its box, as the tile crops it.
                    val k = maxOf(at.width / image.width, at.height / image.height)
                    val w = image.width * k
                    val h = image.height * k
                    drawImage(
                        image, dstOffset = IntOffset((at.center.x - w / 2).toInt(), (at.center.y - h / 2).toInt()),
                        dstSize = IntSize(w.toInt(), h.toInt()), filterQuality = FilterQuality.Medium)
                }
            })
        } else {
            HorizontalPager(
                pager,
                Modifier.fillMaxSize().graphicsLayer { alpha = if (moving) grown.value else 1f }.then(pull)
                    .pointerInput(current.id) {
                        val speed = VelocityTracker()
                        detectVerticalDragGestures(
                            onDragStart = { speed.resetTracking() },
                            onDragEnd = {
                                val fast = speed.calculateVelocity().y
                                if (pulled.value > 120.dp.toPx() || fast > 1200.dp.toPx()) close()
                                else scope.launch { pulled.animateTo(0f, motion.defaultSpatialSpec()) }
                            },
                            onDragCancel = { scope.launch { pulled.animateTo(0f) } },
                        ) { change, by ->
                            speed.addPosition(change.uptimeMillis, change.position)
                            change.consume()
                            if (!closing) scope.launch { pulled.snapTo(maxOf(0f, pulled.value + by)) }
                        }
                    },
                pageSpacing = 20.dp, key = { items[it].id.toLong() },
            ) { i ->
                val media = items[i]
                if (media.video) {
                    GalleryVideo(media, session, app, current.id == media.id, chrome) { chrome = !chrome }
                } else {
                    GalleryPicture(media, session, app, zoom.getOrPut(media.id) { ZoomState() }) { chrome = !chrome }
                }
            }
        }
        AnimatedVisibility(
            chrome && !closing && grown.value > 0.6f, Modifier.align(Alignment.TopCenter), enter = fadeIn(tween(200)),
            exit = fadeOut(tween(200)),
        ) { Chrome(current, items, close) }
    }
}

/** The system's bars leave with the gallery's own controls. */
@Composable
private fun HideBars(hide: Boolean) {
    val view = LocalView.current
    val window = androidx.activity.compose.LocalActivity.current?.window ?: return
    val bars = remember(window) { WindowCompat.getInsetsController(window, view) }
    DisposableEffect(bars) {
        val light = bars.isAppearanceLightStatusBars to bars.isAppearanceLightNavigationBars
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars.isAppearanceLightStatusBars = false
        bars.isAppearanceLightNavigationBars = false
        onDispose {
            bars.show(WindowInsetsCompat.Type.systemBars())
            bars.isAppearanceLightStatusBars = light.first
            bars.isAppearanceLightNavigationBars = light.second
        }
    }
    LaunchedEffect(hide) {
        if (hide) bars.hide(WindowInsetsCompat.Type.systemBars()) else bars.show(WindowInsetsCompat.Type.systemBars())
    }
}

@Composable
private fun Chrome(item: EntryMedia, items: List<EntryMedia>, close: () -> Unit) {
    val scrim = Oxide.colors.popup.copy(alpha = 0.85f)
    Box(
        Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing).padding(horizontal = 12.dp, vertical = 8.dp),
        Alignment.Center,
    ) {
        Surface(Modifier.align(Alignment.CenterStart).size(48.dp), CircleShape, scrim) {
            ToolButton("Close", close) { OxideIcon(R.drawable.ic_close_small, 22.dp) }
        }
        Surface(Modifier.padding(horizontal = 60.dp), RoundedCornerShape(24.dp), scrim) {
            Column(
                Modifier.padding(horizontal = 18.dp, vertical = 5.dp).semantics(mergeDescendants = true) {},
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    item.name, style = Oxide.smallMedium, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                if (items.size > 1) {
                    Text(
                        "${items.indexOf(item) + 1} of ${items.size}", style = Oxide.caption,
                        color = Oxide.colors.textSecondary)
                }
            }
        }
    }
}

/** A picture of [size] fitted in [room], centered. */
internal fun fitted(size: Size, room: Size): Rect {
    if (size.width <= 0 || size.height <= 0) return Rect(0f, 0f, room.width, room.height)
    val k = minOf(room.width / size.width, room.height / size.height)
    val w = size.width * k
    val h = size.height * k
    val x = (room.width - w) / 2
    val y = (room.height - h) / 2
    return Rect(x, y, x + w, y + h)
}

/** One page: the picture, zoomable, or why it isn't there. */
@Composable
private fun GalleryPicture(media: EntryMedia, session: SessionRef, app: AppModel, zoom: ZoomState, tapped: () -> Unit) {
    val live = app.isLive(session)
    LaunchedEffect(media.id, live) { app.loadThumbnail(media.id, session) }
    val held = app.thumbnails[media.id]
    if (held is Thumbnail.Image) {
        ZoomableImage(held.image, "Picture ${media.name}", state = zoom, tapped = tapped)
        return
    }
    Box(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { tapped() } }, Alignment.Center) {
        if (held == null && live) Spinner(36.dp) else Note("The picture is no longer here.", Modifier.padding(24.dp))
    }
}
