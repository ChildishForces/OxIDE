// One transcript entry, drawn as OxIDE's chat tab draws it (D-1797297111;
// `crates/oxide-workbench/src/agents/log.rs`): your messages in a bubble on
// your side under "You", the agent's replies as plain Markdown under its
// name, thoughts and tool calls as folded lines that open, diffs on the code
// background, and cards for permissions, questions and the plan.
//
// Every text in it is untrusted (ADR 0026, T7): it's drawn as text, Markdown
// without anything loaded, and nothing in it acts by itself: only the user's
// tap on a card's button sends anything.

package com.childishforces.oxide.companion.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.LinearWavyProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.ActKind
import com.childishforces.oxide.companion.core.Ask
import com.childishforces.oxide.companion.core.ChoiceKind
import com.childishforces.oxide.companion.core.Entry
import com.childishforces.oxide.companion.core.EntryBody
import com.childishforces.oxide.companion.core.PlanStep
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.core.SessionState
import com.childishforces.oxide.companion.core.StepStatus
import com.childishforces.oxide.companion.core.ToolKind
import com.childishforces.oxide.companion.core.ToolStatus
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.ChatRow
import com.childishforces.oxide.companion.model.ChatState
import com.childishforces.oxide.companion.model.tokens
import com.childishforces.oxide.companion.support.Device

@Composable
fun EntryView(entry: Entry, chat: ChatState, app: AppModel, folds: Folds, actor: String? = null) {
    val user = entry.body is EntryBody.User
    Column(
        Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp),
        if (user) Alignment.End else Alignment.Start,
    ) {
        if (actor != null) ActorLabel(actor)
        val key = "entry:${entry.id}"
        when (val b = entry.body) {
            is EntryBody.User -> UserMessage(b, chat.ref, app)
            is EntryBody.Agent -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (b.media.isNotEmpty()) MessageMedia(b.media, chat.ref, app, Alignment.Start)
                if (b.media.isEmpty() || b.markdown.isNotEmpty()) {
                    MarkdownText(b.markdown, arrivals = chat.arrivals.blocks(entry.id))
                }
            }
            is EntryBody.Thought -> ThoughtLine(b.text, key, chat, folds)
            is EntryBody.Tool -> ToolLine(b, key, chat, folds)
            is EntryBody.Diff -> DiffView(b, key, chat)
            is EntryBody.Permission -> PermissionCard(b, chat, app)
            is EntryBody.Question -> QuestionCard(b, chat, app)
            is EntryBody.Plan -> PlanCard(b.steps)
            is EntryBody.Usage -> UsageLine(b.used, b.size)
            is EntryBody.Notice -> Note(b.text)
        }
    }
}

/** Who speaks from here on, over their part of the turn. */
@Composable
fun ActorLabel(name: String) {
    Text(
        name, Modifier.padding(top = 6.dp).semantics { heading() }, style = Oxide.smallBold,
        color = Oxide.colors.accent)
}

/**
 * Your message: what's attached to it, then its text as Markdown in a bubble,
 * only as wide as the text. With nothing typed there's no bubble.
 */
@Composable
private fun UserMessage(b: EntryBody.User, session: SessionRef, app: AppModel) {
    Column(Modifier.padding(start = 56.dp), Arrangement.spacedBy(6.dp), Alignment.End) {
        if (b.media.isNotEmpty()) MessageMedia(b.media, session, app, Alignment.End)
        b.files.forEach { AttachedFile(it) }
        if (b.text.isNotEmpty() || (b.media.isEmpty() && b.files.isEmpty())) {
            val s = Oxide.colors.scheme
            Box(
                Modifier.background(s.primaryContainer, OxideShape.bubble)
                    .padding(horizontal = 18.dp, vertical = 12.dp)
            ) { MarkdownText(b.text, s.onPrimaryContainer, lines = s.onPrimaryContainer.copy(alpha = 0.3f)) }
        }
    }
}

/**
 * An attachment that isn't a picture, by its name: a file, lines of one, a
 * commit. It's on the Mac, so there's nothing to open here.
 */
@Composable
private fun AttachedFile(name: String) {
    Row(
        Modifier.background(Oxide.colors.fill, CircleShape)
            .padding(start = 10.dp, end = 12.dp, top = 6.dp, bottom = 6.dp)
            .clearAndSetSemantics { contentDescription = "Attached: $name" },
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Sign(R.drawable.sym_read, 18.dp)
        Text(name, style = Oxide.small, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
    }
}

// MARK: Folded lines

/**
 * Told when a line starts to open or close (true) and when it has (false), so
 * the list can hold its place meanwhile.
 */
fun interface Folds {
    fun changed(on: Boolean)
}

/**
 * A line that opens (`FoldLine`): a chevron, the kind's icon, the text, and
 * the status at the end; opened, its body indented behind a rule.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun FoldLine(
    open: Boolean, toggle: () -> Unit, folds: Folds, opens: Boolean = true, running: Boolean = false,
    @DrawableRes icon: Int? = null, status: ToolStatus? = null,
    /** A line of its own in the transcript, not one among a run's steps. */
    pill: Boolean = false,
    label: @Composable RowScope.() -> Unit, content: @Composable () -> Unit,
) {
    Column {
        Row(
            Modifier.fillMaxWidth().clip(OxideShape.block)
                .background(if (pill) Oxide.colors.scheme.surfaceContainerLow else Color.Transparent)
                .clickable(enabled = opens, onClickLabel = if (open) "Collapse" else "Expand") {
                    folds.changed(true)
                    toggle()
                }
                .semantics { if (opens) stateDescription = if (open) "Expanded" else "Collapsed" }
                .heightIn(min = if (pill) 48.dp else 40.dp).padding(horizontal = if (pill) 14.dp else 4.dp),
            Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
        ) {
            val turn by animateFloatAsState(
                if (open) 90f else 0f, MaterialTheme.motionScheme.fastSpatialSpec(), label = "chevron")
            Sign(
                R.drawable.sym_next, 18.dp, Modifier.alpha(if (opens) 1f else 0f).rotate(turn),
                tint = Oxide.colors.textSecondary)
            if (icon != null) Sign(icon, 18.dp, tint = Oxide.colors.textSecondary)
            Row(
                Modifier.weight(1f).shimmering(running), Arrangement.spacedBy(8.dp),
                Alignment.CenterVertically, label)
            when (status) {
                ToolStatus.DONE -> Sign(R.drawable.sym_done, 18.dp, label = "Done", tint = Oxide.colors.success)
                ToolStatus.FAILED -> Sign(R.drawable.sym_failed, 18.dp, label = "Failed", tint = Oxide.colors.error)
                else -> {}
            }
        }
        // Uncovered from its top down, and covered again: what's in it never
        // moves or fades.
        AnimatedVisibility(
            open, enter = expandVertically(tween(FOLD), Alignment.Top),
            exit = shrinkVertically(tween(FOLD), Alignment.Top),
        ) {
            androidx.compose.runtime.LaunchedEffect(transition.isRunning) {
                if (!transition.isRunning) folds.changed(false)
            }
            androidx.compose.runtime.DisposableEffect(Unit) { onDispose { folds.changed(false) } }
            Row(
                Modifier.padding(start = if (pill) 22.dp else 12.dp, top = 6.dp).height(IntrinsicSize.Min),
                Arrangement.spacedBy(12.dp),
            ) {
                Box(Modifier.width(2.dp).fillMaxHeight().background(Oxide.colors.line, CircleShape))
                Box(Modifier.weight(1f)) { content() }
            }
        }
    }
}

private const val FOLD = 250

private fun ChatState.toggle(key: String) {
    if (!open.remove(key)) open.add(key)
}

/** A thought: its first line, muted, folded; opened, all of it. */
@Composable
private fun ThoughtLine(text: String, key: String, chat: ChatState, folds: Folds) {
    val first = text.lineSequence().firstOrNull { it.isNotEmpty() }
    FoldLine(
        key in chat.open, { chat.toggle(key) }, folds, opens = text.isNotEmpty(),
        label = { LineText(first ?: "Thinking", Oxide.colors.textSecondary) },
    ) { MarkdownText(text, color = Oxide.colors.textSecondary) }
}

@Composable
private fun RowScope.LineText(text: String, color: Color, first: Boolean = false) {
    Text(
        text, if (first) Modifier else Modifier.weight(1f, fill = false), style = Oxide.small,
        color = color, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/**
 * A tool call: its kind's icon, its title, and a check or a cross when it
 * ends; it shimmers while it runs. Opened, what it printed.
 */
@Composable
private fun ToolLine(b: EntryBody.Tool, key: String, chat: ChatState, folds: Folds) {
    FoldLine(
        key in chat.open, { chat.toggle(key) }, folds, opens = !b.detail.isNullOrEmpty(),
        running = b.status == ToolStatus.RUNNING, icon = toolIcon(b.tool),
        status = b.status,
        label = { LineText(b.title, Oxide.colors.textSecondary) },
    ) { CodeText(b.detail.orEmpty()) }
}

/** The call's kind's icon, as the desktop's (`kind_icon`). */
private fun toolIcon(tool: ToolKind): Int = when (tool) {
    ToolKind.READ -> R.drawable.sym_read
    ToolKind.EDIT -> R.drawable.sym_edit
    ToolKind.SEARCH -> R.drawable.sym_search
    ToolKind.EXECUTE -> R.drawable.sym_shell
    ToolKind.FETCH -> R.drawable.sym_web
    ToolKind.SUBAGENT -> R.drawable.sym_agents
    ToolKind.THINK, ToolKind.OTHER -> R.drawable.sym_tool
}

/**
 * A run of steps (the desktop's `Row::Run`): one line saying what they did,
 * "Ran 3 commands · Read 2 files", which shimmers with what's going on now
 * while the agent works; opened, a line each.
 */
@Composable
fun StepsView(run: ChatRow.Run, chat: ChatState, app: AppModel, folds: Folds) {
    val working = run.last && app.summary(chat.ref)?.state == SessionState.WORKING
    val now = if (!working) null else when (val b = run.entries.last().body) {
        is EntryBody.Thought -> "Thinking"
        is EntryBody.Tool -> b.title.takeIf { b.status == ToolStatus.RUNNING || b.status == ToolStatus.PENDING }
        else -> null
    }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp)) {
        if (run.actor != null) ActorLabel(run.actor)
        FoldLine(
            run.key in chat.open, { chat.toggle(run.key) }, folds, running = working, pill = true,
            label = {
                LineText(run.summary, Oxide.colors.textSecondary, first = now != null)
                if (now != null) LineText(now, Oxide.colors.textSecondary)
            },
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                run.entries.forEach { EntryView(it, chat, app, folds) }
            }
        }
    }
}

/**
 * What the agent is doing, shimmering, at the transcript's end for as long as
 * it works (the desktop's `WorkingLine`).
 */
@Composable
fun WorkingLine(label: String) {
    Row(Modifier.heightIn(min = 40.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Spinner(32.dp)
        Text(label, Modifier.shimmering(true), style = Oxide.smallMedium, color = Oxide.colors.textSecondary)
    }
}

/**
 * The desktop's working shimmer: a lighter band sweeping across the text
 * while [on].
 */
@Composable
private fun Modifier.shimmering(on: Boolean): Modifier {
    if (!on) return this
    val glow = Oxide.colors.accent
    val phase by rememberInfiniteTransition(label = "shimmer").animateFloat(
        -0.4f, 1f, infiniteRepeatable(tween(1400, easing = LinearEasing), RepeatMode.Restart), "phase")
    return graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
        drawContent()
        val band = maxOf(size.width * 0.4f, 40.dp.toPx())
        val x = phase * size.width * 1.4f
        val brush = Brush.horizontalGradient(listOf(Color.Transparent, glow, Color.Transparent), x, x + band)
        drawRect(brush, Offset(x, 0f), Size(band, size.height), blendMode = BlendMode.SrcAtop)
    }
}

// MARK: Diffs

/** Lines shown folded, as the desktop's. */
private const val FOLDED_LINES = 14

/** Lines drawn at most, so a huge patch can't stall the phone. */
private const val MAX_LINES = 2000

/**
 * A file's changes (`DiffView`): its name with the lines added and removed,
 * then the patch on the code background, 14 lines until opened.
 */
@Composable
private fun DiffView(b: EntryBody.Diff, key: String, chat: ChatState) {
    val c = Oxide.colors
    val lines = remember(b.patch) {
        linesOf(b.patch).filter { !it.startsWith("+++") && !it.startsWith("---") }
    }
    val added = lines.count { it.startsWith("+") }
    val removed = lines.count { it.startsWith("-") }
    val shown = lines.take(if (key in chat.open) MAX_LINES else FOLDED_LINES)
    Column(Modifier.fillMaxWidth().clip(OxideShape.block).background(c.codeBlock)) {
        Row(
            Modifier.padding(start = 14.dp, end = 14.dp, top = 11.dp, bottom = 7.dp),
            Arrangement.spacedBy(8.dp),
        ) {
            Text(
                b.path.substringAfterLast('/'), Modifier.weight(1f, fill = false), style = Oxide.small,
                color = c.textSecondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (added > 0) Text("+$added", style = Oxide.small, color = c.added)
            if (removed > 0) Text("−$removed", style = Oxide.small, color = c.removed)
        }
        val text = remember(shown, c) {
            buildAnnotatedString {
                shown.forEachIndexed { i, line ->
                    if (i > 0) append("\n")
                    val color = when {
                        line.startsWith("+") -> c.diffAddedText
                        line.startsWith("-") -> c.diffRemovedText
                        line.startsWith("@@") -> c.textSecondary
                        else -> c.text
                    }
                    withStyle(SpanStyle(color = color)) { append(line) }
                }
            }
        }
        SelectionContainer { PatchText(text, shown) }
        if (lines.size > shown.size && key !in chat.open) {
            Text(
                "… ${lines.size - shown.size} more lines",
                Modifier.fillMaxWidth().clickable { chat.open.add(key) }
                    .padding(horizontal = 14.dp, vertical = 11.dp),
                style = Oxide.small, color = c.textSecondary)
        }
        if (b.truncated || lines.size > MAX_LINES) {
            Text(
                "The diff is longer than shown here; see it on your Mac.",
                Modifier.padding(start = 14.dp, end = 14.dp, bottom = 11.dp), style = Oxide.caption,
                color = c.textSecondary)
        }
    }
}

/** The patch's lines, each one's tint running to the block's edge. */
@Composable
private fun PatchText(text: AnnotatedString, lines: List<String>) {
    val c = Oxide.colors
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    val room = remember { mutableIntStateOf(0) }
    Box(
        Modifier.fillMaxWidth()
            .layout { m, constraints ->
                room.intValue = constraints.maxWidth
                val p = m.measure(constraints)
                layout(p.width, p.height) { p.place(0, 0) }
            }
            .horizontalScroll(rememberScrollState())
            .padding(bottom = 11.dp)
    ) {
        Text(
            text,
            Modifier
                .layout { m, constraints ->
                    val p = m.measure(constraints.copy(minWidth = room.intValue))
                    layout(p.width, p.height) { p.place(0, 0) }
                }
                .drawBehind {
                    val l = layout ?: return@drawBehind
                    for (i in 0 until minOf(l.lineCount, lines.size)) {
                        val color = when {
                            lines[i].startsWith("+") -> c.diffAdded
                            lines[i].startsWith("-") -> c.diffRemoved
                            else -> continue
                        }
                        val top = l.getLineTop(i)
                        drawRect(color, Offset(0f, top), Size(size.width, l.getLineBottom(i) - top))
                    }
                }
                .padding(horizontal = 14.dp),
            style = Oxide.mono(12.5f), softWrap = false, onTextLayout = { layout = it })
    }
}

// MARK: Plan and usage

/**
 * The agent's plan as a to-do list (`plan_card`): a card with "Plan" and a
 * line per step, each with its status.
 */
@Composable
private fun PlanCard(steps: List<PlanStep>) {
    val c = Oxide.colors
    OxideCard(spacing = 8.dp) {
        Text("Plan", Modifier.semantics { heading() }, style = Oxide.heading)
        for (step in steps) {
            val said = when (step.status) {
                StepStatus.DONE -> "Done"
                StepStatus.IN_PROGRESS -> "In progress"
                StepStatus.PENDING -> "To do"
            }
            Row(
                Modifier.semantics(mergeDescendants = true) { stateDescription = said },
                Arrangement.spacedBy(8.dp),
            ) {
                val done = step.status == StepStatus.DONE
                Sign(
                    if (done) R.drawable.sym_done else R.drawable.sym_todo, 20.dp, Modifier.padding(top = 2.dp),
                    tint = if (step.status == StepStatus.PENDING) c.textSecondary else c.accent)
                Text(
                    step.text,
                    style = if (step.status == StepStatus.IN_PROGRESS) Oxide.bodyMedium else Oxide.body,
                    color = if (step.status == StepStatus.PENDING) c.textSecondary else c.text)
            }
        }
    }
}

/** How much of the context the session uses, as the desktop's meter. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun UsageLine(used: ULong, size: ULong) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(
            "Context ${tokens(used)}/${tokens(size)}", style = Oxide.caption,
            color = Oxide.colors.textSecondary)
        if (size > 0u) {
            val part = (used.toDouble() / size.toDouble()).coerceAtMost(1.0).toFloat()
            // Still: a wave that moves would draw for as long as it's shown.
            LinearWavyProgressIndicator(
                { part }, Modifier.width(96.dp), Oxide.colors.accent, Oxide.colors.fill, wavelength = 20.dp, waveSpeed = 0.dp)
        }
    }
}

// MARK: Cards

/**
 * A permission request (`permission_card`): "Allow …?" in bold on a card in
 * the palette's third color, a button per option, Allow the default. Answered, it becomes
 * a note. Allow Always only shows when this phone may use it.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PermissionCard(b: EntryBody.Permission, chat: ChatState, app: AppModel) {
    val answered = b.answered
    Answerable(
        answered != null, { chat.follow(FOLLOW) },
        note = { Note("${b.options.firstOrNull { it.id == answered }?.name ?: answered}: ${b.title}") },
    ) {
        OxideCard(asks = true) {
            SelectionContainer { Text("Allow ${b.title}?", style = Oxide.heading) }
            val sending = app.isPending(b.request)
            val slow = rememberSlow(sending, closing = answered != null)
            if (!app.scopes.answer) Note("This ${Device.name} isn't allowed to answer.")
            else Answers(slow) {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    for (option in b.options) {
                        if (option.kind == ChoiceKind.ALLOW_ALWAYS && !app.scopes.always) continue
                        CardButton(option.name, option.kind == ChoiceKind.ALLOW_ONCE, app.canAct, asks = true) {
                            if (!sending && !slow && answered == null) {
                                app.act(ActKind.Answer(b.request, option.id), chat.ref, b.request, option.name)
                            }
                        }
                    }
                }
            }
        }
    }
}

/**
 * What OxIDE asks before it does something for an agent or an MCP client (run
 * a command, build, push), as the Mac's dialog says it: who wants what, and
 * all of what would be done. Its buttons answer the dialog. Some are only
 * answered on the Mac (a project in Safe Mode): they say so.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AskCard(
    ask: Ask, app: AppModel,
    /** Names its project: in the session list, where no session does. */
    showsProject: Boolean = false,
    /** Answered, or taken back: on its way out. */
    closing: Boolean = false,
) {
    val c = Oxide.colors
    val asks = ask.allow != null
    OxideCard(asks = asks, color = if (showsProject) c.row else c.card) {
        val quiet = LocalContentColor.current.copy(alpha = 0.8f)
        SelectionContainer {
            Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (showsProject) Text(ask.projectName, style = Oxide.smallMedium, color = quiet)
                    Text(ask.title, style = Oxide.heading)
                    Text(ask.text, style = Oxide.small, color = quiet)
                }
                // Everything that would be done, never shortened: what's
                // allowed is what's read.
                if (ask.details.isNotEmpty()) {
                    Column(
                        Modifier.fillMaxWidth()
                            .background(if (asks) c.scheme.onTertiaryContainer.copy(alpha = 0.08f) else c.scheme.surface, OxideShape.box)
                            .padding(16.dp, 12.dp),
                        Arrangement.spacedBy(10.dp),
                    ) {
                        for (detail in ask.details) {
                            Column(Modifier.semantics(mergeDescendants = true) {}) {
                                Text(detail.label, style = Oxide.captionMedium, color = quiet)
                                Text(detail.text, style = Oxide.mono())
                            }
                        }
                    }
                }
            }
        }
        when {
            ask.allow == null && ask.refuse == null -> {}
            !app.scopes.answer -> Note("This ${Device.name} isn't allowed to answer.")
            else -> {
                val sending = app.isPending(ask.id)
                val slow = rememberSlow(sending, closing)
                val answer = { allow: Boolean -> if (!sending && !slow && !closing) app.answer(ask, allow) }
                Answers(slow) {
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        ask.allow?.let { CardButton(it, true, app.canAct, asks = asks) { answer(true) } }
                        ask.refuse?.let { CardButton(it, false, app.canAct, asks = asks) { answer(false) } }
                    }
                }
            }
        }
    }
}
