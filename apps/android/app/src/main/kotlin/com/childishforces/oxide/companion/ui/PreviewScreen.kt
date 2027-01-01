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
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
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
                        OxideIcon(R.drawable.ic_refresh, 22.dp, Modifier.alpha(if (canChange) 1f else 0.4f))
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
    title: String, back: () -> Unit, color: androidx.compose.ui.graphics.Color = Oxide.colors.background,
    close: Boolean = false, actions: @Composable () -> Unit = {},
) {
    TopAppBar(
        title = { Text(title, style = Oxide.heading, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        navigationIcon = {
            ToolButton(if (close) "Cancel" else "Back", back) {
                if (close) Sign(R.drawable.ic_close_small, 24.dp) else Sign(R.drawable.sym_back)
            }
        },
        actions = { actions() },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = color, scrolledContainerColor = color))
}

@Composable
private fun Stage(preview: Preview, app: AppModel) {
    val state = preview.state
    if (state is PreviewState.Failed) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), Arrangement.spacedBy(8.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                OxideIcon(R.drawable.ic_status_error, 18.dp)
                Text("The preview failed", style = Oxide.bodyBold)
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
    Surface(color = Oxide.colors.background, contentColor = Oxide.colors.text) {
        HorizontalDivider(color = Oxide.colors.border)
        Column(
            Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 16.dp, vertical = 12.dp),
            Arrangement.spacedBy(10.dp),
        ) {
            Text(
                preview.file, style = Oxide.caption, color = Oxide.colors.textGrey, maxLines = 1,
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
                SingleChoiceSegmentedButtonRow {
                    listOf("Light", "Dark").forEachIndexed { i, name ->
                        val dark = i == 1
                        SegmentedButton(
                            preview.dark == dark,
                            { if (preview.dark != dark) app.change(preview, PreviewChange.Appearance(dark)) },
                            SegmentedButtonDefaults.itemShape(i, 2), enabled = enabled, icon = {},
                        ) { Text(name) }
                    }
                }
            }
        }
    }
}

@Composable
private fun Choose(
    title: String, label: String, enabled: Boolean, names: List<String>, at: Int, pick: (Int) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        FilledTonalButton(
            { open = true },
            Modifier.semantics {
                contentDescription = label
                stateDescription = title
            },
            enabled, contentPadding = PaddingValues(start = 16.dp, end = 12.dp),
        ) {
            Text(title, Modifier.widthIn(max = 160.dp).padding(end = 6.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            OxideIcon(R.drawable.ic_chevron_down, 14.dp)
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
