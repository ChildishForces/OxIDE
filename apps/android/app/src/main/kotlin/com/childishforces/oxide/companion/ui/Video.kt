// A video in the gallery: its frame until it plays, then the video, with its
// controls while the gallery's show. ExoPlayer reads it from the Mac through
// `VideoLoader`.

package com.childishforces.oxide.companion.ui

import android.net.Uri
import android.view.TextureView
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.BaseDataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.SeekParameters
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.EntryMedia
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.Thumbnail
import com.childishforces.oxide.companion.model.VideoLoader
import com.childishforces.oxide.companion.model.clock
import kotlinx.coroutines.delay

/** A video's bytes for the player, as [VideoLoader] gets them. */
@UnstableApi
private class LoaderSource(private val loader: VideoLoader) : BaseDataSource(true) {
    private var uri: Uri? = null
    private var at = 0L
    private var left = 0L

    override fun open(spec: DataSpec): Long {
        transferInitializing(spec)
        val length = loader.length()
        uri = spec.uri
        at = spec.position
        if (at > length) {
            throw androidx.media3.datasource.DataSourceException(
                PlaybackException.ERROR_CODE_IO_READ_POSITION_OUT_OF_RANGE)
        }
        left = length - at
        if (spec.length != C.LENGTH_UNSET.toLong()) left = minOf(left, spec.length)
        transferStarted(spec)
        return left
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        if (left <= 0) return C.RESULT_END_OF_INPUT
        val n = loader.read(at, buffer, offset, minOf(left, length.toLong()).toInt())
        if (n < 0) return C.RESULT_END_OF_INPUT
        at += n
        left -= n
        bytesTransferred(n)
        return n
    }

    override fun getUri(): Uri? = uri

    override fun close() {
        if (uri != null) transferEnded()
        uri = null
    }
}

/** A video's player and what its controls show. */
@OptIn(UnstableApi::class)
private class Playback(media: EntryMedia, session: SessionRef, private val app: AppModel, context: android.content.Context) :
    Player.Listener {
    private val loader = VideoLoader(media, session, app, app.mac?.id.orEmpty())
    val player: ExoPlayer = ExoPlayer.Builder(context)
        .setAudioAttributes(
            AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
        .setHandleAudioBecomingNoisy(true)
        .build()
    var time by mutableLongStateOf(0)
    var duration by mutableLongStateOf(0)
    var playing by mutableStateOf(false)

    /** Waiting for more of it to come. */
    var waiting by mutableStateOf(false)
    var failed by mutableStateOf<String?>(null)

    /** A frame of it has been drawn: the poster can go. */
    var shown by mutableStateOf(false)
    var shape by mutableFloatStateOf(0f)

    init {
        app.play(loader)
        player.addListener(this)
        player.setMediaSource(
            ProgressiveMediaSource.Factory { LoaderSource(loader) }
                .createMediaSource(MediaItem.fromUri(Uri.fromParts("oxide-media", "${media.id}/${media.name}", null))))
        player.prepare()
    }

    override fun onEvents(player: Player, events: Player.Events) {
        duration = player.duration.takeIf { it != C.TIME_UNSET } ?: 0
        playing = player.playWhenReady && player.playbackState != Player.STATE_ENDED
        waiting = playing && player.playbackState == Player.STATE_BUFFERING
    }

    override fun onPlaybackStateChanged(state: Int) {
        if (state != Player.STATE_ENDED) return
        // From the start again on the next play.
        player.pause()
        player.seekTo(0)
        time = 0
    }

    override fun onRenderedFirstFrame() {
        shown = true
    }

    override fun onVideoSizeChanged(size: VideoSize) {
        if (size.height > 0) shape = size.width * size.pixelWidthHeightRatio / size.height
    }

    override fun onPlayerError(error: PlaybackException) {
        val why = generateSequence(error.cause) { it.cause }.filterIsInstance<java.io.IOException>().lastOrNull()
        failed = why?.message ?: "The video can't be played."
    }

    fun toggle() = if (playing) player.pause() else player.play()

    /** Seeks as the slider moves ([done]: it was let go). */
    fun seek(to: Long, done: Boolean) {
        time = to
        player.setSeekParameters(if (done) SeekParameters.EXACT else SeekParameters.CLOSEST_SYNC)
        player.seekTo(to)
    }

    /** Stops it and lets go of its bytes: the page is gone. */
    fun stop() {
        loader.stop()
        app.stopPlaying(loader)
        player.release()
    }
}

@Composable
fun GalleryVideo(
    media: EntryMedia, session: SessionRef, app: AppModel, current: Boolean, chrome: Boolean, tapped: () -> Unit,
) {
    val context = LocalContext.current.applicationContext
    val playback = remember(media.id) { Playback(media, session, app, context) }
    DisposableEffect(playback) { onDispose { playback.stop() } }
    // Turned to: it plays; turned away from: it stops.
    LaunchedEffect(current) { if (current) playback.player.play() else playback.player.pause() }
    // Not while the app is away.
    LifecycleStartEffect(playback) { onStopOrDispose { playback.player.pause() } }
    val live = app.isLive(session)
    LaunchedEffect(media.id, live) { app.loadThumbnail(media.id, session) }
    var scrubbing by remember { mutableStateOf(false) }
    LaunchedEffect(playback.playing, scrubbing) {
        while (playback.playing && !scrubbing) {
            playback.time = playback.player.currentPosition
            delay(250)
        }
    }
    val view = LocalView.current
    DisposableEffect(playback.playing) {
        view.keepScreenOn = playback.playing
        onDispose { view.keepScreenOn = false }
    }
    Box(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { tapped() } }, Alignment.Center) {
        AndroidView(
            { TextureView(it).also(playback.player::setVideoTextureView) },
            (if (playback.shape > 0) Modifier.aspectRatio(playback.shape) else Modifier.fillMaxSize()).semantics {
                contentDescription = "Video ${media.name}"
                onClick(if (playback.playing) "Pause" else "Play") {
                    playback.toggle()
                    true
                }
            })
        val poster = app.thumbnails[media.id]
        if (!playback.shown && poster is Thumbnail.Image) {
            Image(poster.image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        }
        val failed = playback.failed
        when {
            // On a surface of its own: the picture behind may be any color.
            failed != null -> Surface(
                Modifier.padding(24.dp), CircleShape, Oxide.colors.popup, Oxide.colors.text,
            ) { Text(failed, Modifier.padding(20.dp, 12.dp), style = Oxide.small) }
            playback.waiting -> Spinner(44.dp)
            !playback.playing && chrome -> FilledTonalIconButton(
                playback::toggle, Modifier.size(72.dp).semantics { contentDescription = "Play" },
            ) { Sign(R.drawable.sym_play, 36.dp) }
        }
        AnimatedVisibility(
            chrome && failed == null, Modifier.align(Alignment.BottomCenter), enter = fadeIn(), exit = fadeOut(),
        ) { Controls(playback) { scrubbing = it } }
    }
}

/** Play or pause, where it is, the slider and what's left. */
@Composable
private fun Controls(playback: Playback, scrubbing: (Boolean) -> Unit) {
    Surface(
        Modifier.windowInsetsPadding(WindowInsets.safeDrawing).padding(12.dp).widthIn(max = 640.dp),
        CircleShape, Oxide.colors.popup.copy(alpha = 0.85f), Oxide.colors.text,
    ) {
        Row(Modifier.padding(start = 4.dp, end = 18.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            ToolButton(if (playback.playing) "Pause" else "Play", playback::toggle) {
                Sign(if (playback.playing) R.drawable.sym_pause else R.drawable.sym_play)
            }
            Text(clock(playback.time), style = Oxide.caption, color = Oxide.colors.textSecondary)
            Slider(
                playback.time.toFloat(),
                {
                    scrubbing(true)
                    playback.seek(it.toLong(), done = false)
                },
                Modifier.weight(1f).semantics {
                    contentDescription = "Position"
                    stateDescription = clock(playback.time)
                },
                enabled = playback.duration > 0, valueRange = 0f..maxOf(playback.duration, 100).toFloat(),
                onValueChangeFinished = {
                    playback.seek(playback.time, done = true)
                    scrubbing(false)
                })
            Text(
                "-" + clock(playback.duration - playback.time), style = Oxide.caption,
                color = Oxide.colors.textSecondary)
        }
    }
}
