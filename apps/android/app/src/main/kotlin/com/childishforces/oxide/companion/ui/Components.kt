// What the app's screens share.

package com.childishforces.oxide.companion.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.ContainedLoadingIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.material3.toShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.graphics.shapes.RoundedPolygon
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.SessionState

/** A quiet note: "Answered “Allow” from my phone", what the Mac says. */
@Composable
fun Note(text: String, modifier: Modifier = Modifier, align: TextAlign = TextAlign.Start) {
    SelectionContainer(modifier) {
        Text(text, style = Oxide.small, color = LocalContentColor.current.copy(alpha = 0.75f), textAlign = align)
    }
}

/** A note alone in the middle of a screen. */
@Composable
fun EmptyNote(text: String) {
    Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
        Note(text, align = TextAlign.Center)
    }
}

/** Material's loading indicator: a shape that keeps turning into another. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun Spinner(size: Dp = 22.dp, modifier: Modifier = Modifier, color: Color = Oxide.colors.accent) {
    LoadingIndicator(modifier.size(size), color)
}

/** A sign on one of Material's shapes. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ShapedSign(
    polygon: RoundedPolygon, size: Dp, color: Color, modifier: Modifier = Modifier,
    content: @Composable BoxScope.() -> Unit,
) {
    Box(modifier.size(size).background(color, polygon.toShape()), Alignment.Center, content = content)
}

/** An act on its way. */
@Composable
fun Sending(modifier: Modifier = Modifier) {
    Row(modifier, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Spinner()
        Text("Sending…", style = Oxide.small)
    }
}

/**
 * A card's button: filled when it's the default one, else tonal. Its corners
 * tighten as it's pressed. [asks]: on a card that asks for an answer.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun CardButton(
    text: String, primary: Boolean = false, enabled: Boolean = true, modifier: Modifier = Modifier,
    asks: Boolean = false, onClick: () -> Unit,
) {
    val s = Oxide.colors.scheme
    val colors = when {
        primary && asks -> ButtonDefaults.buttonColors(s.onTertiaryContainer, s.tertiaryContainer)
        primary -> ButtonDefaults.buttonColors()
        asks -> ButtonDefaults.buttonColors(s.onTertiaryContainer.copy(alpha = 0.12f), s.onTertiaryContainer)
        else -> ButtonDefaults.filledTonalButtonColors()
    }
    Button(
        onClick, ButtonDefaults.shapes(), modifier.heightIn(min = 48.dp), enabled, colors,
        contentPadding = PaddingValues(horizontal = 22.dp, vertical = 12.dp),
    ) { Text(text, style = Oxide.smallBold, maxLines = 1, overflow = TextOverflow.Ellipsis) }
}

/** A few choices joined in one control, the chosen one rounder. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ChoiceGroup(
    names: List<String>, at: Int, enabled: Boolean, modifier: Modifier = Modifier, fill: Boolean = false,
    pick: (Int) -> Unit,
) {
    Row(modifier.selectableGroup(), Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
        names.forEachIndexed { i, name ->
            ToggleButton(
                i == at, { if (i != at) pick(i) },
                (if (fill) Modifier.weight(1f) else Modifier).semantics { role = Role.RadioButton },
                enabled = enabled,
                shapes = when (i) {
                    0 -> ButtonGroupDefaults.connectedLeadingButtonShapes()
                    names.lastIndex -> ButtonGroupDefaults.connectedTrailingButtonShapes()
                    else -> ButtonGroupDefaults.connectedMiddleButtonShapes()
                },
            ) { Text(name, maxLines = 1) }
        }
    }
}

/**
 * A card. One that asks for an answer is in the palette's third color, which
 * nothing else on the screen is.
 */
@Composable
fun OxideCard(
    modifier: Modifier = Modifier, asks: Boolean = false, color: Color = Oxide.colors.card,
    padding: PaddingValues = PaddingValues(20.dp), spacing: Dp = 16.dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    val s = Oxide.colors.scheme
    Surface(
        modifier.fillMaxWidth(), OxideShape.card, if (asks) s.tertiaryContainer else color,
        if (asks) s.onTertiaryContainer else s.onSurface,
    ) { Column(Modifier.padding(padding), Arrangement.spacedBy(spacing), content = content) }
}

/** A button that's only an icon, saying what it does when it's held. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun ToolButton(
    label: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
    icon: @Composable () -> Unit,
) {
    TooltipBox(
        TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Below),
        { PlainTooltip { Text(label) } }, rememberTooltipState(), modifier,
    ) {
        IconButton(
            onClick, IconButtonDefaults.shapes(), Modifier.semantics { contentDescription = label }, enabled,
        ) { icon() }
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
        trailingIcon = if (on) ({ Sign(R.drawable.sym_check, 20.dp, tint = Oxide.colors.accent) }) else null)
}

/** What couldn't be done, or was. */
@Composable
fun MessageDialog(title: String, text: String, done: () -> Unit) {
    AlertDialog(
        onDismissRequest = done, title = { Text(title, style = Oxide.title) }, text = { Text(text, style = Oxide.small) },
        confirmButton = { TextButton(done) { Text("OK") } })
}

/**
 * An agent's own logo (each agent's crate draws it), by its name; a sign for
 * agents when it's none OxIDE knows.
 */
@Composable
fun AgentLogo(agent: String, size: Dp, modifier: Modifier = Modifier) {
    val a = agent.lowercase()
    val logo = when {
        "claude" in a -> R.drawable.ic_agent_claude
        "codex" in a -> R.drawable.ic_agent_codex
        "gemini" in a -> R.drawable.ic_agent_gemini
        "opencode" in a -> R.drawable.ic_agent_opencode
        else -> return Sign(R.drawable.sym_agents, size, modifier)
    }
    Image(painterResource(logo), contentDescription = null, modifier.size(size))
}

/**
 * A session's agent, on a shape that says what it's doing: the loading
 * indicator takes its place while it works, and it's on a burst while it
 * waits for the user, so the two are told apart without color.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AgentIcon(agent: String, state: SessionState = SessionState.IDLE, size: Dp = 44.dp) {
    val s = Oxide.colors.scheme
    val (shape, color, on) = when (state) {
        SessionState.WORKING -> return ContainedLoadingIndicator(
            Modifier.size(size), s.primaryContainer, s.onPrimaryContainer)
        SessionState.WAITING -> Triple(MaterialShapes.SoftBurst, s.tertiaryContainer, s.onTertiaryContainer)
        SessionState.FAILED -> Triple(MaterialShapes.Cookie4Sided, s.errorContainer, s.onErrorContainer)
        SessionState.IDLE -> Triple(MaterialShapes.Circle, s.surfaceContainerHighest, s.onSurfaceVariant)
    }
    ShapedSign(shape, size, color) {
        CompositionLocalProvider(LocalContentColor provides on) { AgentLogo(agent, size * 0.5f) }
    }
}

