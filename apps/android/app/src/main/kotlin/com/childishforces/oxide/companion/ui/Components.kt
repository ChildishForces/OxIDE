// What the app's screens share.

package com.childishforces.oxide.companion.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.SessionState

/** A grey note: "Answered “Allow” from my phone", what the Mac says. */
@Composable
fun Note(text: String, modifier: Modifier = Modifier, align: TextAlign = TextAlign.Start) {
    SelectionContainer(modifier) {
        Text(text, style = Oxide.small, color = Oxide.colors.textGrey, textAlign = align)
    }
}

/** A note alone in the middle of a screen. */
@Composable
fun EmptyNote(text: String) {
    Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
        Note(text, align = TextAlign.Center)
    }
}

@Composable
fun Spinner(size: Dp = 18.dp, modifier: Modifier = Modifier) {
    CircularProgressIndicator(modifier.size(size), strokeWidth = if (size > 24.dp) 4.dp else 2.dp)
}

/** An act on its way. */
@Composable
fun Sending(modifier: Modifier = Modifier) {
    Row(modifier, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Spinner()
        Text("Sending…", style = Oxide.small, color = Oxide.colors.textGrey)
    }
}

/** A card's button: filled when it's the default one, else tonal. */
@Composable
fun CardButton(
    text: String, primary: Boolean = false, enabled: Boolean = true, modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val label: @Composable () -> Unit = {
        Text(text, style = Oxide.smallMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    val padding = PaddingValues(horizontal = 18.dp, vertical = 10.dp)
    if (primary) {
        Button(onClick, modifier, enabled, contentPadding = padding) { label() }
    } else {
        FilledTonalButton(onClick, modifier, enabled, contentPadding = padding) { label() }
    }
}

/** A card: edged in the accent when it asks for an answer. */
@Composable
fun OxideCard(
    modifier: Modifier = Modifier, asks: Boolean = false, color: Color = Oxide.colors.card,
    padding: PaddingValues = PaddingValues(horizontal = 20.dp, vertical = 16.dp),
    spacing: Dp = 14.dp, content: @Composable ColumnScope.() -> Unit,
) {
    Surface(
        modifier.fillMaxWidth(), OxideShape.card, color, Oxide.colors.text,
        border = BorderStroke(1.dp, if (asks) Oxide.colors.accent else Oxide.colors.borderStrong),
    ) {
        Column(Modifier.padding(padding), Arrangement.spacedBy(spacing), content = content)
    }
}

/** A button that's only an icon, saying what it does when it's held. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ToolButton(
    label: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
    icon: @Composable () -> Unit,
) {
    TooltipBox(
        TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Below),
        { PlainTooltip { Text(label) } }, rememberTooltipState(), modifier,
    ) {
        IconButton(onClick, Modifier.semantics { contentDescription = label }, enabled) { icon() }
    }
}

/** One of a menu's choices, the current one checked. */
@Composable
fun ChoiceItem(name: String, on: Boolean, description: String? = null, onClick: () -> Unit) {
    DropdownMenuItem(
        text = {
            Column(Modifier.padding(vertical = if (description != null) 6.dp else 0.dp)) {
                Text(name, style = Oxide.body)
                if (description != null) {
                    Text(description, style = Oxide.caption, color = Oxide.colors.textSecondary)
                }
            }
        },
        onClick = onClick,
        modifier = Modifier.semantics { selected = on },
        trailingIcon = if (on) ({ Sign(R.drawable.sym_check, 20.dp, tint = Oxide.colors.checked) }) else null)
}

/** What couldn't be done, or was. */
@Composable
fun MessageDialog(title: String, text: String, done: () -> Unit) {
    AlertDialog(
        onDismissRequest = done, title = { Text(title) }, text = { Text(text, style = Oxide.small) },
        confirmButton = { TextButton(done) { Text("OK") } })
}

/**
 * An agent's icon from the desktop (each agent's crate draws its own), by its
 * name; the agents' icon when it's none OxIDE knows.
 */
@DrawableRes
fun agentIcon(agent: String): Int {
    val a = agent.lowercase()
    return when {
        "claude" in a -> R.drawable.ic_agent_claude
        "codex" in a -> R.drawable.ic_agent_codex
        "gemini" in a -> R.drawable.ic_agent_gemini
        "opencode" in a -> R.drawable.ic_agent_opencode
        else -> R.drawable.ic_tool_window_agents
    }
}

/**
 * A spinner takes the agent's icon's place while the session works, and a dot
 * sits on it while it waits.
 */
@Composable
fun AgentIcon(agent: String, state: SessionState = SessionState.IDLE, size: Dp = 20.dp, modifier: Modifier = Modifier) {
    Box(modifier.size(size)) {
        if (state == SessionState.WORKING) Spinner(size) else OxideIcon(agentIcon(agent), size)
        if (state == SessionState.WAITING) AttentionDot(Oxide.colors.background)
    }
}

/** On an icon's corner: something waits for the user. */
@Composable
fun androidx.compose.foundation.layout.BoxScope.AttentionDot(on: Color) {
    Box(
        Modifier.align(Alignment.TopEnd).offset(4.dp, (-4).dp).size(11.dp)
            .background(on, CircleShape).padding(1.5.dp)
            .background(Oxide.colors.attention, CircleShape))
}
