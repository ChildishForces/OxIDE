// The session list: every agent session the Mac remembers and lets this
// device see, open there or not, its project, agent and state, and how many
// cards wait for an answer. Shown from the cache until the Mac answers. The
// search field at the bottom, beside New Session, filters them, and a tap on
// a project's heading collapses it to that line. A session opens over the
// list on a phone, and beside it in a wide window.

package com.childishforces.oxide.companion.ui

import android.annotation.SuppressLint
import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.LargeFlexibleTopAppBar
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.ListItemShapes
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.material3.toShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.OpenedFile
import com.childishforces.oxide.companion.core.Preview
import com.childishforces.oxide.companion.core.PreviewState
import com.childishforces.oxide.companion.core.SessionState
import com.childishforces.oxide.companion.core.SessionSummary
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.LinkState
import com.childishforces.oxide.companion.model.Listing
import com.childishforces.oxide.companion.model.Navigator
import com.childishforces.oxide.companion.model.Screen
import com.childishforces.oxide.companion.model.SessionSearch
import com.childishforces.oxide.companion.model.ago
import com.childishforces.oxide.companion.model.initials
import com.childishforces.oxide.companion.model.name
import com.childishforces.oxide.companion.model.shownTitle
import com.childishforces.oxide.companion.model.stateOf
import com.childishforces.oxide.companion.support.Device
import kotlinx.coroutines.delay

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SessionListScreen(app: AppModel, nav: Navigator) {
    var search by rememberSaveable { mutableStateOf("") }
    val list = rememberLazyListState()
    // What's found is read from its top.
    val find = { text: String ->
        search = text
        list.requestScrollToItem(0)
    }
    val focused = LocalFocusManager.current
    BackHandler(search.isNotEmpty()) {
        find("")
        focused.clearFocus()
    }
    val scroll = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
    Scaffold(
        Modifier.nestedScroll(scroll.nestedScrollConnection),
        topBar = {
            LargeFlexibleTopAppBar(
                title = {
                    Text(
                        app.macName ?: app.mac?.name ?: "OxIDE", Modifier.semantics { heading() },
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                },
                subtitle = { Text(doing(app)) },
                actions = {
                    ConnectionButton(app)
                    ToolButton("Settings", { nav.show(Screen.Settings) }) {
                        Sign(R.drawable.sym_settings)
                    }
                },
                windowInsets = Insets.top,
                scrollBehavior = scroll,
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = Oxide.colors.shell, scrolledContainerColor = Oxide.colors.shell))
        },
        bottomBar = { SearchBar(search, find, app, nav) },
        containerColor = Oxide.colors.shell,
        contentWindowInsets = WindowInsets(0),
    ) { padding ->
        val focus = LocalFocusManager.current
        // At the top it stays at the top, whatever comes in above its rows.
        val asks = rememberAsks(app.otherAsks, app.mac?.id)
        val shown = listOf(app.otherAsks, app.previews, app.otherFiles, app.listed)
        val last = remember { arrayOf(shown) }
        SideEffect {
            if (last[0] != shown && !list.canScrollBackward) list.requestScrollToItem(0)
            last[0] = shown
        }
        // Scrolling through what was found puts the keyboard away.
        LaunchedEffect(list.isScrollInProgress) { if (list.isScrollInProgress) focus.clearFocus() }
        // Pulled down, it tries again: what comes of it shows at the top.
        var pulled by remember { mutableStateOf(false) }
        LaunchedEffect(pulled, app.link) {
            if (!pulled) return@LaunchedEffect
            delay(if (app.link == LinkState.Connecting) 10_000 else 400)
            pulled = false
        }
        val pull = rememberPullToRefreshState()
        PullToRefreshBox(
            pulled,
            {
                pulled = true
                app.retryNow()
            },
            Modifier.fillMaxSize().padding(top = padding.calculateTopPadding()).windowInsetsPadding(Insets.sides),
            pull, contentAlignment = Alignment.TopCenter,
            indicator = {
                PullToRefreshDefaults.LoadingIndicator(pull, pulled, Modifier.align(Alignment.TopCenter))
            },
        ) {
            LazyColumn(
                Modifier.fillMaxSize(), list, // The rows go on under the search field.
                PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = padding.calculateBottomPadding() + 8.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) { rows(app, nav, search, asks) }
        }
    }
}

/** What goes on, under the Mac's name. */
private fun doing(app: AppModel): String {
    val link = app.shownLink
    if (link != LinkState.Connected) return link.title
    val waiting = app.listed.count { it.state == SessionState.WAITING } + app.otherAsks.size
    val working = app.listed.count { it.state == SessionState.WORKING }
    return when {
        waiting > 0 -> if (waiting == 1) "1 thing needs your input" else "$waiting things need your input"
        working > 0 -> if (working == 1) "1 agent working" else "$working agents working"
        else -> link.title
    }
}

private fun LazyListScope.rows(app: AppModel, nav: Navigator, search: String, asks: Asks) {
    val still = asks.moving
    val words = SessionSearch.words(search)
    if (words.isEmpty()) askCards(app, asks)
    if (words.isEmpty() && app.previews.isNotEmpty()) {
        item("previews") { SectionTitle("Previews", moves(still)) }
        group(app.previews, still, { "preview:${it.project}" }) { p, shapes ->
            PreviewRow(p, shapes) { nav.show(Screen.Preview(p.project)) }
        }
    }
    val files = app.otherFiles
    if (words.isEmpty() && files.isNotEmpty()) {
        item("files") { SectionTitle("Opened for you", moves(still)) }
        group(files, still, { "file:${it.id}" }) { f, shapes -> OpenedFileRow(f, shapes) { nav.show(Screen.File(f)) } }
    }
    val all = app.listed
    val found = if (words.isEmpty()) all else all.filter { SessionSearch.matches(it, words) }
    when {
        all.isNotEmpty() && found.isEmpty() ->
            item("none") { EmptyGroup("No sessions match “${words.joinToString(" ")}”.") }
        found.isEmpty() -> item("empty") {
            EmptyGroup(emptyText(app)) {
                if (app.canStart) CardButton("New Session", primary = true) { nav.show(Screen.NewSession) }
            }
        }
        else -> for ((project, its) in found.groupBy { it.projectName }) {
            // What a search finds always shows, whatever is collapsed.
            val collapsed = words.isEmpty() && project in app.collapsedProjects
            item("project:$project", "project") {
                ProjectHeader(
                    project, its, collapsed,
                    if (words.isEmpty()) ({ app.toggleCollapsed(project) }) else null, moves(still))
            }
            if (!collapsed) {
                group(its, still, { "session:${it.id.project}:${it.id.session}" }) { s, shapes ->
                    SessionRow(s, shapes, nav.beside && nav.chat?.ref == s.id) { nav.open(s.id) }
                }
            }
        }
    }
    // Not filtered out, as an agent waits for each, but under what was
    // found: the keyboard leaves little room.
    if (words.isNotEmpty()) askCards(app, asks)
}

/** What's asked by no session listed. */
private fun LazyListScope.askCards(app: AppModel, asks: Asks) {
    for (ask in asks.shown) {
        val closing = asks.closes(ask)
        item("ask:${ask.id}", "ask") {
            ClosingCard(
                closing, { asks.closed(ask) }, moves(asks.moving).widthIn(max = COLUMN), above = 8.dp, below = 8.dp,
            ) { AskCard(ask, app, showsProject = true, closing = closing) }
        }
    }
}

/**
 * How a row comes, goes and finds its new place. [still]: something above it is
 * closing, whose edge it follows as it is.
 */
@SuppressLint("ModifierFactoryExtensionFunction") // `animateItem` is the scope's.
private fun LazyItemScope.moves(still: Boolean): Modifier =
    if (still) Modifier.animateItem(placementSpec = null) else Modifier.animateItem(fadeOutSpec = tween(100))

/**
 * Rows that belong together, as Android's own lists show them: close to each
 * other, rounded where the group ends and where one's pressed or chosen.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
private fun <T : Any> LazyListScope.group(
    rows: List<T>, still: Boolean, key: (T) -> String, row: @Composable LazyItemScope.(T, ListItemShapes) -> Unit,
) {
    rows.forEachIndexed { i, r ->
        item(key(r), "row") {
            Box(moves(still).widthIn(max = COLUMN).padding(bottom = ListItemDefaults.SegmentedGap)) {
                row(r, rowShapes(i, rows.size))
            }
        }
    }
}

/** A row's shapes as the [i]th of [count]. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun rowShapes(i: Int, count: Int): ListItemShapes {
    val ends = 24.dp
    val top = if (i == 0) ends else 6.dp
    val bottom = if (i == count - 1) ends else 6.dp
    return ListItemDefaults.segmentedShapes(
        i, count, ListItemDefaults.shapes(shape = RoundedCornerShape(top, top, bottom, bottom)))
}

@Composable
private fun EmptyGroup(text: String, more: @Composable () -> Unit = {}) {
    Surface(Modifier.widthIn(max = COLUMN).fillMaxWidth().padding(top = 8.dp), OxideShape.card, Oxide.colors.row) {
        Column(Modifier.padding(24.dp), Arrangement.spacedBy(12.dp)) {
            Text(text, color = Oxide.colors.textSecondary)
            more()
        }
    }
}

private fun emptyText(app: AppModel): String = when {
    app.link != LinkState.Connected -> "Nothing to show until your Mac can be reached."
    app.listing == Listing.NoProjects -> "Open a project in OxIDE on your Mac to see its agent sessions."
    app.scopes.watch -> "Your Mac has no agent sessions yet."
    else -> "This ${Device.name} isn't allowed to see sessions. You can allow it on your Mac in Settings ▸ Tools ▸ Mobile Devices."
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        modifier.widthIn(max = COLUMN).fillMaxWidth().padding(start = 8.dp, end = 8.dp, top = 24.dp, bottom = 10.dp)
            .semantics { heading() },
        style = Oxide.smallBold, color = Oxide.colors.accent)
}

// MARK: Search and New Session

@Composable
private fun SearchBar(text: String, change: (String) -> Unit, app: AppModel, nav: Navigator) {
    val c = Oxide.colors
    val focus = LocalFocusManager.current
    var focused by remember { mutableStateOf(false) }
    Box(
        Modifier.fillMaxWidth()
            .background(Brush.verticalGradient(0f to c.shell.copy(alpha = 0f), 0.4f to c.shell, 1f to c.shell))
            .windowInsetsPadding(Insets.bottom.union(Insets.sides)),
        Alignment.Center,
    ) {
        Row(
            Modifier.widthIn(max = COLUMN).padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 12.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Surface(Modifier.weight(1f), CircleShape, c.scheme.surfaceContainerHighest, c.text) {
                Row(
                    Modifier.heightIn(min = 64.dp).padding(start = 20.dp, end = 4.dp), Arrangement.spacedBy(12.dp),
                    Alignment.CenterVertically,
                ) {
                    Sign(R.drawable.sym_search, tint = c.textSecondary)
                    BasicTextField(
                        text, change,
                        Modifier.weight(1f).onFocusChanged { focused = it.isFocused }
                            .semantics { contentDescription = "Search sessions" },
                        textStyle = Oxide.body.copy(color = c.text), singleLine = true,
                        cursorBrush = SolidColor(c.accent),
                        keyboardOptions = KeyboardOptions(
                            KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Search),
                        keyboardActions = KeyboardActions { focus.clearFocus() },
                        decorationBox = { inner ->
                            Box(Modifier.padding(vertical = 14.dp)) {
                                if (text.isEmpty()) Text("Search sessions", color = c.textSecondary, maxLines = 1)
                                inner()
                            }
                        })
                    if (focused || text.isNotEmpty()) {
                        ToolButton("Close Search", {
                            change("")
                            focus.clearFocus()
                        }) { Sign(R.drawable.sym_close, tint = c.textSecondary) }
                    }
                }
            }
            if (app.offersStart) {
                FloatingActionButton(
                    { if (app.canStart) nav.show(Screen.NewSession) },
                    Modifier.size(64.dp).semantics { contentDescription = "New Session" },
                    RoundedCornerShape(22.dp), c.scheme.primary, c.scheme.onPrimary,
                ) { Sign(R.drawable.sym_add, 28.dp) }
            }
        }
    }
}

// MARK: The connection

/**
 * The connection to the Mac: its state as a dot, and what there is to say
 * about it in a menu, kept current while it's open.
 */
@Composable
private fun ConnectionButton(app: AppModel) {
    var open by remember { mutableStateOf(false) }
    val link = app.shownLink
    Box {
        ToolButton("Connection", { open = true }, Modifier.semantics { stateDescription = link.title }) {
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                ConnectionDot(link)
                Sign(R.drawable.sym_down, 18.dp)
            }
        }
        DropdownMenu(open, { open = false }, shape = OxideShape.menu) {
            Column(
                Modifier.widthIn(max = 280.dp).padding(horizontal = 16.dp, vertical = 8.dp),
                Arrangement.spacedBy(6.dp),
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    ConnectionDot(link)
                    Text(link.title, style = Oxide.smallBold)
                }
                if (link is LinkState.Offline) {
                    Detail(link.why)
                    if (link.retry != null) Detail("Trying again in ${link.retry} s.")
                    TextButton(app::retryNow, Modifier.offset(x = (-12).dp)) { Text("Try Again") }
                } else if (link == LinkState.Connected && app.listing == Listing.NoProjects) {
                    Detail("No project is open on your Mac.")
                }
            }
        }
    }
}

@Composable
private fun Detail(text: String) = Text(text, style = Oxide.small, color = Oxide.colors.textSecondary)

/**
 * Filled when connected, a ring when not (told apart without color), a
 * spinner between.
 */
@Composable
private fun ConnectionDot(link: LinkState) {
    Box(Modifier.size(18.dp), Alignment.Center) {
        when (link) {
            LinkState.Connected -> Box(Modifier.size(10.dp).background(Oxide.colors.success, CircleShape))
            LinkState.Connecting, LinkState.Idle -> Spinner(16.dp)
            is LinkState.Offline ->
                Box(Modifier.size(10.dp).border(2.5.dp, Oxide.colors.attention, CircleShape))
        }
    }
}

// MARK: Rows

/**
 * A session as the desktop's Agent Sessions window lists it: its agent's
 * icon, its title, and how long ago at the end; under them the agent and what
 * it's doing.
 */
@Composable
private fun SessionRow(s: SessionSummary, shapes: ListItemShapes, chosen: Boolean, open: () -> Unit) {
    val c = Oxide.colors
    ListRow(
        shapes, open, chosen, { AgentIcon(s.agent, s.state) },
        end = if (s.updated > 0u) ({ Text(ago(s.updated, now()), style = Oxide.caption) }) else null,
        under = {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(s.agent, style = Oxide.small)
                val (text, color) = when (s.state) {
                    SessionState.WORKING -> "· Working" to c.accent
                    SessionState.WAITING ->
                        (if (s.waiting > 1u) "· ${s.waiting} need input" else "· Needs input") to c.scheme.tertiary
                    SessionState.FAILED -> "· Failed" to c.error
                    SessionState.IDLE -> return@Row
                }
                Text(text, style = Oxide.smallBold, color = color)
            }
        },
    ) { Text(s.shownTitle, style = Oxide.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis) }
}

/** The time in seconds, a minute at a time: what "5m" is counted from. */
@Composable
private fun now(): Long {
    var now by remember { mutableLongStateOf(System.currentTimeMillis() / 1000) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(60_000)
            now = System.currentTimeMillis() / 1000
        }
    }
    return now
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ListRow(
    shapes: ListItemShapes, open: () -> Unit, chosen: Boolean = false, icon: @Composable () -> Unit,
    end: (@Composable () -> Unit)? = null, under: @Composable () -> Unit, content: @Composable () -> Unit,
) {
    SegmentedListItem(
        selected = chosen, onClick = open, shapes = shapes, leadingContent = icon, trailingContent = end,
        supportingContent = under, verticalAlignment = Alignment.CenterVertically,
        colors = ListItemDefaults.segmentedColors(containerColor = Oxide.colors.row),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp), content = content)
}

/** What a row that isn't a session is, on a shape of its own. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun RowSign(@DrawableRes sign: Int, failed: Boolean = false) {
    val s = Oxide.colors.scheme
    ShapedSign(MaterialShapes.Cookie4Sided, 44.dp, if (failed) s.errorContainer else s.secondaryContainer) {
        Sign(sign, 22.dp, tint = if (failed) s.onErrorContainer else s.onSecondaryContainer)
    }
}

/** A project's preview. */
@Composable
private fun PreviewRow(p: Preview, shapes: ListItemShapes, open: () -> Unit) {
    val c = Oxide.colors
    ListRow(
        shapes, open, icon = { RowSign(R.drawable.sym_preview, p.state is PreviewState.Failed) },
        under = {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    p.projectName, Modifier.weight(1f, fill = false), style = Oxide.small, maxLines = 1,
                    overflow = TextOverflow.Ellipsis)
                when (p.state) {
                    is PreviewState.Working -> Text("· Building", style = Oxide.smallBold, color = c.accent)
                    is PreviewState.Failed -> Text("· Failed", style = Oxide.smallBold, color = c.error)
                    is PreviewState.Idle, is PreviewState.Ready -> {}
                }
            }
        },
    ) { Text(p.name, style = Oxide.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis) }
}

/** A file an agent opened for the user to see. */
@Composable
private fun OpenedFileRow(f: OpenedFile, shapes: ListItemShapes, open: () -> Unit) {
    ListRow(
        shapes, open, icon = { RowSign(R.drawable.sym_read) },
        under = {
            Text(
                "${f.projectName} · ${f.path}", style = Oxide.small, maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis)
        },
    ) { Text(f.name, style = Oxide.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) }
}

/**
 * A project's heading: its tile (initials on its color, as the desktop shows
 * it) and its name in bold. A tap collapses the project's sessions or shows
 * them again; collapsed, it says how many there are and whether one works,
 * failed or waits for you.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ProjectHeader(
    name: String, sessions: List<SessionSummary>, collapsed: Boolean,
    /** Null while there's a search: there's nothing to collapse. */
    toggle: (() -> Unit)?, modifier: Modifier,
) {
    val c = Oxide.colors
    val state = if (collapsed) stateOf(sessions) else null
    val (tile, onTile) = c.project(name)
    val count = if (sessions.size == 1) "1 session" else "${sessions.size} sessions"
    Row(
        modifier.widthIn(max = COLUMN).fillMaxWidth().padding(top = if (collapsed) 4.dp else 16.dp, bottom = 4.dp)
            .clip(RoundedCornerShape(16.dp))
            .then(
                if (toggle == null) Modifier else Modifier.clickable(
                    onClickLabel = if (collapsed) "Show its sessions" else "Hide its sessions", onClick = toggle))
            .semantics(mergeDescendants = true) {
                heading()
                if (toggle != null) {
                    stateDescription =
                        if (collapsed) listOfNotNull("Collapsed", count, state?.second).joinToString() else "Expanded"
                }
            }
            .heightIn(min = 52.dp).padding(horizontal = 8.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(32.dp).background(tile, MaterialShapes.Cookie9Sided.toShape()).clearAndSetSemantics {},
            Alignment.Center,
        ) { Text(initials(name), style = Oxide.captionMedium.copy(fontSize = 11.sp), color = onTile) }
        Text(
            name, Modifier.weight(1f), style = Oxide.bodyBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (collapsed) {
            if (state != null) {
                val color = when (state.first) {
                    SessionState.WAITING -> c.scheme.tertiary
                    SessionState.FAILED -> c.error
                    else -> c.textSecondary
                }
                Text(state.second, Modifier.clearAndSetSemantics {}, style = Oxide.small, color = color, maxLines = 1)
            }
            Text("${sessions.size}", Modifier.clearAndSetSemantics {}, style = Oxide.small, color = c.textSecondary)
        }
        if (toggle != null) {
            val turn by animateFloatAsState(if (collapsed) 0f else 90f, label = "chevron")
            Sign(R.drawable.sym_next, 20.dp, Modifier.rotate(turn), tint = c.textSecondary)
        }
    }
}
