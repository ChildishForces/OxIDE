// An agent's question form, as the desktop's question card shows it
// (`crates/oxide-workbench/src/agents/question.rs`): each question with its
// header, its options with their descriptions and "Recommended", "Other" with
// a field for an answer of your own; Skip, or Submit once every question has
// an answer. Several questions are steps, one shown at a time: the next
// slides in from the side while the card takes its height. The desktop's tabs
// are the bars at the top here, one for each question.

package com.childishforces.oxide.companion.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.core.ActKind
import com.childishforces.oxide.companion.core.EntryBody
import com.childishforces.oxide.companion.core.Field
import com.childishforces.oxide.companion.core.FieldKind
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.ChatState
import com.childishforces.oxide.companion.model.QuestionDraft
import com.childishforces.oxide.companion.support.Device
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.roundToInt

/** The card's padding, which the questions slide across. */
private val PADDING = 14.dp

/** How much further in its text is, level with the other cards'. */
private val INSET = 8.dp

@OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun QuestionCard(b: EntryBody.Question, chat: ChatState, app: AppModel) {
    val answered = b.answered
    Answerable(
        answered != null, { chat.follow(FOLLOW) }, note = { Note("$answered: ${b.title}") },
    ) { QuestionForm(b, chat, app) }
}

@OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun QuestionForm(b: EntryBody.Question, chat: ChatState, app: AppModel) {
    // Its draft goes as it's answered: it closes as it was, not back at its
    // first question.
    val held = remember { arrayOf(QuestionDraft()) }
    val draft = app.drafts[b.request] ?: held[0]
    SideEffect { held[0] = draft }
    val change = { edit: (QuestionDraft) -> QuestionDraft ->
        app.drafts[b.request] = edit(app.drafts[b.request] ?: QuestionDraft())
    }
    val step = draft.step.coerceIn(0, maxOf(0, b.fields.lastIndex))
    val focus = LocalFocusManager.current
    val go = { next: Int ->
        if (next != step && next in b.fields.indices) {
            focus.clearFocus()
            change { it.copy(step = next) }
        }
    }
    OxideCard(padding = PaddingValues(top = 20.dp, bottom = PADDING), spacing = 16.dp) {
        val inset = Modifier.padding(horizontal = PADDING + INSET)
        // The form's title is its first question's text.
        if (b.fields.none { it.label == b.title }) {
            SelectionContainer(inset) { Text(b.title, style = Oxide.heading) }
        }
        val sending = app.isPending(b.request)
        val slow = rememberSlow(sending, closing = b.answered != null)
        if (b.fields.size > 1) Steps(b.fields, draft, step, go, inset)
        val position by animateFloatAsState(
            step.toFloat(), MaterialTheme.motionScheme.defaultSpatialSpec(), label = "step")
        LaunchedEffect(step) { chat.follow(FOLLOW) }
        StepPages({ position }, Modifier.clipToBounds()) {
            b.fields.forEachIndexed { i, field ->
                val shown = i == step
                Box(
                    Modifier.padding(horizontal = PADDING)
                        .focusProperties { canFocus = shown }
                        .semantics { if (!shown) hideFromAccessibility() }
                ) {
                    Question(field, draft, app.scopes.answer && shown && !slow, change)
                }
            }
        }
        if (app.scopes.answer || b.fields.size > 1) {
            Answers(slow) { Buttons(b, chat, app, draft, step, idle = !sending && !slow && b.answered == null, go) }
        }
        if (!app.scopes.answer) Note("This ${Device.name} isn't allowed to answer.", inset)
    }
}

/** As long as the slide takes, and a little more. */
internal const val FOLLOW = 700L

/**
 * A bar for each question, the one shown and those answered colored, and which
 * one this is. Tapping a bar goes to its question.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Steps(fields: List<Field>, draft: QuestionDraft, step: Int, go: (Int) -> Unit, modifier: Modifier) {
    val c = Oxide.colors
    Row(modifier, Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        fields.forEachIndexed { i, field ->
            val answered = draft.answers(field)
            // The one shown is the longest.
            val part by animateFloatAsState(
                if (i == step) 2.5f else 1f, MaterialTheme.motionScheme.defaultSpatialSpec(), label = "bar")
            Box(
                Modifier.weight(maxOf(part, 0.1f)).clip(CircleShape)
                    .selectable(i == step, role = Role.Tab) { go(i) }
                    .semantics {
                        contentDescription = "Question ${i + 1} of ${fields.size}: ${field.header ?: field.label}"
                        stateDescription = if (answered) "Answered" else "Not answered"
                    }
                    .height(32.dp).padding(vertical = 11.dp)
                    .background(
                        if (i == step) c.accent else if (answered) c.accent.copy(alpha = 0.5f) else c.fill,
                        CircleShape))
        }
        Text(
            "${step + 1} / ${fields.size}", Modifier.padding(start = 6.dp).clearAndSetSemantics {},
            style = Oxide.caption, color = c.textSecondary)
    }
}

@Composable
private fun Buttons(
    b: EntryBody.Question, chat: ChatState, app: AppModel, draft: QuestionDraft, step: Int, idle: Boolean,
    go: (Int) -> Unit,
) {
    val last = step == b.fields.lastIndex
    val focus = LocalFocusManager.current
    Row(
        Modifier.fillMaxWidth().padding(horizontal = PADDING), Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        if (app.scopes.answer) {
            CardButton("Skip", enabled = app.canAct) {
                if (idle) app.act(ActKind.Decline(b.request), chat.ref, b.request, "Skip")
            }
        }
        Spacer(Modifier.weight(1f))
        if (step > 0) CardButton("Previous") { go(step - 1) }
        when {
            !last -> CardButton("Next", primary = true) { go(step + 1) }
            app.scopes.answer -> CardButton(
                "Submit", primary = true, enabled = app.canAct && b.fields.all(draft::answers),
            ) {
                focus.clearFocus()
                if (idle) app.act(
                    ActKind.AnswerQuestion(b.request, b.fields.map(draft::answer)), chat.ref, b.request, "Answer")
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Question(
    field: Field, draft: QuestionDraft, enabled: Boolean, change: ((QuestionDraft) -> QuestionDraft) -> Unit,
) {
    val typing = remember { FocusRequester() }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        field.header?.let { Tag(it, Modifier.padding(start = INSET)) }
        SelectionContainer(Modifier.padding(start = INSET, end = INSET, bottom = 4.dp)) {
            Text(field.label, style = Oxide.bodyBold)
        }
        when (val kind = field.kind) {
            is FieldKind.Text -> Input(field, draft, kind.multiline, kind.number, enabled, typing, change)
            is FieldKind.Choice -> {
                for (option in kind.options) {
                    OptionRow(
                        option.label, option.description, option.recommended, kind.multiple,
                        option.label in draft.picked(field), enabled,
                    ) { change { it.toggle(option.label, field, kind.multiple) } }
                }
                if (kind.other) {
                    val on = field.id in draft.other
                    // Picked just now: to type in at once.
                    var picked by remember { mutableStateOf(false) }
                    OptionRow("Other", null, false, kind.multiple, on, enabled) {
                        picked = true
                        change { it.toggleOther(field, kind.multiple) }
                    }
                    if (on) {
                        Input(field, draft, multiline = true, number = false, enabled, typing, change)
                        LaunchedEffect(Unit) { if (picked) typing.requestFocus() }
                    }
                }
            }
        }
    }
}

@Composable
private fun Input(
    field: Field, draft: QuestionDraft, multiline: Boolean, number: Boolean, enabled: Boolean,
    focus: FocusRequester, change: ((QuestionDraft) -> QuestionDraft) -> Unit,
) {
    OutlinedTextField(
        draft.texts[field.id].orEmpty(), { text -> change { it.typed(field, text) } },
        Modifier.fillMaxWidth().focusRequester(focus).semantics { contentDescription = field.label },
        enabled = enabled, textStyle = Oxide.body,
        placeholder = { Text(if (number) "A number" else "Type your answer") },
        keyboardOptions = KeyboardOptions(
            keyboardType = if (number) KeyboardType.Decimal else KeyboardType.Text),
        singleLine = !multiline, maxLines = if (multiline) 8 else 1, shape = OxideShape.box)
}

/**
 * An option: a radio button or a check box, its label, "Recommended", and what
 * choosing it means.
 */
@OptIn(ExperimentalLayoutApi::class, androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun OptionRow(
    label: String, description: String?, recommended: Boolean, multiple: Boolean, on: Boolean,
    enabled: Boolean, tap: () -> Unit,
) {
    val c = Oxide.colors
    // The chosen one is rounder, and in the palette's second color.
    val corner by animateDpAsState(
        if (on) 28.dp else 12.dp, MaterialTheme.motionScheme.fastSpatialSpec(), label = "corner")
    val color by animateColorAsState(
        if (on) c.scheme.secondaryContainer else c.row, MaterialTheme.motionScheme.fastEffectsSpec(), label = "option")
    Surface(
        Modifier.fillMaxWidth(), RoundedCornerShape(corner.coerceAtLeast(0.dp)), color,
        if (on) c.scheme.onSecondaryContainer else c.text,
    ) {
        val act = if (multiple) {
            Modifier.toggleable(on, enabled, Role.Checkbox) { tap() }
        } else {
            Modifier.selectable(on, enabled, Role.RadioButton, onClick = tap)
        }
        Row(
            act.heightIn(min = 56.dp).padding(start = 16.dp, end = 16.dp, top = 14.dp, bottom = 14.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            Box(Modifier.padding(top = 1.dp)) {
                if (multiple) Checkbox(on, null, enabled = enabled) else RadioButton(on, null, enabled = enabled)
            }
            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(label, style = Oxide.bodyMedium)
                    if (recommended) Tag("Recommended")
                }
                if (description != null) Text(description, style = Oxide.small, color = c.textSecondary)
            }
        }
    }
}

/** A small tag: a question's header, "Recommended". */
@Composable
private fun Tag(text: String, modifier: Modifier = Modifier) {
    val c = Oxide.colors
    Surface(modifier, CircleShape, c.scheme.tertiaryContainer, c.scheme.onTertiaryContainer) {
        Text(text, Modifier.padding(horizontal = 10.dp, vertical = 3.dp), style = Oxide.captionMedium)
    }
}

/**
 * Pages side by side, as tall as the one at [position]. Between two, they are
 * part of the way across and the height part of the way from one's to the
 * other's.
 */
@Composable
private fun StepPages(position: () -> Float, modifier: Modifier, pages: @Composable () -> Unit) {
    Layout(pages, modifier.fillMaxWidth()) { measurables, constraints ->
        val width = constraints.maxWidth
        val placed = measurables.map { it.measure(constraints.copy(minWidth = width, minHeight = 0)) }
        if (placed.isEmpty()) return@Layout layout(width, 0) {}
        val at = position()
        val inside = at.coerceIn(0f, placed.lastIndex.toFloat())
        val from = placed[floor(inside).toInt()].height
        val to = placed[ceil(inside).toInt()].height
        layout(width, (from + (to - from) * (inside - floor(inside))).roundToInt()) {
            placed.forEachIndexed { i, page ->
                val x = ((i - at) * width).roundToInt()
                if (x > -width && x < width) page.placeRelative(x, 0)
            }
        }
    }
}
