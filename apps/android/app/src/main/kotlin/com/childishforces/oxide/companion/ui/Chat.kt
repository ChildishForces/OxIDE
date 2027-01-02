// A session's transcript as the chat tab shows it: messages, thoughts, tool
// calls, diffs, the plan, usage and notices, with permission cards and
// questions to answer, and the composer below. The list keeps its bottom
// while you're there and the transcript grows; anywhere else it keeps its
// place. What changes its room (the composer, the keyboard) moves it in the
// same frame.

package com.childishforces.oxide.companion.ui

import android.os.SystemClock
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.EntryBody
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.ChatRow
import com.childishforces.oxide.companion.model.ChatState
import com.childishforces.oxide.companion.model.Navigator
import com.childishforces.oxide.companion.model.Screen
import com.childishforces.oxide.companion.model.chatRows
import com.childishforces.oxide.companion.model.galleryItems
import com.childishforces.oxide.companion.model.media
import com.childishforces.oxide.companion.model.name
import com.childishforces.oxide.companion.model.notices
import com.childishforces.oxide.companion.model.working
import kotlinx.coroutines.launch

/** Past any row's end: the list stops at its bottom. */
private const val PAST = 50_000_000

/** At the list's bottom, or close enough to follow it. */
private val NEAR = 8.dp

/** Between two rows. */
private val GAP = 14.dp

/** How far the list is above its bottom, in px. */
private fun ChatState.fromBottom(): Int {
    val info = list.layoutInfo
    val last = info.visibleItemsInfo.lastOrNull() ?: return 0
    if (last.index < info.totalItemsCount - 1) return Int.MAX_VALUE
    return maxOf(0, last.offset + last.size + info.afterContentPadding - info.viewportEndOffset)
}

/** Lays the list out at its bottom, in the next layout. */
private fun ChatState.toBottom() {
    val count = list.layoutInfo.totalItemsCount
    if (count > 0) list.requestScrollToItem(count - 1, PAST)
}

/**
 * A row is about to change its own height for [ms]: a pinned list stays at its
 * bottom through each frame of it.
 */
suspend fun ChatState.follow(ms: Long) {
    val until = SystemClock.uptimeMillis() + ms
    while (SystemClock.uptimeMillis() < until) {
        withFrameMillis { if (pinned && !list.isScrollInProgress) toBottom() }
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ChatScreen(chat: ChatState, app: AppModel, nav: Navigator) {
    val title = app.summary(chat.ref)?.title?.ifEmpty { null } ?: "Session"
    Scaffold(
        Modifier.semantics { paneTitle = title },
        topBar = {
            TopAppBar(
                title = { Text(title, style = Oxide.heading, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                subtitle = {
                    val s = app.summary(chat.ref)
                    if (s != null) {
                        Text("${s.agent} · ${s.projectName}", maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                },
                navigationIcon = {
                    if (nav.beside) {
                        ToolButton(
                            if (nav.listShown) "Hide the sessions" else "Show the sessions",
                            { nav.listShown = !nav.listShown }) { Sign(R.drawable.sym_panel) }
                    } else {
                        ToolButton("Back", nav::close) { Sign(R.drawable.sym_back) }
                    }
                },
                actions = { ChatActions(chat, app, nav) },
                windowInsets = Insets.top,
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = Oxide.colors.background, scrolledContainerColor = Oxide.colors.background))
        },
        containerColor = Oxide.colors.background,
        contentWindowInsets = WindowInsets(0),
    ) { padding ->
        Box(
            Modifier.fillMaxSize().padding(padding)
                .windowInsetsPadding(Insets.sides),
        ) { ChatBody(chat, app) }
    }
}

@Composable
private fun ChatActions(chat: ChatState, app: AppModel, nav: Navigator) {
    val files = app.filesOf(chat.ref)
    if (files.isNotEmpty()) {
        Box {
            var open by remember { mutableStateOf(false) }
            ToolButton("Files the agent opened", { open = true }) { Sign(R.drawable.sym_read) }
            DropdownMenu(open, { open = false }, shape = OxideShape.menu) {
                for (f in files) {
                    DropdownMenuItem({ Text(f.name) }, {
                        open = false
                        nav.show(Screen.File(f))
                    })
                }
            }
        }
    }
    if (app.previewOf(chat.ref.project) != null) {
        ToolButton("Preview", { nav.show(Screen.Preview(chat.ref.project)) }) {
            Sign(R.drawable.sym_preview)
        }
    }
}

@Composable
private fun ChatBody(chat: ChatState, app: AppModel) {
    val entries = app.transcripts[chat.ref].orEmpty()
    val agent = app.summary(chat.ref)?.agent ?: "Agent"
    val notices = app.notices(chat.ref)
    val open = rememberAsks(app.asksOf(chat.ref), chat)
    val asks = open.shown
    val working = app.working(chat.ref)
    val rows = remember(entries, notices, asks, working, agent) { chatRows(notices, entries, asks, working, agent) }

    // Only a live row or two moves in. The whole transcript (a saved copy
    // replaced by the Mac's, pages, a session that moved on while it wasn't
    // open) appears in place.
    val before = remember { arrayOf(emptyList<ChatRow>()) }
    val moves = remember(rows) {
        val old = before[0].filter { it !is ChatRow.Working }.mapTo(mutableSetOf()) { it.key }
        val new = rows.filter { it !is ChatRow.Working }.mapTo(mutableSetOf()) { it.key }
        val live = chat.shown && (old - new).size + (new - old).size <= 2
        val now = SystemClock.uptimeMillis()
        for (e in entries) {
            val b = e.body as? EntryBody.Agent ?: continue
            chat.arrivals.update(e.id, b.markdown, live, now)
        }
        chat.arrivals.keep(entries.mapTo(mutableSetOf()) { it.id })
        // In the same layout as the rows that changed.
        if (chat.pinned && !chat.list.isScrollInProgress && rows.isNotEmpty()) {
            chat.list.requestScrollToItem(rows.size - 1, PAST)
        }
        live
    }
    SideEffect {
        before[0] = rows
        if (entries.isNotEmpty()) chat.shown = true
    }

    // The gallery turned to a picture that's out of sight: its message comes
    // into view under it, so closing it shrinks it into its tile.
    LaunchedEffect(chat) {
        snapshotFlow { GalleryMotion.current }.collect { id ->
            if (id == null || MediaTiles.of(id) != null) return@collect
            val row = rowsOf(app, chat).indexOfLast { r -> r is ChatRow.Item && r.entry.media.any { it.id == id } }
            if (row < 0) return@collect
            val middle = chat.list.layoutInfo.viewportSize.height / 3
            chat.list.scrollToItem(row, -middle)
            chat.pinned = chat.fromBottom() < 20
        }
    }

    val near = with(LocalDensity.current) { NEAR.toPx() }
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    // How many lines are opening or closing now: each stays where it is, so
    // the list doesn't follow its bottom meanwhile, nor after if what opened
    // pushed the bottom away.
    var folding by remember { mutableIntStateOf(0) }
    val folds = remember(chat) {
        Folds { on ->
            if (on) {
                folding += 1
                chat.pinned = false
            } else if (folding > 0) {
                folding = 0
                chat.pinned = chat.fromBottom() < near
            }
        }
    }
    // Only the user's scrolling pins or unpins the list.
    val scrolled = remember(chat) {
        object : NestedScrollConnection {
            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (consumed.y != 0f || available.y != 0f) chat.pinned = chat.fromBottom() < near
                return Offset.Zero
            }
        }
    }

    ChatLayout(
        chat,
        list = {
            LazyColumn(
                Modifier.fillMaxSize().nestedScroll(scrolled)
                    // A tap no control in a row takes puts the keyboard away.
                    .pointerInput(Unit) { detectTapGestures { focus.clearFocus() } },
                // The gap is each row's own, so one that closes takes it along.
                chat.list, PaddingValues(top = 16.dp - GAP, bottom = 16.dp),
                verticalArrangement = Arrangement.Bottom,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                items(rows, { it.key }, { it::class }) { row ->
                    val place = if (moves) Modifier.animateItem(placementSpec = null) else Modifier
                    val wide = place.widthIn(max = COLUMN).fillMaxWidth().padding(horizontal = 16.dp)
                    if (row is ChatRow.Asked) {
                        val closing = open.closes(row.ask)
                        LaunchedEffect(closing) { if (closing || moves) chat.follow(FOLLOW) }
                        ClosingCard(closing, { open.closed(row.ask) }, wide, above = GAP, opens = moves) {
                            AskCard(row.ask, app, closing = closing)
                        }
                    } else {
                        Box(wide.padding(top = GAP)) { Row(row, chat, app, folds) }
                    }
                }
            }
        },
        jump = {
            val screen by remember(chat) {
                derivedStateOf {
                    val height = chat.list.layoutInfo.viewportSize.height
                    height > 0 && !chat.pinned && farAbove(chat, height)
                }
            }
            AnimatedVisibility(screen, enter = fadeIn() + scaleIn(initialScale = 0.8f), exit = fadeOut() + scaleOut(targetScale = 0.8f)) {
                SmallFloatingActionButton(
                    onClick = {
                        scope.launch {
                            val last = chat.list.layoutInfo.totalItemsCount - 1
                            // Close by, so it doesn't pass the whole of a long
                            // transcript.
                            if (last - chat.list.firstVisibleItemIndex > 12) chat.list.scrollToItem(last - 8)
                            chat.list.animateScrollToItem(last, PAST)
                            chat.pinned = true
                            chat.toBottom()
                        }
                    },
                    shape = CircleShape, containerColor = Oxide.colors.chosen,
                    contentColor = Oxide.colors.scheme.onSecondaryContainer,
                ) { Sign(R.drawable.sym_down, 20.dp, label = "Jump to latest") }
            }
        },
        composer = { Composer(chat, app) })
}

private fun rowsOf(app: AppModel, chat: ChatState): List<ChatRow> = chatRows(
    app.notices(chat.ref), app.transcripts[chat.ref].orEmpty(), app.asksOf(chat.ref), app.working(chat.ref),
    app.summary(chat.ref)?.agent ?: "Agent")

/** The list is a screen or more above its bottom. */
private fun farAbove(chat: ChatState, screen: Int): Boolean {
    val info = chat.list.layoutInfo
    val last = info.visibleItemsInfo.lastOrNull() ?: return false
    if (last.index == info.totalItemsCount - 1) return chat.fromBottom() >= screen
    // The rows below are at least as many as they'd be if each were as tall
    // as those in sight.
    val average = info.visibleItemsInfo.sumOf { it.size } / info.visibleItemsInfo.size
    val below = last.offset + last.size - info.viewportEndOffset + average * (info.totalItemsCount - 1 - last.index)
    return below >= screen
}

@Composable
private fun Row(row: ChatRow, chat: ChatState, app: AppModel, folds: Folds) {
    when (row) {
        is ChatRow.Cached -> Row(
            horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
        ) {
            Sign(R.drawable.sym_queued, 18.dp)
            Note(row.text)
        }
        is ChatRow.Placeholder -> Note(row.text)
        is ChatRow.Item -> EntryView(row.entry, chat, app, folds, row.actor)
        is ChatRow.Run -> StepsView(row, chat, app, folds)
        is ChatRow.Asked -> AskCard(row.ask, app)
        is ChatRow.Working -> WorkingLine(row.label)
    }
}

/**
 * The list over the composer, over the keyboard. The composer is measured
 * first, so that when it or the keyboard changes the list's room, the list
 * keeps its distance from its bottom in the very same layout.
 */
@Composable
private fun ChatLayout(
    chat: ChatState, list: @Composable () -> Unit, jump: @Composable () -> Unit, composer: @Composable () -> Unit,
) {
    val bottom = Insets.bottom
    val had = remember(chat) { intArrayOf(-1) }
    Layout(listOf(list, jump, composer), Modifier.fillMaxSize()) { (lists, jumps, composers), constraints ->
        val loose = Constraints(maxWidth = constraints.maxWidth, maxHeight = constraints.maxHeight)
        val inset = bottom.getBottom(this)
        val below = composers.map { it.measure(loose) }
        val composerHeight = below.maxOfOrNull { it.height } ?: 0
        val room = maxOf(0, constraints.maxHeight - inset - composerHeight)
        val change = if (had[0] >= 0) had[0] - room else 0
        if (change != 0) {
            had[0] = room
            if (chat.pinned) {
                chat.toBottom()
            } else {
                chat.list.requestScrollToItem(
                    chat.list.firstVisibleItemIndex, chat.list.firstVisibleItemScrollOffset + change)
            }
        }
        had[0] = room
        val lists2 = lists.map { it.measure(Constraints.fixed(constraints.maxWidth, room)) }
        val jumps2 = jumps.map { it.measure(loose) }
        layout(constraints.maxWidth, constraints.maxHeight) {
            lists2.forEach { it.place(0, 0) }
            below.forEach { it.place((constraints.maxWidth - it.width) / 2, room) }
            jumps2.forEach {
                val side = maxOf(0, (constraints.maxWidth - COLUMN.roundToPx()) / 2) + 16.dp.roundToPx()
                it.placeRelative(constraints.maxWidth - side - it.width, room - it.height - 4.dp.roundToPx())
            }
        }
    }
}

/** What the gallery opens with from this chat. */
fun galleryOf(app: AppModel, chat: ChatState) =
    app.viewedMedia?.let { galleryItems(app.transcripts[chat.ref].orEmpty(), it) }.orEmpty()
