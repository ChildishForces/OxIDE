// A file an agent opened in the Mac's editor for the user to see: its text as
// it was then, to read, at the line it was opened at. It's kept in memory
// while the Mac lists it, never stored.

package com.childishforces.oxide.companion.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.childishforces.oxide.companion.core.FileText
import com.childishforces.oxide.companion.core.OpenedFile
import com.childishforces.oxide.companion.model.AppModel
import com.childishforces.oxide.companion.model.name

@Composable
fun FileScreen(file: OpenedFile, app: AppModel, back: () -> Unit) {
    LaunchedEffect(file.id, app.canAct) { app.readFile(file.id) }
    Scaffold(topBar = { ScreenBar(file.name, back) }, containerColor = Oxide.colors.background) { padding ->
        Box(Modifier.fillMaxSize()) {
            val held = app.fileTexts[file.id]
            when {
                held?.text != null -> Lines(held, file.line?.toInt(), padding)
                held != null -> EmptyNote("This file isn't text. You can see it on your Mac.")
                !app.canAct -> EmptyNote("Your Mac can't be reached right now.")
                app.files.any { it.id == file.id } -> Spinner(40.dp, Modifier.align(Alignment.Center))
                else -> EmptyNote("Your Mac no longer offers this file.")
            }
        }
    }
}

/** A text's lines; a line break at the end isn't one more. */
internal fun linesOf(text: String): List<String> =
    text.lines().let { if (it.size > 1 && it.last().isEmpty()) it.dropLast(1) else it }

/** Numbered lines, wrapped, the one it was opened at marked and in view. */
@Composable
private fun Lines(held: FileText, at: Int?, padding: PaddingValues) {
    val lines = remember(held) { linesOf(held.text.orEmpty()) }
    val first = held.firstLine.toInt()
    val digits = (first + lines.size - 1).toString().length
    val before = if (held.truncated && first > 1) 1 else 0
    val list = rememberLazyListState()
    LaunchedEffect(held) {
        val i = (at ?: return@LaunchedEffect) - first
        if (i !in lines.indices) return@LaunchedEffect
        list.scrollToItem(i + before, -list.layoutInfo.viewportSize.height / 2)
    }
    val style = Oxide.mono(12.5f)
    SelectionContainer {
        LazyColumn(Modifier.fillMaxSize(), list, padding) {
            if (before == 1) item { Part() }
            itemsIndexed(lines) { i, line ->
                val n = first + i
                Row(
                    Modifier.fillMaxWidth()
                        .background(if (n == at) Oxide.colors.fillStrong else Color.Transparent)
                        .padding(horizontal = 12.dp, vertical = 1.dp),
                    Arrangement.spacedBy(10.dp),
                ) {
                    androidx.compose.foundation.text.selection.DisableSelection {
                        Text(
                            n.toString().padStart(digits), Modifier.clearAndSetSemantics {}, style = style,
                            color = Oxide.colors.textSubtle)
                    }
                    Text(
                        line.ifEmpty { " " },
                        Modifier.weight(1f).semantics { contentDescription = "Line $n: $line" }, style = style)
                }
            }
            if (held.truncated) items(1) { Part() }
        }
    }
}

@Composable
private fun Part() = Note("Only part of this long file is shown.", Modifier.padding(12.dp, 6.dp))
