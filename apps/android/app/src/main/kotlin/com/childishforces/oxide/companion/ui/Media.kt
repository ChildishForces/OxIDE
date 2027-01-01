// The pictures and videos in a message (the desktop's `MediaStrip`): files on
// the Mac, which sends a picture of each, shrunk, when a message with it is
// shown. Alone, one keeps its shape; several are square tiles, three to a
// row, against the edge of the side they're on. Their heights are known
// before the pictures come, so the transcript doesn't move as they do. A tap
// opens it in the session's gallery (`Gallery.kt`), where a video plays.

package com.childishforces.oxide.companion.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.EntryMedia
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.Thumbnail

private const val PER_ROW = 3

@Composable
fun MessageMedia(media: List<EntryMedia>, session: SessionRef, app: AppModel, side: Alignment.Horizontal) {
    if (media.size == 1) return MediaTile(media[0], session, app, alone = true)
    Column(verticalArrangement = Arrangement.spacedBy(6.dp), horizontalAlignment = side) {
        for (row in media.chunked(PER_ROW)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                row.forEach { MediaTile(it, session, app, alone = false) }
            }
        }
    }
}

/**
 * The tiles on screen, which the gallery grows out of and shrinks back into. A
 * picture may be in several messages, a tile in each.
 */
object MediaTiles {
    class Tile(val id: ULong) {
        var at: LayoutCoordinates? = null

        /** All of it, and what of it is in sight. */
        val whole: Rect? get() = at?.takeIf { it.isAttached }?.let { Rect(it.positionInRoot(), it.size.toSize()) }
        val seen: Rect? get() = at?.takeIf { it.isAttached }?.boundsInRoot()?.takeIf { !it.isEmpty }
    }

    private val tiles = mutableSetOf<Tile>()
    private var tapped: Tile? = null

    fun add(tile: Tile) {
        tiles += tile
    }

    fun remove(tile: Tile) {
        tiles -= tile
        if (tapped == tile) tapped = null
    }

    fun tap(tile: Tile) {
        tapped = tile
    }

    /** The tile in sight of [id]: the one tapped, else the latest message's. */
    fun of(id: ULong): Rect? {
        val seen = tiles.filter { it.id == id && it.seen != null }
        return (seen.firstOrNull { it == tapped } ?: seen.maxByOrNull { it.seen?.top ?: 0f })?.whole
    }
}

/**
 * One of them: its picture, or its name until that's here (or if the Mac has
 * none to show).
 */
@Composable
private fun MediaTile(media: EntryMedia, session: SessionRef, app: AppModel, alone: Boolean) {
    val live = app.isLive(session)
    // Asked for again once there's a connection to ask on.
    LaunchedEffect(media.id, live) { app.loadThumbnail(media.id, session) }
    val label = "${if (media.video) "Video" else "Picture"} ${media.name}"
    val held = app.thumbnails[media.id]
    if (held is Thumbnail.Image) {
        val tile = remember(media.id) { MediaTiles.Tile(media.id) }
        DisposableEffect(tile) {
            MediaTiles.add(tile)
            onDispose { MediaTiles.remove(tile) }
        }
        Box(
            Modifier.size(sizeOf(held.image, alone)).onGloballyPositioned { tile.at = it }
                // Its place is empty while the gallery has it.
                .alpha(if (GalleryMotion.away == media.id) 0f else 1f)
                .clip(OxideShape.picture)
                .clickable(onClickLabel = if (media.video) "Play it" else "Show it larger") {
                    MediaTiles.tap(tile)
                    app.viewedMedia = media
                }
                .semantics { contentDescription = label },
            Alignment.Center,
        ) {
            Image(
                held.image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop,
                filterQuality = FilterQuality.Medium)
            if (media.video) PlayBadge(40.dp)
        }
    } else {
        Column(
            Modifier.size(sizeOf(null, alone)).background(Oxide.colors.fill, OxideShape.picture).padding(8.dp)
                .clearAndSetSemantics { contentDescription = label },
            Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
        ) {
            if (held == null && live) Spinner()
            else Sign(if (media.video) R.drawable.sym_video else R.drawable.sym_picture, 20.dp, tint = Oxide.colors.textSecondary)
            Text(
                media.name, style = Oxide.caption, color = Oxide.colors.textSecondary, maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis)
        }
    }
}

@Composable
fun PlayBadge(size: Dp, modifier: Modifier = Modifier) {
    Box(modifier.size(size).background(Color.Black.copy(alpha = 0.5f), CircleShape), Alignment.Center) {
        Sign(R.drawable.sym_play, size / 2, tint = Color.White)
    }
}

/**
 * A tile's size: one alone is always as tall, and as wide as its shape makes
 * it.
 */
private fun sizeOf(picture: ImageBitmap?, alone: Boolean): DpSize {
    if (!alone) return DpSize(84.dp, 84.dp)
    val height = 160.dp
    if (picture == null || picture.height == 0) return DpSize(200.dp, height)
    return DpSize((height * (picture.width.toFloat() / picture.height)).coerceIn(64.dp, 264.dp), height)
}
