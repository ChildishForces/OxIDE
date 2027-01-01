// What the app shows: the launch screen until it's ready, the lock until it's
// unlocked, pairing until there's a Mac, then the sessions and what's open.

package com.childishforces.oxide.companion.ui

import android.content.ClipData
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.navigation3.runtime.NavEntry
import androidx.navigation3.ui.NavDisplay
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.ChatState
import com.childishforces.oxide.companion.model.Navigator
import com.childishforces.oxide.companion.model.Screen
import com.childishforces.oxide.companion.model.Toast
import com.childishforces.oxide.companion.model.name
import com.childishforces.oxide.companion.security.AppLock
import com.childishforces.oxide.companion.support.Device
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun Root(app: AppModel, lock: AppLock, nav: Navigator) {
    Box(Modifier.fillMaxSize().background(Oxide.colors.background)) {
        when {
            !app.ready || lock.state == AppLock.State.Locked || lock.state == AppLock.State.Unlocking ->
                LaunchScreen(spins = !app.ready)
            lock.state != AppLock.State.Unlocked -> LockScreen(lock)
            app.macs.isEmpty() -> PairingScreen(nav.firstPairing, null)
            else -> {
                Main(app, nav)
                nav.chat?.let { chat ->
                    FileToasts(chat, app, nav)
                    app.viewedMedia?.let { media ->
                        val items = remember(chat) { galleryOf(app, chat) }
                        key(chat) { Gallery(items, media, chat.ref, app) }
                    }
                }
            }
        }
        ToastStack(app.toaster)
        val message = app.message
        if (message != null && lock.state == AppLock.State.Unlocked) {
            MessageDialog(message.title, message.text) { app.message = null }
        }
    }
}

/** A place in the app, as the back stack has it. */
private sealed interface Stop {
    val name: String

    data object Home : Stop {
        override val name get() = "home"
    }

    data class Chat(val chat: ChatState) : Stop {
        override val name get() = "chat:${chat.ref}"
    }

    data class Over(val screen: Screen) : Stop {
        override val name get() = "over:${screen::class.simpleName}:${(screen as? Screen.File)?.file?.id}"
    }
}

/**
 * A window this large shows the list and the chat beside each other: not a
 * phone on its side, which has no height to spare.
 */
private val WIDE = 840.dp
private val TALL = 480.dp

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Main(app: AppModel, nav: Navigator) {
    val links = remember { LinkGuard() }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val beside = maxWidth >= WIDE && maxHeight >= TALL
        SideEffect { nav.beside = beside }
        val chat = nav.chat
        val stops = buildList {
            add(Stop.Home)
            if (chat != null && !beside) add(Stop.Chat(chat))
            nav.over.mapTo(this) { Stop.Over(it) }
        }
        val motion = MaterialTheme.motionScheme
        CompositionLocalProvider(LocalLinks provides links) {
            NavDisplay(
                stops, Modifier.fillMaxSize(), onBack = nav::back,
                transitionSpec = { motion.aside(1) }, popTransitionSpec = { motion.aside(-1) },
                predictivePopTransitionSpec = { pulled() },
                entryProvider = { stop ->
                    NavEntry(stop, stop.name) {
                        when (it) {
                            Stop.Home -> if (beside) Beside(app, nav) else SessionListScreen(app, nav)
                            is Stop.Chat -> ChatScreen(it.chat, app, nav)
                            is Stop.Over -> Over(it.screen, app, nav)
                        }
                    }
                })
        }
    }
    links.pending?.let { LinkDialog(it, links::done) }
}

private const val MOVE = 300

/** Material's shared axis on the theme's springs: a step to the side, fading through. */
private fun MotionScheme.aside(way: Int): ContentTransform {
    val move = defaultSpatialSpec<IntOffset>()
    return (slideInHorizontally(move) { way * it / 6 } + fadeIn(defaultEffectsSpec())) togetherWith
        (slideOutHorizontally(move) { -way * it / 6 } + fadeOut(fastEffectsSpec()))
}

/**
 * Going back under the finger: the screen shrinks at once, then slides off.
 * It stays solid throughout, or its text would show over the last screen's.
 */
private fun pulled() = ContentTransform(
    EnterTransition.None,
    scaleOut(tween(MOVE, easing = LinearOutSlowInEasing), targetScale = 0.9f) +
        slideOutHorizontally(tween(MOVE, easing = CubicBezierEasing(0.4f, 0f, 1f, 0.6f))) { it })

/** A wide window's: the list on one side and the session on the other. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Beside(app: AppModel, nav: Navigator) {
    Row(Modifier.fillMaxSize().background(Oxide.colors.shell)) {
        val chat = nav.chat
        // With no session open there's nothing to give its room to.
        val list = nav.listShown || chat == null
        if (list) Box(Modifier.width(400.dp)) { SessionListScreen(app, nav) }
        // The session is a sheet beside the list.
        val sheet = if (list) RoundedCornerShape(topStart = 32.dp, bottomStart = 32.dp) else RectangleShape
        Box(Modifier.weight(1f).clip(sheet)) {
            if (chat != null) {
                // Its own view for each.
                key(chat) { ChatScreen(chat, app, nav) }
            } else {
                Column(
                    Modifier.fillMaxSize().background(Oxide.colors.background).padding(24.dp),
                    Arrangement.spacedBy(12.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
                ) {
                    ShapedSign(MaterialShapes.Cookie9Sided, 120.dp, Oxide.colors.scheme.primaryContainer) {
                        Sign(R.drawable.sym_agents, 48.dp, tint = Oxide.colors.scheme.onPrimaryContainer)
                    }
                    Text("Choose a session from the list.", style = Oxide.heading, color = Oxide.colors.textSecondary)
                }
            }
        }
    }
}

@Composable
private fun Over(screen: Screen, app: AppModel, nav: Navigator) {
    when (screen) {
        Screen.Settings -> SettingsScreen(app, nav)
        Screen.Acknowledgments -> AcknowledgmentsScreen(nav::back)
        Screen.NewSession -> NewSessionScreen(app, nav::back)
        is Screen.Pair -> PairingScreen(screen.model, nav::back)
        is Screen.Preview -> PreviewScreen(screen.project, app, nav::back)
        is Screen.File -> FileScreen(screen.file, app, nav::back)
    }
}

/** Says when the session's agent opens a file for the user to see. */
@Composable
private fun FileToasts(chat: ChatState, app: AppModel, nav: Navigator) {
    val newest = app.filesOf(chat.ref).firstOrNull()
    // Not those there already as the session opens or reconnects.
    val told = remember(chat) { arrayOf(newest?.id, app.canAct) }
    LaunchedEffect(chat, newest?.id) {
        val before = told[0] as ULong?
        told[0] = newest?.id
        if (newest == null || newest.id <= (before ?: 0uL)) return@LaunchedEffect
        app.toaster.push(
            Toast(
                key = "file", level = Toast.Level.Info, title = "Opened ${newest.name}", document = true,
                action = Toast.Action("Show") { nav.show(Screen.File(newest)) }))
    }
}

/** The user sees the whole address before anything opens it. */
@Composable
private fun LinkDialog(url: String, done: () -> Unit) {
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    AlertDialog(
        done, title = { Text("Open this link?", style = Oxide.title) },
        text = { Text("It came from the agent's transcript and goes to:\n\n$url", style = Oxide.small) },
        confirmButton = {
            TextButton({
                done()
                runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri())) }
            }) { Text("Open") }
        },
        dismissButton = {
            TextButton({
                scope.launch {
                    clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("Address", url)))
                    done()
                }
            }) { Text("Copy Address") }
            TextButton(done) { Text("Cancel") }
        })
}

/**
 * The system's launch screen, drawn by the app until it's ready: the icon in
 * the same place, and a spinner when this takes over a second.
 */
@Composable
private fun LaunchScreen(spins: Boolean) {
    var slow by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(1000)
        slow = true
    }
    Box(
        Modifier.fillMaxSize().clearAndSetSemantics { contentDescription = "Starting…" }, Alignment.Center,
    ) {
        Image(painterResource(R.drawable.ic_launcher_foreground), null, Modifier.size(160.dp))
        if (spins && slow) Spinner(48.dp, Modifier.offset(y = 120.dp))
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun LockScreen(lock: AppLock) {
    val activity = LocalActivity.current
    BackHandler { activity?.moveTaskToBack(true) }
    Column(
        Modifier.fillMaxSize().padding(24.dp), Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        ShapedSign(MaterialShapes.Cookie9Sided, 160.dp, Oxide.colors.scheme.primaryContainer) {
            Sign(R.drawable.sym_lock, 64.dp, tint = Oxide.colors.scheme.onPrimaryContainer)
        }
        Text("OxIDE Companion is locked", style = Oxide.title, textAlign = TextAlign.Center)
        val state = lock.state
        if (state == AppLock.State.NoScreenLock) {
            Text(
                "Set a screen lock for this ${Device.name} in Settings to use OxIDE Companion: its keys need one.",
                color = Oxide.colors.textSecondary, textAlign = TextAlign.Center)
        } else if (state is AppLock.State.Failed) {
            Text(state.why, color = Oxide.colors.textSecondary, textAlign = TextAlign.Center)
        }
        Button(
            { activity?.let(lock::unlock) }, ButtonDefaults.shapesFor(64.dp), Modifier.height(64.dp),
            contentPadding = ButtonDefaults.contentPaddingFor(64.dp),
        ) { Text(if (state == AppLock.State.NoScreenLock) "Try Again" else "Unlock", style = Oxide.heading) }
    }
}
