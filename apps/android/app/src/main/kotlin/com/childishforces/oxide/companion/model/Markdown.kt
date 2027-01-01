// The transcript's Markdown, read into blocks and tables: the iOS app's
// reader (`Views/Markdown.swift`, `Views/MarkdownTable.swift`), so both show a
// message alike.

package com.childishforces.oxide.companion.model

sealed interface MarkdownBlock {
    data class Text(val text: String) : MarkdownBlock
    data class Heading(val text: String) : MarkdownBlock
    data class Code(val code: String) : MarkdownBlock
    data class Table(val table: MarkdownTable) : MarkdownBlock
}

/** Paragraphs, headings, tables and fenced code, in order. */
fun markdownBlocks(markdown: String): List<MarkdownBlock> {
    val out = mutableListOf<MarkdownBlock>()
    val paragraph = mutableListOf<String>()
    var code: MutableList<String>? = null
    fun flush() {
        val text = paragraph.joinToString("\n").trim()
        if (text.isNotEmpty()) out += MarkdownBlock.Text(text)
        paragraph.clear()
    }
    val lines = markdown.split("\n")
    var next = 0
    while (next < lines.size) {
        val line = lines[next]
        next += 1
        val trimmed = line.trim()
        val open = code
        if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
            if (open != null) {
                out += MarkdownBlock.Code(open.joinToString("\n"))
                code = null
            } else {
                flush()
                code = mutableListOf()
            }
            continue
        }
        if (open != null) {
            open += line
        } else if (trimmed.isEmpty()) {
            flush()
        } else if (trimmed.startsWith("#")) {
            flush()
            out += MarkdownBlock.Heading(trimmed.trimStart('#').trim())
        } else {
            val table = MarkdownTable.read(lines, next - 1)
            if (table != null) {
                flush()
                out += MarkdownBlock.Table(table.first)
                next = table.second
            } else {
                paragraph += line
            }
        }
    }
    code?.let { out += MarkdownBlock.Code(it.joinToString("\n")) }
    flush()
    return out
}

/** A table's text: its header and its rows, each as wide as the header. */
data class MarkdownTable(val aligns: List<Align>, val header: List<String>, val rows: List<List<String>>) {
    enum class Align { Start, Center, End }

    companion object {
        /**
         * The table whose header is line [at], and the line after its last
         * one; null if none starts there (GFM: a header, then a line of dashes
         * with as many cells).
         */
        fun read(lines: List<String>, at: Int): Pair<MarkdownTable, Int>? {
            if (at + 1 >= lines.size || '|' !in lines[at] || '|' !in lines[at + 1]) return null
            val header = cells(lines[at])
            val dashes = cells(lines[at + 1])
            if (header.size != dashes.size) return null
            val aligns = dashes.map { align(it) ?: return null }
            val rows = mutableListOf<List<String>>()
            var end = at + 2
            while (end < lines.size && !endsTable(lines[end])) {
                val row = cells(lines[end]).take(header.size)
                rows += row + List(header.size - row.size) { "" }
                end += 1
            }
            return MarkdownTable(aligns, header, rows) to end
        }

        /**
         * A line's cells: between its bars, without those at its ends. `\|`
         * is a bar in the text, in code too.
         */
        private fun cells(line: String): List<String> {
            val out = mutableListOf<String>()
            val cell = StringBuilder()
            var escaped = false
            for (c in line.trim().removePrefix("|")) {
                if (c == '|' && escaped) {
                    cell.setCharAt(cell.length - 1, c)
                } else if (c == '|') {
                    out += cell.toString()
                    cell.clear()
                } else {
                    cell.append(c)
                }
                escaped = c == '\\' && !escaped
            }
            // What follows the bar at the line's end isn't a cell.
            if (cell.isNotEmpty() || out.isEmpty()) out += cell.toString()
            return out.map { it.trim() }
        }

        /** `---`, `:--`, `:-:` or `--:`. */
        private fun align(cell: String): Align? {
            val left = cell.startsWith(":")
            val right = cell.length > 1 && cell.endsWith(":")
            val dashes = cell.drop(if (left) 1 else 0).dropLast(if (right) 1 else 0)
            if (dashes.isEmpty() || dashes.any { it != '-' }) return null
            return if (!right) Align.Start else if (left) Align.Center else Align.End
        }

        /** An empty line, or one that starts another block. */
        private fun endsTable(line: String): Boolean {
            val text = line.trim()
            return text.isEmpty() ||
                listOf("```", "~~~", ">", "- ", "* ", "+ ").any { text.startsWith(it) } ||
                (text.startsWith("#") && text.trimStart('#').startsWith(" "))
        }

        /**
         * The desktop's `fill_columns` (D-473): each column its goal up to one
         * cap, the same for all, and at least its min, so only the longest
         * wrap. Whole pixels; what rounding leaves over goes one each to the
         * columns held to the cap.
         */
        fun fill(mins: List<Int>, goals: List<Int>, width: Int): List<Int> {
            fun at(cap: Int) = mins.zip(goals) { m, g -> maxOf(minOf(g, cap), m) }
            var low = 0
            var high = goals.maxOrNull() ?: 0
            while (low < high) {
                val mid = (low + high + 1) / 2
                if (at(mid).sum() <= width) low = mid else high = mid - 1
            }
            val widths = at(low).toMutableList()
            var left = width - widths.sum()
            while (left >= 1) {
                val held = widths.indices.filter { widths[it] < goals[it] }.sortedByDescending { goals[it] }
                if (held.isEmpty()) break
                for (i in held) {
                    if (left < 1) break
                    widths[i] += 1
                    left -= 1
                }
            }
            return widths
        }
    }
}
