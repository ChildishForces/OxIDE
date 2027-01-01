// A message's Markdown and its tables, drawn as the desktop's chat draws them
// (D-1797297111, `crates/oxide-ui/src/kit/widgets/doc_popup.rs`): prose in
// `editor.popup_prose`, code in `editor.code`, blocks on `ui.code_block`,
// links in `ui.link`. In a table, the columns that want little keep it and
// only the longest wrap; one whose columns would be too thin to read scrolls
// sideways instead, as code does (D-1797514871).

package com.childishforces.oxide.companion.ui

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.childishforces.oxide.companion.model.MarkdownBlock
import com.childishforces.oxide.companion.model.MarkdownTable
import com.childishforces.oxide.companion.model.StreamArrival
import com.childishforces.oxide.companion.model.markdownBlocks

@Composable
private fun inline(text: String, small: Boolean = false): AnnotatedString {
    val c = Oxide.colors
    val links = LocalLinks.current
    return remember(text, small, c, links) {
        val style = InlineStyle(c.code, c.textGrey, c.link, if (small) 13.sp else 15.sp)
        inlineMarkdown(text, style, links::ask)
    }
}

@Composable
fun MarkdownText(
    markdown: String,
    color: Color = Oxide.colors.prose,
    /** A table's lines: they must show on what the text is on. */
    lines: Color = Oxide.colors.line,
    /** When each block's parts arrived, for a reply streaming in. */
    arrivals: List<List<StreamArrival>>? = null,
) {
    val blocks = remember(markdown) { markdownBlocks(markdown) }
    SelectionContainer {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            blocks.forEachIndexed { i, block ->
                val arrived = arrivals?.getOrNull(i)
                when (block) {
                    is MarkdownBlock.Code -> CodeText(block.code, arrived)
                    is MarkdownBlock.Heading -> RevealText(
                        inline(block.text), arrived, Oxide.heading, Oxide.colors.text,
                        Modifier.padding(top = 4.dp).semantics { heading() })
                    is MarkdownBlock.Table -> TableBlock(
                        block.table, color, lines, Modifier.revealed(arrived?.lastOrNull()?.time))
                    is MarkdownBlock.Text -> RevealText(inline(block.text), arrived, Oxide.body, color)
                }
            }
        }
    }
}

/**
 * Monospaced text that scrolls sideways rather than wrapping, on the code
 * background.
 */
@Composable
fun CodeText(text: String, arrivals: List<StreamArrival>? = null) {
    SelectionContainer {
        Box(
            Modifier.fillMaxWidth().clip(OxideShape.block).background(Oxide.colors.codeBlock)
                .horizontalScroll(rememberScrollState())
        ) {
            RevealText(
                remember(text) { AnnotatedString(text) }, arrivals, Oxide.mono(), Oxide.colors.code,
                Modifier.padding(horizontal = 14.dp, vertical = 12.dp), softWrap = false)
        }
    }
}

/** Fades a side with more to see: a column may end just at the edge. */
private fun Modifier.fadingSides(scroll: ScrollState): Modifier = this
    .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
    .drawWithContent {
        drawContent()
        val fade = 28.dp.toPx()
        if (scroll.canScrollBackward) {
            val brush = Brush.horizontalGradient(listOf(Color.Transparent, Color.Black), 0f, fade)
            drawRect(brush, Offset.Zero, Size(fade, size.height), blendMode = BlendMode.DstIn)
        }
        if (scroll.canScrollForward) {
            val from = size.width - fade
            val brush = Brush.horizontalGradient(listOf(Color.Black, Color.Transparent), from, size.width)
            drawRect(brush, Offset(from, 0f), Size(fade, size.height), blendMode = BlendMode.DstIn)
        }
    }

@Composable
private fun TableBlock(table: MarkdownTable, color: Color, lines: Color, modifier: Modifier) {
    val rows = listOf(table.header) + table.rows
    val columns = table.aligns.size
    val scroll = rememberScrollState()
    // The room there is, which the scrolled content isn't told.
    val room = remember { mutableIntStateOf(0) }
    Box(
        modifier
            .semantics {
                isTraversalGroup = true
                contentDescription = "Table, $columns columns, ${table.rows.size} rows"
            }
            .clip(OxideShape.block)
            .border(1.dp, lines, OxideShape.block)
            .layout { m, c ->
                room.intValue = c.maxWidth
                val p = m.measure(c)
                layout(p.width, p.height) { p.place(0, 0) }
            }
            .fadingSides(scroll)
            .horizontalScroll(scroll)
    ) {
        val cells: @Composable () -> Unit = {
            rows.forEachIndexed { r, row ->
                row.forEachIndexed { c, cell ->
                    val text = inline(cell, small = true)
                    Text(
                        text,
                        Modifier.padding(horizontal = 12.dp, vertical = 8.dp).semantics {
                            if (r == 0) heading()
                            else contentDescription = "${rows[0][c]}, ${text.text}"
                        },
                        color = color, style = if (r == 0) Oxide.smallBold else Oxide.small,
                        textAlign = when (table.aligns[c]) {
                            MarkdownTable.Align.Start -> TextAlign.Start
                            MarkdownTable.Align.Center -> TextAlign.Center
                            MarkdownTable.Align.End -> TextAlign.End
                        })
                }
            }
        }
        val header = Oxide.colors.tableHeader
        // Where the lines go, known once it's laid out.
        val grid = remember { Grid() }
        Layout(cells, Modifier.drawBehind {
            if (grid.heights.isEmpty()) return@drawBehind
            drawRect(header, size = Size(size.width, grid.heights[0].toFloat()))
            val line = 1.dp.toPx()
            var y = 0f
            for (h in grid.heights.dropLast(1)) {
                y += h
                drawRect(lines, Offset(0f, y), Size(size.width, line))
            }
            var x = 0f
            for (w in grid.widths.dropLast(1)) {
                x += w
                drawRect(lines, Offset(x, 0f), Size(line, size.height))
            }
        }) { measurables, _ ->
            val widest = 240.dp.roundToPx()
            val legible = 84.sp.roundToPx()
            val natural = List(columns) { c ->
                rows.indices.maxOf { measurables[it * columns + c].maxIntrinsicWidth(Constraints.Infinity) }
            }
            // The longest word, which a column doesn't break.
            val mins = List(columns) { c ->
                val word = rows.indices.maxOf { measurables[it * columns + c].minIntrinsicWidth(Constraints.Infinity) }
                minOf(natural[c], widest, maxOf(word, legible))
            }
            val width = room.intValue
            val widths = when {
                natural.sum() <= width -> natural
                mins.sum() <= width -> MarkdownTable.fill(mins, natural, width)
                else -> natural.zip(mins) { n, m -> maxOf(m, minOf(n, widest)) }
            }
            val placed = measurables.mapIndexed { i, m -> m.measure(Constraints.fixedWidth(widths[i % columns])) }
            val heights = placed.chunked(columns).map { row -> row.maxOf { it.height } }
            grid.widths = widths
            grid.heights = heights
            layout(widths.sum(), heights.sum()) {
                var y = 0
                heights.forEachIndexed { r, h ->
                    var x = 0
                    widths.forEachIndexed { c, w ->
                        placed[r * columns + c].placeRelative(x, y)
                        x += w
                    }
                    y += h
                }
            }
        }
    }
}

private class Grid {
    var widths: List<Int> = emptyList()
    var heights: List<Int> = emptyList()
}
