// The session list: every agent session the Mac remembers and lets this
// device see, open there or not, its project, agent and state, and how many
// cards wait for an answer. Shown from the cache until the Mac answers. The
// search field at the bottom, beside New Session, filters them, and a tap on
// a project's heading collapses it to that line. A session opens over the
// list on a phone, and beside it in a wide window.

package com.childishforces.oxide.companion.ui

import androidx.compose.animation.core.animateFloatAsState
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
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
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

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SessionListScreen(app: AppModel, nav: Navigator) {
    var search by rememberSaveable { mutableStateOf("") }
    val scroll = TopAppBarDefaults.pinnedScrollBehavior()
    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        app.macName ?: app.mac?.name ?: "OxIDE", Modifier.semantics { heading() },
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                },
                actions = {
                    ConnectionButton(app)
                    ToolButton("Settings", { nav.show(Screen.Settings) }) {
                        OxideIcon(R.drawable.ic_general_settings, 22.dp)
                    }
                },
                windowInsets = Insets.top,
                scrollBehavior = scroll,
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = Oxide.colors.shell, scrolledContainerColor = Oxide.colors.shell))
        },
        bottomBar = { SearchBar(search, { search = it }, app, nav) },
        containerColor = Oxide.colors.shell,
        contentWindowInsets = WindowInsets(0),
    ) { padding ->
        val focus = LocalFocusManager.current
        val list = rememberLazyListState()
        // At the top it stays at the top, whatever comes in above its rows.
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
        PullToRefreshBox(
            pulled,
            {
                pulled = true
                app.retryNow()
            },
            Modifier.fillMaxSize().padding(padding)
                .windowInsetsPadding(Insets.sides),
            contentAlignment = Alignment.TopCenter,
        ) {
            LazyColumn(
                Modifier.fillMaxSize(), list, PaddingValues(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) { rows(app, nav, search) }
        }
    }
}

private fun LazyListScope.rows(app: AppModel, nav: Navigator, search: String) {
    val words = SessionSearch.words(search)
    if (words.isEmpty()) askCards(app)
    if (words.isEmpty() && app.previews.isNotEmpty()) {
        item("previews") { SectionTitle("Previews") }
        group(app.previews, { "preview:${it.project}" }) { p, shape ->
            PreviewRow(p, shape) { nav.show(Screen.Preview(p.project)) }
        }
    }
    val files = app.otherFiles
    if (words.isEmpty() && files.isNotEmpty()) {
        item("files") { SectionTitle("Opened for you") }
        group(files, { "file:${it.id}" }) { f, shape -> OpenedFileRow(f, shape) { nav.show(Screen.File(f)) } }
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
                    if (words.isEmpty()) ({ app.toggleCollapsed(project) }) else null, Modifier.animateItem())
            }
            if (!collapsed) {
                group(its, { "session:${it.id.project}:${it.id.session}" }) { s, shape ->
                    SessionRow(s, shape, nav.beside && nav.chat?.ref == s.id) { nav.open(s.id) }
                }
            }
        }
    }
    // Not filtered out, as an agent waits for each, but under what was
    // found: the keyboard leaves little room.
    if (words.isNotEmpty()) askCards(app)
}

/** What's asked by no session listed. */
private fun LazyListScope.askCards(app: AppModel) {
    for (ask in app.otherAsks) {
        item("ask:${ask.id}", "ask") {
            Box(Modifier.animateItem().widthIn(max = COLUMN).padding(top = 8.dp, bottom = 8.dp)) {
                AskCard(ask, app, showsProject = true)
            }
        }
    }
}

/**
 * Rows that belong together, as Android's own lists show them: close to each
 * other, rounded where the group ends.
 */
private fun <T : Any> LazyListScope.group(
    rows: List<T>, key: (T) -> String, row: @Composable LazyItemScope.(T, RoundedCornerShape) -> Unit,
) {
    rows.forEachIndexed { i, r ->
        item(key(r), "row") {
            val top = if (i == 0) 20.dp else 4.dp
            val bottom = if (i == rows.lastIndex) 20.dp else 4.dp
            Box(Modifier.animateItem().widthIn(max = COLUMN).padding(bottom = 2.dp)) {
                row(r, RoundedCornerShape(top, top, bottom, bottom))
            }
        }
    }
}

@Composable
private fun EmptyGroup(text: String, more: @Composable () -> Unit = {}) {
    Surface(Modifier.widthIn(max = COLUMN).fillMaxWidth().padding(top = 8.dp), RoundedCornerShape(20.dp), Oxide.colors.background) {
        Column(Modifier.padding(20.dp, 16.dp), Arrangement.spacedBy(12.dp)) {
            Text(text, style = Oxide.small, color = Oxide.colors.textGrey)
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
fun SectionTitle(text: String) {
    Text(
        text,
        Modifier.widthIn(max = COLUMN).fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = 18.dp, bottom = 8.dp)
            .semantics { heading() },
        style = Oxide.smallBold, color = Oxide.colors.text)
}

// MARK: Search and New Session

@Composable
private fun SearchBar(text: String, change: (String) -> Unit, app: AppModel, nav: Navigator) {
    val c = Oxide.colors
    val focus = LocalFocusManager.current
    var focused by remember { mutableStateOf(false) }
    Box(
        Modifier.fillMaxWidth().background(c.shell)
            .windowInsetsPadding(Insets.bottom.union(Insets.sides)),
        Alignment.Center,
    ) {
        Row(
            Modifier.widthIn(max = COLUMN).padding(horizontal = 12.dp, vertical = 8.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Surface(Modifier.weight(1f), CircleShape, c.background, c.text) {
                Row(
                    Modifier.heightIn(min = 56.dp).padding(start = 18.dp, end = 4.dp), Arrangement.spacedBy(12.dp),
                    Alignment.CenterVertically,
                ) {
                    OxideIcon(R.drawable.ic_general_search, 20.dp)
                    BasicTextField(
                        text, change,
                        Modifier.weight(1f).onFocusChanged { focused = it.isFocused }
                            .semantics { contentDescription = "Search sessions" },
                        textStyle = Oxide.body.copy(color = c.text), singleLine = true,
                        cursorBrush = SolidColor(c.checked),
                        keyboardOptions = KeyboardOptions(
                            KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Search),
                        keyboardActions = KeyboardActions { focus.clearFocus() },
                        decorationBox = { inner ->
                            Box(Modifier.padding(vertical = 14.dp)) {
                                if (text.isEmpty()) Text("Search sessions", color = c.textGrey, maxLines = 1)
                                inner()
                            }
                        })
                    if (focused || text.isNotEmpty()) {
                        ToolButton("Close Search", {
                            change("")
                            focus.clearFocus()
                        }) { OxideIcon(R.drawable.ic_close_small, 20.dp) }
                    }
                }
            }
            if (app.offersStart) {
                FloatingActionButton(
                    { if (app.canStart) nav.show(Screen.NewSession) },
                    Modifier.semantics { contentDescription = "New Session" },
                ) { Sign(R.drawable.ic_general_add, 22.dp, tint = c.buttonDefaultText) }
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
                OxideIcon(R.drawable.ic_chevron_down, 14.dp)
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
private fun Detail(text: String) = Text(text, style = Oxide.small, color = Oxide.colors.textGrey)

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
private fun SessionRow(s: SessionSummary, shape: RoundedCornerShape, chosen: Boolean, open: () -> Unit) {
    val c = Oxide.colors
    ListRow(shape, open, chosen, { AgentIcon(s.agent, s.state) }) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(s.shownTitle, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (s.updated > 0u) {
                Text(ago(s.updated, now()), Modifier.padding(top = 2.dp), style = Oxide.small, color = c.textGrey)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(s.agent, style = Oxide.small, color = c.textSecondary)
            val (text, color) = when (s.state) {
                SessionState.WORKING -> "· Working" to c.textSecondary
                SessionState.WAITING ->
                    (if (s.waiting > 1u) "· ${s.waiting} need input" else "· Needs input") to c.attention
                SessionState.FAILED -> "· Failed" to c.error
                SessionState.IDLE -> return@Row
            }
            Text(text, style = Oxide.small, color = color)
        }
    }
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

@Composable
private fun ListRow(
    shape: RoundedCornerShape, open: () -> Unit, chosen: Boolean = false, icon: @Composable () -> Unit,
    content: @Composable () -> Unit,
) {
    Surface(
        open, Modifier.fillMaxWidth().semantics { selected = chosen }, shape = shape,
        color = if (chosen) Oxide.colors.fillStrong else Oxide.colors.background, contentColor = Oxide.colors.text,
    ) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), Arrangement.spacedBy(14.dp)) {
            Box(Modifier.padding(top = 2.dp)) { icon() }
            Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) { content() }
        }
    }
}

/** A project's preview. */
@Composable
private fun PreviewRow(p: Preview, shape: RoundedCornerShape, open: () -> Unit) {
    val c = Oxide.colors
    ListRow(shape, open, icon = { OxideIcon(R.drawable.ic_preview, 20.dp) }) {
        Text(p.name, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(
                p.projectName, Modifier.weight(1f, fill = false), style = Oxide.small, color = c.textSecondary,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            when (p.state) {
                is PreviewState.Working -> Text("· Building", style = Oxide.small, color = c.textSecondary)
                is PreviewState.Failed -> Text("· Failed", style = Oxide.small, color = c.error)
                is PreviewState.Idle, is PreviewState.Ready -> {}
            }
        }
    }
}

/** A file an agent opened for the user to see. */
@Composable
private fun OpenedFileRow(f: OpenedFile, shape: RoundedCornerShape, open: () -> Unit) {
    ListRow(shape, open, icon = { OxideIcon(R.drawable.ic_doc_read, 20.dp) }) {
        Text(f.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(
            "${f.projectName} · ${f.path}", style = Oxide.small, color = Oxide.colors.textSecondary, maxLines = 1,
            overflow = TextOverflow.MiddleEllipsis)
    }
}

/**
 * A project's heading: its tile (initials on its color, as the desktop shows
 * it) and its name in bold. A tap collapses the project's sessions or shows
 * them again; collapsed, it says how many there are and whether one works,
 * failed or waits for you.
 */
@Composable
private fun ProjectHeader(
    name: String, sessions: List<SessionSummary>, collapsed: Boolean,
    /** Null while there's a search: there's nothing to collapse. */
    toggle: (() -> Unit)?, modifier: Modifier,
) {
    val c = Oxide.colors
    val state = if (collapsed) stateOf(sessions) else null
    val count = if (sessions.size == 1) "1 session" else "${sessions.size} sessions"
    Row(
        modifier.widthIn(max = COLUMN).fillMaxWidth().padding(top = if (collapsed) 2.dp else 10.dp)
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
            .heightIn(min = 48.dp).padding(horizontal = 12.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(22.dp).background(c.project(name), RoundedCornerShape(6.dp)).clearAndSetSemantics {},
            Alignment.Center,
        ) {
            Text(initials(name), style = Oxide.captionMedium.copy(fontSize = 9.5.sp, lineHeight = 12.sp), color = Color.White)
        }
        Text(
            name, Modifier.weight(1f), style = Oxide.smallBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (collapsed) {
            if (state != null) {
                val color = when (state.first) {
                    SessionState.WAITING -> c.attention
                    SessionState.FAILED -> c.error
                    else -> c.textSecondary
                }
                Text(state.second, Modifier.clearAndSetSemantics {}, style = Oxide.small, color = color, maxLines = 1)
            }
            Text("${sessions.size}", Modifier.clearAndSetSemantics {}, style = Oxide.small, color = c.textGrey)
        }
        if (toggle != null) {
            val turn by animateFloatAsState(if (collapsed) 0f else 90f, label = "chevron")
            OxideIcon(R.drawable.ic_chevron_right, 16.dp, Modifier.rotate(turn))
        }
    }
}
