// The paired Macs (choose one, pair another, forget one) and the app's
// acknowledgments.

package com.childishforces.oxide.companion.ui

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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

@Composable
fun SettingsScreen(app: AppModel, nav: Navigator) {
    var forgetting by remember { mutableStateOf<StoredMac?>(null) }
    val c = Oxide.colors
    Scaffold(topBar = { ScreenBar("Settings", nav::back, c.shell) }, containerColor = c.shell) { padding ->
        Box(Modifier.fillMaxSize().padding(padding), Alignment.TopCenter) {
            Column(
                Modifier.widthIn(max = COLUMN).fillMaxWidth().verticalScroll(rememberScrollState())
                    .padding(horizontal = 12.dp),
                Arrangement.spacedBy(2.dp),
            ) {
                SectionTitle("Paired Macs")
                app.macs.forEachIndexed { i, mac ->
                    MacRow(mac, mac.id == app.selected, shape(i == 0, false), { app.select(mac.id) }) { forgetting = mac }
                }
                Surface(nav::pair, Modifier.fillMaxWidth(), shape = shape(app.macs.isEmpty(), true), color = c.background) {
                    Row(
                        Modifier.heightIn(min = 56.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(14.dp),
                        Alignment.CenterVertically,
                    ) {
                        OxideIcon(R.drawable.ic_general_add, 20.dp)
                        Text("Pair Another Mac", color = c.link)
                    }
                }
                Text(
                    "Forgetting a Mac erases this ${Device.name}'s keys and saved transcripts for it. Remove the ${Device.name} on the Mac too, in Settings ▸ Tools ▸ Mobile Devices.",
                    Modifier.padding(horizontal = 12.dp, vertical = 8.dp), style = Oxide.caption, color = c.textGrey)
                SectionTitle("About")
                Surface(
                    { nav.show(Screen.Acknowledgments) }, Modifier.fillMaxWidth(), shape = shape(true, true),
                    color = c.background,
                ) {
                    Row(Modifier.heightIn(min = 56.dp).padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("Acknowledgments", Modifier.weight(1f), color = c.text)
                        OxideIcon(R.drawable.ic_chevron_right, 16.dp)
                    }
                }
            }
        }
    }
    forgetting?.let { mac ->
        AlertDialog(
            { forgetting = null }, title = { Text("Forget ${mac.name}?") },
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

private fun shape(first: Boolean, last: Boolean): RoundedCornerShape {
    val top = if (first) 20.dp else 4.dp
    val bottom = if (last) 20.dp else 4.dp
    return RoundedCornerShape(top, top, bottom, bottom)
}

@Composable
private fun MacRow(mac: StoredMac, on: Boolean, shape: RoundedCornerShape, choose: () -> Unit, forget: () -> Unit) {
    val c = Oxide.colors
    Surface(
        choose,
        Modifier.fillMaxWidth().semantics {
            role = Role.RadioButton
            selected = on
        },
        shape = shape, color = c.background, contentColor = c.text,
    ) {
        Row(
            Modifier.padding(start = 16.dp, end = 4.dp, top = 12.dp, bottom = 12.dp), Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Text(mac.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    formatFingerprint(mac.fingerprint).take(19) + "…", style = Oxide.mono(12f),
                    color = c.textSecondary)
                Text("Last reached ${ago(mac.lastReached)}", style = Oxide.caption, color = c.textSecondary)
            }
            if (on) Sign(R.drawable.sym_check, 22.dp, tint = c.checked)
            Box {
                var open by remember { mutableStateOf(false) }
                ToolButton("${mac.name}'s actions", { open = true }) { Sign(R.drawable.sym_more, 20.dp, tint = c.textSecondary) }
                DropdownMenu(open, { open = false }, shape = OxideShape.menu) {
                    DropdownMenuItem({ Text("Forget", color = c.error) }, {
                        open = false
                        forget()
                    })
                }
            }
        }
    }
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
