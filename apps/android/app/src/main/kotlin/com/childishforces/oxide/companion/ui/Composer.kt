// The prompt's field and its buttons under the transcript: the prompts
// waiting for the agent to be done, the session's model and permission mode,
// then the field with what's attached, and Stop while the agent works.

package com.childishforces.oxide.companion.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.content.MediaType
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.content.hasMediaType
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.ActKind
import com.childishforces.oxide.companion.core.Choices
import com.childishforces.oxide.companion.core.QueuedPrompt
import com.childishforces.oxide.companion.core.SessionRef
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.ChatState
import com.childishforces.oxide.companion.model.ComposerMedia
import com.childishforces.oxide.companion.model.Message
import com.childishforces.oxide.companion.model.Toast
import com.childishforces.oxide.companion.model.firstLine
import com.childishforces.oxide.companion.support.Device
import kotlinx.coroutines.launch

/**
 * [first], then what was typed, as the desktop puts a queued message back in
 * its field.
 */
internal fun joined(first: String, typed: String): String = when {
    typed.isBlank() -> first
    first.isBlank() -> typed
    else -> "$first\n\n$typed"
}

@Composable
fun Composer(chat: ChatState, app: AppModel) {
    val ref = chat.ref
    val field = remember { FocusRequester() }
    val focus = LocalFocusManager.current
    Column(
        Modifier.widthIn(max = COLUMN).fillMaxWidth()
            .padding(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 8.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        QueuedPrompts(chat, app) { q ->
            // Its text goes in the field. It stays in the queue, and in its
            // place, until it's saved.
            if (chat.editing == null) chat.draft = chat.text.text.toString()
            chat.editing = q
            chat.text.setTextAndPlaceCursorAtEnd(q.text)
            runCatching { field.requestFocus() }
        }
        ChoicesRow(ref, app)
        if (app.scopes.prompt) {
            PromptRow(chat, app, field)
        } else {
            Note("This ${Device.name} may answer but not send prompts.", Modifier.padding(16.dp, 10.dp))
        }
    }

    // The one being edited was sent, changed or removed meanwhile: what's
    // typed stays, as a message of its own.
    val queue = app.queues[ref]
    LaunchedEffect(queue) {
        val editing = chat.editing ?: return@LaunchedEffect
        if (queue == null || queue.more > 0 || queue.prompts.any { it.id == editing.id }) return@LaunchedEffect
        chat.editing = null
        chat.text.setTextAndPlaceCursorAtEnd(joined(chat.text.text.toString(), chat.draft))
        chat.draft = ""
        app.toaster.push(
            Toast(
                key = "queue", level = Toast.Level.Attention, title = "No longer queued",
                body = "The message was sent, changed or removed. Your text is still in the field."))
    }
    // A prompt that wasn't done comes back to be sent again.
    val unsent = app.unsent[ref]
    LaunchedEffect(unsent) {
        if (unsent == null) return@LaunchedEffect
        if (chat.editing == null) {
            chat.text.setTextAndPlaceCursorAtEnd(joined(unsent, chat.text.text.toString()))
        } else {
            chat.draft = joined(unsent, chat.draft)
        }
        app.unsent.remove(ref)
    }
    val back = app.unsentMedia[ref]
    LaunchedEffect(back) {
        if (back == null) return@LaunchedEffect
        if (chat.media.isEmpty()) chat.media = back else back.forEach { it.discard() }
        app.unsentMedia.remove(ref)
    }
    // Nothing to type in once prompts aren't allowed.
    LaunchedEffect(app.scopes.prompt) { if (!app.scopes.prompt) focus.clearFocus() }
}

private fun ChatState.stopEditing() {
    editing = null
    text.setTextAndPlaceCursorAtEnd(draft)
    draft = ""
}

private fun send(chat: ChatState, app: AppModel) {
    val typed = chat.text.text.toString()
    chat.editing?.let { q ->
        chat.stopEditing()
        if (typed != q.text) app.editQueued(q.id, typed, chat.ref)
        return
    }
    val media = chat.media
    // The copies are deleted once the act is done, or come back here.
    chat.media = emptyList()
    chat.text.clearText()
    app.act(ActKind.Prompt(typed, media.map { it.sent }), chat.ref, label = "Prompt", media = media)
}

@OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun PromptRow(chat: ChatState, app: AppModel, field: FocusRequester) {
    val c = Oxide.colors
    val focus = LocalFocusManager.current
    val scope = rememberCoroutineScope()
    val context = LocalContext.current.applicationContext
    val editing = chat.editing
    val add = { uris: List<android.net.Uri>, failed: Message ->
        if (uris.size > ComposerMedia.MOST - chat.media.size) {
            app.message = Message(
                "Too many pictures", "A message carries at most ${ComposerMedia.MOST} pictures and videos.")
        }
        for (uri in uris.take(maxOf(0, ComposerMedia.MOST - chat.media.size))) {
            scope.launch {
                val m = ComposerMedia.load(context, uri)
                when {
                    m == null -> app.message = failed
                    // Others may have been added meanwhile.
                    chat.media.size < ComposerMedia.MOST -> chat.media += m
                    else -> m.discard()
                }
            }
        }
    }
    val unread = "That picture or video couldn't be read."
    val many = rememberLauncherForActivityResult(PickMultipleVisualMedia(ComposerMedia.MOST)) {
        add(it, Message("Couldn't add it", unread))
    }
    val one = rememberLauncherForActivityResult(PickVisualMedia()) {
        add(listOfNotNull(it), Message("Couldn't add it", unread))
    }
    // Pasted pictures and videos, and those from the keyboard, join those
    // picked. Text wins, as on the desktop (D-285); and a queued message keeps
    // the attachments it has.
    val takes by rememberUpdatedState(editing == null)
    val receive = remember {
        androidx.compose.foundation.content.ReceiveContentListener { content ->
            val media = content.hasMediaType(MediaType.Image) || content.hasMediaType(MediaType("video/*"))
            if (!takes || !media || content.hasMediaType(MediaType.PlainText)) return@ReceiveContentListener content
            val uris = mutableListOf<android.net.Uri>()
            val rest = content.consume { item -> item.uri?.let { uris += it } != null }
            if (uris.isNotEmpty()) add(uris, Message("Couldn't paste it", unread))
            rest
        }
    }
    // Stop brings its own gap, so the field slides over as it goes.
    Row(verticalAlignment = Alignment.Bottom) {
        // Its turn is still under way while it waits for an answer.
        AnimatedVisibility(
            app.isWorking(chat.ref), enter = expandHorizontally() + fadeIn(), exit = shrinkHorizontally() + fadeOut(),
        ) {
            FilledTonalIconButton(
                { app.act(ActKind.Stop, chat.ref, label = "Stop") },
                IconButtonDefaults.shapes(),
                Modifier.padding(end = 8.dp).size(56.dp).semantics { contentDescription = "Stop" },
                enabled = app.canAct && !app.isPending(chat.ref),
                colors = IconButtonDefaults.filledTonalIconButtonColors(containerColor = c.scheme.errorContainer, contentColor = c.scheme.onErrorContainer),
            ) { Sign(R.drawable.sym_stop, 26.dp) }
        }
        Surface(
            Modifier.weight(1f), OxideShape.card, c.card, c.text,
        ) {
            Column(Modifier.animateContentSize()) {
                if (editing != null) EditingQueued(editing.attached.toInt()) {
                    chat.stopEditing()
                    focus.clearFocus()
                } else if (chat.media.isNotEmpty()) ComposerMediaRow(chat)
                Row(Modifier.padding(4.dp), verticalAlignment = Alignment.Bottom) {
                    ToolButton(
                        "Add pictures or videos",
                        {
                            val both = PickVisualMedia.ImageAndVideo
                            val left = ComposerMedia.MOST - chat.media.size
                            if (left > 1) many.launch(PickVisualMediaRequest(both, left))
                            else one.launch(PickVisualMediaRequest(both))
                        },
                        enabled = editing == null && chat.media.size < ComposerMedia.MOST,
                    ) { Sign(R.drawable.sym_add) }
                    BasicTextField(
                        chat.text,
                        Modifier.weight(1f).contentReceiver(receive).focusRequester(field)
                            .semantics { contentDescription = "Describe a task" },
                        textStyle = Oxide.body.copy(color = c.text),
                        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                        lineLimits = TextFieldLineLimits.MultiLine(1, 6),
                        cursorBrush = SolidColor(c.accent),
                        decorator = { inner ->
                            Box(Modifier.heightIn(min = 48.dp).padding(vertical = 12.dp), Alignment.CenterStart) {
                                if (chat.text.text.isEmpty()) Text("Describe a task", color = c.textSecondary)
                                inner()
                            }
                        })
                    val hasText = chat.text.text.isNotBlank() || (editing == null && chat.media.isNotEmpty())
                    Box(Modifier.size(48.dp), Alignment.Center) {
                        androidx.compose.animation.AnimatedVisibility(
                            hasText, enter = scaleIn() + fadeIn(), exit = scaleOut() + fadeOut(),
                        ) {
                            FilledIconButton(
                                {
                                    send(chat, app)
                                    focus.clearFocus()
                                },
                                IconButtonDefaults.shapes(),
                                Modifier.size(48.dp)
                                    .semantics { contentDescription = if (editing == null) "Send" else "Save" },
                                enabled = app.canAct,
                            ) { Sign(R.drawable.sym_send) }
                        }
                    }
                }
            }
        }
    }
}

/**
 * The chosen pictures and videos above the composer's field, each with a
 * button that removes it.
 */
@Composable
private fun ComposerMediaRow(chat: ChatState) {
    Row(
        Modifier.horizontalScroll(rememberScrollState()).padding(start = 10.dp, end = 10.dp, top = 10.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        for (m in chat.media) {
            Box(Modifier.size(72.dp).clip(OxideShape.box).background(Oxide.colors.chosen)) {
                m.thumbnail?.let {
                    Image(
                        it, if (m.isVideo) "Video" else "Picture", Modifier.fillMaxSize(),
                        contentScale = ContentScale.Crop)
                }
                if (m.isVideo) PlayBadge(24.dp, Modifier.align(Alignment.BottomStart).padding(4.dp))
                Box(
                    Modifier.align(Alignment.TopEnd).offset(6.dp, (-6).dp).size(40.dp).clip(CircleShape)
                        .clickable(onClickLabel = "Remove") {
                            m.discard()
                            chat.media = chat.media.filter { it !== m }
                        }
                        .semantics { contentDescription = "Remove" },
                    Alignment.Center,
                ) {
                    Box(Modifier.size(22.dp).background(Color.Black.copy(alpha = 0.6f), CircleShape), Alignment.Center) {
                        Sign(R.drawable.sym_close, 14.dp, tint = Color.White)
                    }
                }
            }
        }
    }
}

/** Over the field while it holds a queued message's text. */
@Composable
private fun EditingQueued(attached: Int, cancel: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Text(
            "Editing", Modifier.semantics { contentDescription = "Editing queued message" },
            style = Oxide.smallMedium)
        Text(
            when (attached) {
                0 -> ""
                1 -> "1 attachment kept"
                else -> "$attached attachments kept"
            },
            Modifier.weight(1f), style = Oxide.small, color = Oxide.colors.textSecondary, maxLines = 1,
            overflow = TextOverflow.Ellipsis)
        ToolButton("Cancel editing", cancel) { Sign(R.drawable.sym_close, 18.dp) }
    }
}

// MARK: Model and mode

/**
 * The session's model and permission mode, as under the desktop composer's
 * field: each a menu of what this phone may choose.
 */
@Composable
private fun ChoicesRow(ref: SessionRef, app: AppModel) {
    val offered = app.choices[ref] ?: return
    val model = offered.model?.takeIf { app.scopes.prompt }
    val mode = offered.mode?.takeIf { app.scopes.modes }
    if (model == null && mode == null) return
    val enabled = app.canAct && !app.isChoosing(ref)
    Row(
        Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp), Arrangement.spacedBy(8.dp),
    ) {
        if (model != null) ChoiceMenu(model, "Model", enabled) { app.setModel(it, ref) }
        if (mode != null) ChoiceMenu(mode, "Permission mode", enabled) { app.setMode(it, ref) }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ChoiceMenu(choices: Choices, label: String, enabled: Boolean, pick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        FilledTonalButton(
            { open = true }, ButtonDefaults.shapes(),
            Modifier.heightIn(min = 36.dp).semantics {
                contentDescription = label
                stateDescription = choices.name
            },
            enabled, contentPadding = PaddingValues(start = 16.dp, end = 10.dp),
        ) {
            Text(choices.name, style = Oxide.smallMedium, maxLines = 1)
            Sign(R.drawable.sym_down, 18.dp, Modifier.padding(start = 2.dp))
        }
        DropdownMenu(open, { open = false }, Modifier.widthIn(max = 320.dp), shape = OxideShape.menu) {
            for (o in choices.options) {
                ChoiceItem(o.name, o.id == choices.current, o.description) {
                    open = false
                    if (o.id != choices.current) pick(o.id)
                }
            }
        }
    }
}

// MARK: The queue

/**
 * The prompts waiting for the agent to be done: a line each, the next first,
 * with what can be done about it (D-1797977746).
 */
@Composable
private fun QueuedPrompts(chat: ChatState, app: AppModel, edit: (QueuedPrompt) -> Unit) {
    val queue = app.queues[chat.ref]?.takeIf { it.prompts.isNotEmpty() } ?: return
    Surface(Modifier.fillMaxWidth(), OxideShape.card, Oxide.colors.scheme.surfaceContainerLow, Oxide.colors.text) {
        // About three and a half lines, so that a longer queue shows it
        // scrolls.
        Column(Modifier.heightIn(max = 168.dp).verticalScroll(rememberScrollState()).animateContentSize()) {
            for (q in queue.prompts) QueuedRow(q, chat, app, edit)
            if (queue.more > 0) {
                Text(
                    "and ${queue.more} more", Modifier.padding(start = 40.dp, bottom = 10.dp),
                    style = Oxide.caption, color = Oxide.colors.textSecondary)
            }
        }
    }
}

@Composable
private fun QueuedRow(q: QueuedPrompt, chat: ChatState, app: AppModel, edit: (QueuedPrompt) -> Unit) {
    val c = Oxide.colors
    val key = "queued:${q.id}"
    // Shown whole, not only its first line.
    val whole = key in chat.open
    Row(Modifier.background(if (chat.editing?.id == q.id) c.chosen else Color.Transparent)) {
        Row(
            Modifier.weight(1f)
                .clickable(onClickLabel = if (whole) "Show its first line" else "Show all of it") {
                    if (!chat.open.remove(key)) chat.open.add(key)
                }
                .semantics(mergeDescendants = true) {}
                .padding(start = 16.dp, top = 14.dp, bottom = 14.dp, end = if (app.scopes.prompt) 0.dp else 16.dp),
            Arrangement.spacedBy(8.dp),
        ) {
            Sign(R.drawable.sym_queued, 16.dp, Modifier.padding(top = 2.dp))
            Text(
                if (whole) q.text + (if (q.truncated) "…" else "") else q.firstLine,
                Modifier.weight(1f).semantics { contentDescription = "Queued: ${q.text}" },
                style = Oxide.small, maxLines = if (whole) Int.MAX_VALUE else 1, overflow = TextOverflow.Ellipsis)
            if (q.attached > 0u) Text("+${q.attached}", style = Oxide.small, color = c.textSecondary)
        }
        if (!app.scopes.prompt) return@Row
        Box {
            var open by remember { mutableStateOf(false) }
            ToolButton(
                "Queued message's actions", { open = true }, enabled = app.canAct && !app.isChanging(q.id),
            ) { Sign(R.drawable.sym_more, 20.dp, tint = c.textSecondary) }
            DropdownMenu(open, { open = false }, shape = OxideShape.menu) {
                DropdownMenuItem({ Text("Edit") }, {
                    open = false
                    edit(q)
                }, enabled = !q.truncated)
                if (app.isWorking(chat.ref)) {
                    DropdownMenuItem(
                        {
                            Column {
                                Text("Send Now")
                                Text("Stops what the agent is doing", style = Oxide.caption, color = c.textSecondary)
                            }
                        },
                        {
                            open = false
                            app.sendQueued(q, chat.ref)
                        })
                }
                DropdownMenuItem({ Text("Remove", color = c.error) }, {
                    open = false
                    app.removeQueued(q, chat.ref)
                })
            }
        }
    }
}
