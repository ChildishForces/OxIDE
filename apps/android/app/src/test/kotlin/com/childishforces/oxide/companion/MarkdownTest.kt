package com.childishforces.oxide.companion

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.LinkAnnotation
import com.childishforces.oxide.companion.model.MarkdownBlock
import com.childishforces.oxide.companion.model.MarkdownTable
import com.childishforces.oxide.companion.model.MarkdownTable.Align
import com.childishforces.oxide.companion.model.StreamArrival
import com.childishforces.oxide.companion.model.StreamArrivals
import com.childishforces.oxide.companion.model.markdownBlocks
import com.childishforces.oxide.companion.ui.InlineStyle
import com.childishforces.oxide.companion.ui.LinkGuard
import com.childishforces.oxide.companion.ui.drawnBlocks
import com.childishforces.oxide.companion.ui.inlineMarkdown
import com.childishforces.oxide.companion.ui.unsettled
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownTest {
    private val style = InlineStyle(Color.Red, Color.Gray, Color.Blue)
    private fun inline(text: String) = inlineMarkdown(text, style)
    private fun links(text: String) =
        inline(text).let { s -> s.getLinkAnnotations(0, s.length).map { (it.item as LinkAnnotation.Clickable).tag } }

    @Test
    fun blocks() {
        val text = "# Title\nOne\ntwo\n\n```rust\nlet a = 1;\n\n# not a heading\n```\nAfter"
        assertEquals(
            listOf(
                MarkdownBlock.Heading("Title"), MarkdownBlock.Text("One\ntwo"),
                MarkdownBlock.Code("let a = 1;\n\n# not a heading"), MarkdownBlock.Text("After")),
            markdownBlocks(text))
    }

    /** A fence still open (the reply is arriving) is code already. */
    @Test
    fun openFence() = assertEquals(listOf(MarkdownBlock.Code("a\nb")), markdownBlocks("```\na\nb"))

    @Test
    fun tables() {
        val lines = "| A | B | C |\n|:--|:-:|--:|\n| 1 | a \\| b |\n| x | y | z | extra |\n\nAfter".split("\n")
        val (table, end) = MarkdownTable.read(lines, 0)!!
        assertEquals(listOf(Align.Start, Align.Center, Align.End), table.aligns)
        assertEquals(listOf(listOf("1", "a | b", ""), listOf("x", "y", "z")), table.rows)
        assertEquals(4, end)
        assertNull(MarkdownTable.read(listOf("| A | B |", "|---|"), 0))
        assertNull(MarkdownTable.read(listOf("a | b", "c | d"), 0))
    }

    @Test
    fun columnsFill() {
        assertEquals(listOf(50, 80), MarkdownTable.fill(listOf(20, 20), listOf(50, 80), 300))
        // Only the longest gives way, and all the width is used.
        assertEquals(listOf(50, 150), MarkdownTable.fill(listOf(20, 20), listOf(50, 400), 200))
        assertEquals(listOf(67, 67, 66), MarkdownTable.fill(listOf(1, 1, 1), listOf(400, 300, 200), 200))
        // Never narrower than a column's longest word.
        assertEquals(listOf(90, 90), MarkdownTable.fill(listOf(90, 90), listOf(400, 400), 100))
    }

    @Test
    fun emphasisAndCode() {
        assertEquals("a bold b code c gone", inline("a **bold** *b* `code` c ~~gone~~").text)
        assertEquals("1. one\n- two\n  three", inline("1. one\n- two\n  three").text.replace('\u00A0', ' '))
    }

    /** What the agent read can't load, run or hide anything. */
    @Test
    fun nothingLoads() {
        assertEquals("[Image: a cat] <b>x</b>", inline("![a cat](https://x.test/c.png) <b>x</b>").text)
        assertEquals("[Image: no description]", inline("![](https://x.test/c.png)").text)
        assertEquals("[a]: https://x.test", inline("[a]: https://x.test").text)
        assertEquals(emptyList<String>(), links("![a](https://x.test/c.png)"))
    }

    @Test
    fun linksAreAskedAbout() {
        assertEquals(listOf("https://x.test/a"), links("see [this](https://x.test/a)"))
        assertEquals(listOf("https://x.test/a_(b)"), links("(at https://x.test/a_(b))."))
        assertEquals(emptyList<String>(), links("[run](javascript:alert(1)) [f](file:///etc/passwd) [i](intent:x)"))
        assertTrue(LinkGuard.allowed("HTTPS://x.test"))
        assertTrue(LinkGuard.allowed("mailto:a@x.test"))
        assertFalse(LinkGuard.allowed("x.test"))
        assertFalse(LinkGuard.allowed("tel:1"))
    }

    @Test
    fun arrivals() {
        val a = StreamArrivals(::drawnBlocks)
        a.update(1u, "Hello", live = false, now = 10)
        a.update(1u, "Hello **wor", live = true, now = 20)
        a.update(1u, "Hello **world**\n\nNext", live = true, now = 30)
        val blocks = a.blocks(1u)!!
        assertEquals(StreamArrival(5, 0), blocks[0].first())
        assertEquals(11, blocks[0].last().end)
        assertEquals(listOf(StreamArrival(4, 30)), blocks[1])
        a.keep(emptySet())
        assertFalse(a.knows(1u))
    }

    @Test
    fun wordsFadeIn() {
        val seen = mutableListOf<Triple<Int, Int, Float>>()
        fun at(now: Long): List<Triple<Int, Int, Float>> {
            seen.clear()
            unsettled("old new words", listOf(StreamArrival(4, 0), StreamArrival(13, 1000)), now) { f, t, a ->
                seen += Triple(f, t, a)
            }
            return seen.toList()
        }
        assertEquals(listOf(4 to 7, 7 to 13), at(1000).map { it.first to it.second })
        assertTrue(at(1000).all { it.third < 1f })
        assertTrue(at(1_000_000).isEmpty())
    }
}
