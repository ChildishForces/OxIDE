// Where the app is: the open session, and the screens over it. Outside the
// views, so that turning the phone, folding it or widening the window loses
// nothing, and so that a session is open for as long as its chat is, also
// under another screen.

package com.childishforces.oxide.companion.model

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateSetOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import com.childishforces.oxide.companion.core.OpenedFile
import com.childishforces.oxide.companion.core.QueuedPrompt
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.ui.drawnBlocks
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** A screen over the list and the chat. */
sealed interface Screen {
    data object Settings : Screen
    data object Acknowledgments : Screen
    class Pair(val model: PairingModel) : Screen
    data object NewSession : Screen
    data class Preview(val project: String) : Screen
    data class File(val file: OpenedFile) : Screen
}

/** An open chat, for as long as it is: its place, its folds, and its draft. */
class ChatState(val ref: SessionRef) {
    val list = LazyListState()

    /**
     * The list is at its bottom, and stays there as it grows. Only the user
     * changes it: by scrolling, or by opening a line.
     */
    var pinned by mutableStateOf(true)

    /**
     * The lines that are open, by their row: runs, tool calls, thoughts and
     * diffs stay open as they scroll away.
     */
    val open = mutableStateSetOf<String>()
    val arrivals = StreamArrivals(::drawnBlocks)

    /** The transcript has been shown: what's new from now on moves in. */
    var shown = false

    // The composer's.
    val text = TextFieldState()
    var media by mutableStateOf<List<ComposerMedia>>(emptyList())

    /**
     * The queued message whose text the field holds, and what was typed there
     * before, which comes back after.
     */
    var editing by mutableStateOf<QueuedPrompt?>(null)
    var draft = ""
}

class Navigator(private val app: AppModel, private val scope: CoroutineScope) {
    var chat by mutableStateOf<ChatState?>(null)
        private set
    val over = mutableStateListOf<Screen>()

    /** Beside each other, the list and the chat: the window is wide. */
    var beside by mutableStateOf(false)

    /** The list shows beside the chat, until it's hidden. */
    var listShown by mutableStateOf(true)

    /** Pairing the first Mac, which is all the app shows until one is. */
    val firstPairing = PairingModel(app, scope)

    init {
        app.onStarted = { ref ->
            over.clear()
            open(ref)
        }
        // A toast's link: whatever is open over the list closes first.
        app.onGoTo = { ref ->
            leaveScreens()
            app.viewedMedia = null
            when {
                ref != null -> open(ref)
                beside -> listShown = true
                else -> close()
            }
        }
        // Another Mac was chosen, or this one forgotten: the session is the
        // other one's.
        scope.launch {
            snapshotFlow { app.selected }.collect { close() }
        }
        scope.launch {
            snapshotFlow { app.macs.isEmpty() }.collect { none ->
                if (!none) return@collect
                leaveScreens()
                if (firstPairing.step == PairingModel.Step.Done) firstPairing.again()
            }
        }
    }

    fun open(ref: SessionRef) {
        if (chat?.ref == ref) return
        close()
        chat = ChatState(ref)
        app.open(ref)
    }

    fun close() {
        val was = chat ?: return
        chat = null
        // What was attached and not sent goes with it.
        was.media.forEach { it.discard() }
        app.viewedMedia = null
        app.close(was.ref)
        // Its link shows the file there.
        app.toaster.dismiss("file")
    }

    fun show(screen: Screen) {
        if (over.lastOrNull() != screen) over += screen
    }

    fun pair() = show(Screen.Pair(PairingModel(app, scope)))

    /** Back: from the screen in front, or the chat. */
    fun back() {
        when (val last = over.removeLastOrNull()) {
            null -> close()
            is Screen.Pair -> last.model.cancel()
            else -> {}
        }
    }

    private fun leaveScreens() {
        while (over.isNotEmpty()) back()
    }
}
