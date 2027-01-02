// What the Mac's Preview window shows: a picture of the preview, or what its
// build said, with the window's own controls (which preview, the device,
// Light or Dark, Refresh). The controls change the Mac's window and so need
// the `prompt` scope. A picture is taken when a preview has been built or
// changed from here; it isn't live, and is never stored.

package com.childishforces.oxide.companion.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LargeFlexibleTopAppBar
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.TopAppBarScrollBehavior
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.Preview
import com.childishforces.oxide.companion.core.PreviewChange
import com.childishforces.oxide.companion.core.PreviewState
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.name
import com.childishforces.oxide.companion.support.Device

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PreviewScreen(project: String, app: AppModel, back: () -> Unit) {
    DisposableEffect(project) {
        app.watchPreviews(true)
        onDispose { app.watchPreviews(false) }
    }
    val preview = app.previewOf(project)
    val canChange = app.canAct && !app.isChangingPreview(project)
    Scaffold(
        topBar = {
            ScreenBar(preview?.name ?: "Preview", back, Oxide.colors.shell) {
                if (preview != null && app.scopes.prompt) {
                    ToolButton("Refresh", { app.change(preview, PreviewChange.Refresh) }, enabled = canChange) {
                        Sign(R.drawable.sym_refresh, 24.dp, Modifier.alpha(if (canChange) 1f else 0.4f))
                    }
                }
            }
        },
        containerColor = Oxide.colors.shell,
        bottomBar = { if (preview != null) Controls(preview, app, canChange) },
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
            if (preview != null) {
                Stage(preview, app)
            } else {
                EmptyNote(
                    if (app.canAct) "Your Mac's Preview window isn't showing anything."
                    else "Your Mac can't be reached right now.")
            }
        }
    }
}

/** The bar of a screen over the list or the chat. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScreenBar(
    title: String, back: () -> Unit, color: Color = Oxide.colors.background, close: Boolean = false,
    actions: @Composable () -> Unit = {},
) {
    TopAppBar(
        title = { Text(title, style = Oxide.heading, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        navigationIcon = { BackButton(back, close) }, actions = { actions() },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = color, scrolledContainerColor = color))
}

/** One whose title is large until the screen is scrolled. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun LargeScreenBar(
    title: String, back: () -> Unit, scroll: TopAppBarScrollBehavior, color: Color, close: Boolean = false,
) {
    LargeFlexibleTopAppBar(
        title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        navigationIcon = { BackButton(back, close) },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = color, scrolledContainerColor = color),
        scrollBehavior = scroll)
}

@Composable
private fun BackButton(back: () -> Unit, close: Boolean) {
    ToolButton(if (close) "Cancel" else "Back", back) {
        Sign(if (close) R.drawable.sym_close else R.drawable.sym_back)
    }
}

@Composable
private fun Stage(preview: Preview, app: AppModel) {
    val state = preview.state
    if (state is PreviewState.Failed) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), Arrangement.spacedBy(8.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Sign(R.drawable.sym_error, tint = Oxide.colors.error)
                Text("The preview failed", style = Oxide.heading)
            }
            // The build's own words, all that were sent.
            androidx.compose.foundation.text.selection.SelectionContainer {
                Text(
                    state.message,
                    Modifier.fillMaxWidth().background(Oxide.colors.codeBlock, OxideShape.block).padding(14.dp, 12.dp),
                    style = Oxide.mono())
            }
        }
        return
    }
    val picture = app.pictures[preview.project]?.takeIf { it.file == preview.file }
    // An older one stays, faded, until the one of this state is here.
    val current = picture != null && picture.id == preview.picture?.id && state is PreviewState.Ready
    Box(Modifier.fillMaxSize(), Alignment.Center) {
        if (picture != null) {
            ZoomableImage(
                picture.image, "Picture of the preview ${preview.name}", Modifier.alpha(if (current) 1f else 0.4f),
                margin = 16.dp)
        }
        val step = when (state) {
            is PreviewState.Working -> state.step.ifEmpty { "Building…" }
            is PreviewState.Ready -> if (current) null else "Waiting for a picture…"
            else -> null
        }
        if (step != null) {
            Surface(shape = CircleShape, color = Oxide.colors.popup, shadowElevation = 2.dp) {
                Row(Modifier.padding(16.dp, 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    Spinner()
                    Text(step, style = Oxide.small)
                }
            }
        } else if (state is PreviewState.Idle) {
            EmptyNote("The preview isn't running. Refresh starts it.")
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Controls(preview: Preview, app: AppModel, enabled: Boolean) {
    Surface(
        shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp), color = Oxide.colors.row,
        contentColor = Oxide.colors.text,
    ) {
        Column(
            Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 20.dp, vertical = 16.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            Text(
                preview.file, style = Oxide.caption, color = Oxide.colors.textSecondary, maxLines = 1,
                overflow = TextOverflow.StartEllipsis)
            if (!app.scopes.prompt) {
                Note("This ${Device.name} isn't allowed to change the preview.")
                return@Column
            }
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp),
                Alignment.CenterVertically,
            ) {
                if (preview.previews.size > 1) {
                    Choose(preview.name, "Preview", enabled, preview.previews, preview.selected.toInt()) {
                        app.change(preview, PreviewChange.Select(it.toUInt()))
                    }
                }
                if (preview.devices.isNotEmpty()) {
                    val at = preview.devices.indexOfFirst { it.id == preview.device }
                    Choose(
                        preview.devices.getOrNull(at)?.name ?: "Device", "Device", enabled,
                        preview.devices.map { it.name }, at,
                    ) { app.change(preview, PreviewChange.Device(preview.devices[it].id)) }
                }
                ChoiceGroup(listOf("Light", "Dark"), if (preview.dark) 1 else 0, enabled) {
                    app.change(preview, PreviewChange.Appearance(it == 1))
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Choose(
    title: String, label: String, enabled: Boolean, names: List<String>, at: Int, pick: (Int) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        FilledTonalButton(
            { open = true }, ButtonDefaults.shapes(),
            Modifier.semantics {
                contentDescription = label
                stateDescription = title
            },
            enabled, contentPadding = PaddingValues(start = 16.dp, end = 12.dp),
        ) {
            Text(title, Modifier.widthIn(max = 160.dp).padding(end = 6.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Sign(R.drawable.sym_down, 18.dp)
        }
        DropdownMenu(open, { open = false }, shape = OxideShape.menu) {
            names.forEachIndexed { i, name ->
                ChoiceItem(name, i == at) {
                    open = false
                    if (i != at) pick(i)
                }
            }
        }
    }
}
