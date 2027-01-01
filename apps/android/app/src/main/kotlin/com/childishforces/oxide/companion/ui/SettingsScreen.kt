// The paired Macs (choose one, pair another, forget one) and the app's
// acknowledgments.

package com.childishforces.oxide.companion.ui

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.ListItemShapes
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedListItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.core.formatFingerprint
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.Navigator
import com.childishforces.oxide.companion.model.Screen
import com.childishforces.oxide.companion.security.StoredMac
import com.childishforces.oxide.companion.support.Device
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SettingsScreen(app: AppModel, nav: Navigator) {
    var forgetting by remember { mutableStateOf<StoredMac?>(null) }
    val c = Oxide.colors
    val scroll = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
    Scaffold(
        Modifier.nestedScroll(scroll.nestedScrollConnection),
        topBar = { LargeScreenBar("Settings", nav::back, scroll, c.shell) }, containerColor = c.shell,
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding), Alignment.TopCenter) {
            Column(
                Modifier.widthIn(max = COLUMN).fillMaxWidth().verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp),
                Arrangement.spacedBy(ListItemDefaults.SegmentedGap),
            ) {
                SectionTitle("Paired Macs")
                app.macs.forEachIndexed { i, mac ->
                    MacRow(mac, mac.id == app.selected, rowShapes(i, app.macs.size + 1), { app.select(mac.id) }) { forgetting = mac }
                }
                SegmentedListItem(
                    onClick = nav::pair, shapes = rowShapes(app.macs.size, app.macs.size + 1),
                    leadingContent = {
                        ShapedSign(MaterialShapes.Circle, 44.dp, c.scheme.primaryContainer) {
                            Sign(R.drawable.sym_add, tint = c.scheme.onPrimaryContainer)
                        }
                    },
                    verticalAlignment = Alignment.CenterVertically, colors = rowColors(), contentPadding = ROW,
                ) { Text("Pair Another Mac", style = Oxide.bodyMedium) }
                Text(
                    "Forgetting a Mac erases this ${Device.name}'s keys and saved transcripts for it. Remove the ${Device.name} on the Mac too, in Settings ▸ Tools ▸ Mobile Devices.",
                    Modifier.padding(horizontal = 8.dp, vertical = 8.dp), style = Oxide.small, color = c.textSecondary)
                SectionTitle("About")
                SegmentedListItem(
                    onClick = { nav.show(Screen.Acknowledgments) }, shapes = rowShapes(0, 1),
                    trailingContent = { Sign(R.drawable.sym_next) },
                    verticalAlignment = Alignment.CenterVertically, colors = rowColors(), contentPadding = ROW,
                ) { Text("Acknowledgments", style = Oxide.bodyMedium) }
            }
        }
    }
    forgetting?.let { mac ->
        AlertDialog(
            { forgetting = null }, title = { Text("Forget ${mac.name}?", style = Oxide.title) },
            text = {
                Text(
                    "This ${Device.name}'s keys and saved transcripts for it are erased. To use it again, pair again.",
                    style = Oxide.small)
            },
            confirmButton = {
                TextButton({
                    forgetting = null
                    app.forget(mac.id)
                }) { Text("Forget", color = c.error) }
            },
            dismissButton = { TextButton({ forgetting = null }) { Text("Cancel") } })
    }
}

private val ROW = PaddingValues(horizontal = 16.dp, vertical = 14.dp)

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun rowColors() = ListItemDefaults.segmentedColors(containerColor = Oxide.colors.row)

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun MacRow(mac: StoredMac, on: Boolean, shapes: ListItemShapes, choose: () -> Unit, forget: () -> Unit) {
    val c = Oxide.colors
    SegmentedListItem(
        selected = on, onClick = choose, shapes = shapes,
        modifier = Modifier.semantics { role = Role.RadioButton },
        leadingContent = {
            ShapedSign(
                if (on) MaterialShapes.Cookie9Sided else MaterialShapes.Circle, 44.dp,
                if (on) c.accent else c.fill,
            ) {
                Sign(
                    if (on) R.drawable.sym_check else R.drawable.sym_computer,
                    tint = if (on) c.scheme.onPrimary else c.textSecondary)
            }
        },
        trailingContent = {
            Box {
                var open by remember { mutableStateOf(false) }
                ToolButton("${mac.name}'s actions", { open = true }) { Sign(R.drawable.sym_more) }
                DropdownMenu(open, { open = false }, shape = OxideShape.menu) {
                    DropdownMenuItem({ Text("Forget", color = c.error) }, {
                        open = false
                        forget()
                    })
                }
            }
        },
        supportingContent = {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(formatFingerprint(mac.fingerprint).take(19) + "…", style = Oxide.mono(12f))
                Text("Last reached ${ago(mac.lastReached)}", style = Oxide.caption)
            }
        },
        verticalAlignment = Alignment.CenterVertically, colors = rowColors(), contentPadding = ROW,
    ) { Text(mac.name, style = Oxide.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) }
}

private fun ago(t: Long): String {
    val now = System.currentTimeMillis()
    if (now - t < DateUtils.MINUTE_IN_MILLIS) return "now"
    return DateUtils.getRelativeTimeSpanString(t, now, DateUtils.MINUTE_IN_MILLIS).toString()
}

@Composable
fun AcknowledgmentsScreen(back: () -> Unit) {
    val context = LocalContext.current
    val text by produceState<List<String>>(emptyList()) {
        value = withContext(Dispatchers.IO) {
            runCatching { context.assets.open("THIRD-PARTY-NOTICES.txt").bufferedReader().readLines() }
                .getOrDefault(listOf("The third-party notices are missing from this build."))
                // A few lines at a time: the whole is too long to lay out.
                .chunked(40).map { it.joinToString("\n") }
        }
    }
    Scaffold(topBar = { ScreenBar("Acknowledgments", back) }, containerColor = Oxide.colors.background) { padding ->
        SelectionContainer {
            LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp), contentPadding = padding) {
                items(text) { Text(it, style = Oxide.mono(11f), color = Oxide.colors.text) }
            }
        }
    }
}
