// New Session: an agent session started on the Mac, in one of its open or
// recent projects (one that isn't open opens in a window of its own), with
// one of the agents that can start there, and a first prompt if there is one.
// The Mac opens it behind the tab it shows; the app opens it here once the
// agent has started it, and the prompt goes to it as one sent from the
// composer would (ADR 0026: the `prompt` scope; the Mac still refuses a
// session in a mode that skips approvals).

package com.childishforces.oxide.companion.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ExposedDropdownMenu
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.NewSession

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun NewSessionScreen(app: AppModel, back: () -> Unit) {
    // The last start's choices, if it didn't go.
    val last = remember { app.newSession }
    var projectId by rememberSaveable { mutableStateOf(last?.project.orEmpty()) }
    var agentId by rememberSaveable { mutableStateOf(last?.agent.orEmpty()) }
    var worktree by rememberSaveable { mutableStateOf(last?.worktree ?: false) }
    var prompt by rememberSaveable { mutableStateOf(last?.prompt.orEmpty()) }
    DisposableEffect(Unit) {
        app.startScreenOpen = true
        onDispose {
            app.startScreenOpen = false
            app.startFailure = null
        }
    }
    val focus = LocalFocusManager.current
    val startable = app.startable
    // The project or the agent chosen may be gone: then the first.
    val project = startable.firstOrNull { it.id == projectId } ?: startable.firstOrNull()
    val agent = project?.agents?.firstOrNull { it.id == agentId } ?: project?.agents?.firstOrNull()
    val starting = app.isStarting
    // Until it has started, or hasn't.
    BackHandler(starting) {}

    val scroll = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
    Scaffold(
        Modifier.nestedScroll(scroll.nestedScrollConnection).imePadding(),
        topBar = {
            LargeScreenBar("New Session", { if (!starting) back() }, scroll, Oxide.colors.background, close = true)
        },
        bottomBar = {
            Box(
                Modifier.fillMaxWidth().windowInsetsPadding(Insets.bottom.union(Insets.sides)).padding(20.dp, 12.dp),
                Alignment.Center,
            ) {
                Button(
                    {
                        focus.clearFocus()
                        if (project != null && agent != null) {
                            app.start(NewSession(project.id, agent.id, worktree && project.worktrees, prompt))
                        }
                    },
                    ButtonDefaults.shapesFor(64.dp), Modifier.widthIn(max = 600.dp).fillMaxWidth().height(64.dp),
                    enabled = !starting && app.canStart && agent != null,
                ) {
                    if (starting) Spinner(32.dp) else Text("Start", style = Oxide.heading)
                }
            }
        },
        containerColor = Oxide.colors.background,
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding), Alignment.TopCenter) {
            Column(
                Modifier.widthIn(max = 640.dp).fillMaxWidth().verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 12.dp),
                Arrangement.spacedBy(20.dp),
            ) {
                app.startFailure?.let { why ->
                    OxideCard(
                        Modifier.semantics { liveRegion = LiveRegionMode.Assertive },
                        color = Oxide.colors.scheme.errorContainer, spacing = 6.dp,
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            Sign(R.drawable.sym_error, tint = Oxide.colors.error)
                            Text("Not started", style = Oxide.bodyBold, color = Oxide.colors.scheme.onErrorContainer)
                        }
                        Text(why, style = Oxide.small, color = Oxide.colors.scheme.onErrorContainer)
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Pick("Project", project?.name.orEmpty(), startable.map { it.name }, !starting) {
                        projectId = startable[it].id
                    }
                    val agents = project?.agents.orEmpty()
                    Pick(
                        "Agent", agent?.name.orEmpty(), agents.map { it.name }, !starting, agents = true,
                    ) { agentId = agents[it].id }
                    Help("It opens on your Mac too, in a tab behind the one you're working in. A project that isn't open there opens in a new window.")
                }
                // The Mac's choice above a new session's prompt, where the
                // Mac offers it (the project is in a repository).
                if (project?.worktrees == true) {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("Works in", Modifier.semantics { heading() }, style = Oxide.smallBold)
                        ChoiceGroup(
                            listOf("Local", "New Worktree"), if (worktree) 1 else 0, !starting, Modifier.fillMaxWidth(),
                            fill = true,
                        ) { worktree = it == 1 }
                        Help(
                            if (worktree) "On a new branch from your Mac's current commit, in a folder of its own: your working copy isn't touched."
                            else "In the project's folder on your Mac, with your working copy.")
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        prompt, { prompt = it }, Modifier.fillMaxWidth(), enabled = !starting, textStyle = Oxide.body,
                        label = { Text("Prompt") }, placeholder = { Text("What should the agent do? (optional)") },
                        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences), minLines = 3, maxLines = 10,
                        shape = OxideShape.box)
                    Help("Sent once the agent has started the session. Leave it empty to write it in the session.")
                }
                if (starting) {
                    Row(
                        Modifier.semantics { liveRegion = LiveRegionMode.Polite }, Arrangement.spacedBy(8.dp),
                        Alignment.CenterVertically,
                    ) {
                        Spinner()
                        Text(
                            "Starting ${agent?.name ?: "the agent"} on ${app.macName ?: "your Mac"}…", style = Oxide.small,
                            color = Oxide.colors.textSecondary)
                    }
                }
            }
        }
    }
    // What was chosen last is chosen still, as projects come and go.
    LaunchedEffect(project?.id) { if (projectId.isEmpty()) projectId = project?.id.orEmpty() }
}

@Composable
private fun Help(text: String) =
    Text(text, Modifier.padding(horizontal = 4.dp), style = Oxide.caption, color = Oxide.colors.textSecondary)

/** A field whose value is picked from a menu. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Pick(
    label: String, value: String, choices: List<String>, enabled: Boolean, agents: Boolean = false,
    pick: (Int) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(open, { if (enabled) open = it }) {
        OutlinedTextField(
            value, {}, Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
            enabled = enabled, readOnly = true, singleLine = true, textStyle = Oxide.body, label = { Text(label) },
            leadingIcon = if (agents && value.isNotEmpty()) ({ AgentLogo(value, 22.dp) }) else null,
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) }, shape = OxideShape.box)
        ExposedDropdownMenu(open, { open = false }, shape = OxideShape.menu) {
            choices.forEachIndexed { i, name ->
                DropdownMenuItem(
                    { Text(name) },
                    {
                        open = false
                        pick(i)
                    },
                    leadingIcon = if (agents) ({ AgentLogo(name, 22.dp) }) else null)
            }
        }
    }
}
