// Inline Markdown from the transcript, drawn safely (ADR 0026, T7: the text
// comes from the agent and whatever it read). Nothing is loaded: an image is
// shown as its description, HTML as the text it is, and a link only opens
// after the user has seen its full address and confirmed (`LinkGuard`).

package com.childishforces.oxide.companion.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.sp
import com.childishforces.oxide.companion.model.MarkdownBlock
import com.childishforces.oxide.companion.model.markdownBlocks
import org.commonmark.ext.gfm.strikethrough.Strikethrough
import org.commonmark.ext.gfm.strikethrough.StrikethroughExtension
import org.commonmark.node.Code
import org.commonmark.node.Emphasis
import org.commonmark.node.HardLineBreak
import org.commonmark.node.HtmlInline
import org.commonmark.node.Image
import org.commonmark.node.Link
import org.commonmark.node.LinkReferenceDefinition
import org.commonmark.node.Node
import org.commonmark.node.SoftLineBreak
import org.commonmark.node.StrongEmphasis
import org.commonmark.node.Text
import org.commonmark.parser.Parser

private val parser: Parser = Parser.builder()
    .enabledBlockTypes(emptySet())
    .extensions(listOf(StrikethroughExtension.create()))
    .build()

/** How a piece of text is drawn, apart from its paragraph's own style. */
class InlineStyle(val code: Color, val grey: Color, val link: Color, val codeSize: TextUnit = 15.sp)

private val plain = InlineStyle(Color.Unspecified, Color.Unspecified, Color.Unspecified)
private val address = Regex("""\bhttps?://[^\s<>"]+""")

/** Emphasis, code and links; images are made into their descriptions. */
fun inlineMarkdown(text: String, style: InlineStyle, opens: (String) -> Unit = {}): AnnotatedString {
    val out = AnnotatedString.Builder()
    fun link(to: String, body: () -> Unit) {
        if (!LinkGuard.allowed(to)) return body()
        val at = LinkAnnotation.Clickable(to, TextLinkStyles(SpanStyle(color = style.link))) { opens(to) }
        out.withLink(at) { body() }
    }
    fun walk(parent: Node, linked: Boolean) {
        var node = parent.firstChild
        while (node != null) {
            val n = node
            when (n) {
                is Text -> if (linked) out.append(n.literal) else {
                    var from = 0
                    for (m in address.findAll(n.literal)) {
                        val url = trimmed(m.value)
                        out.append(n.literal.substring(from, m.range.first))
                        link(url) { out.append(url) }
                        from = m.range.first + url.length
                    }
                    out.append(n.literal.substring(from))
                }
                is SoftLineBreak, is HardLineBreak -> out.append("\n")
                is Code -> out.withStyle(
                    SpanStyle(color = style.code, fontFamily = FontFamily.Monospace, fontSize = style.codeSize)
                ) { append(n.literal) }
                is HtmlInline -> out.append(n.literal)
                is Emphasis -> out.withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { walk(n, linked) }
                is StrongEmphasis -> out.withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { walk(n, linked) }
                is Strikethrough ->
                    out.withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) { walk(n, linked) }
                is Link -> if (linked) walk(n, true) else link(n.destination) { walk(n, true) }
                is Image -> out.withStyle(SpanStyle(color = style.grey)) {
                    append("[Image: ${words(n).ifEmpty { "no description" }}]")
                }
                is LinkReferenceDefinition -> {}
                else -> walk(n, linked)
            }
            node = n.next
        }
    }
    walk(parser.parse(guarded(text)), false)
    return out.toAnnotatedString()
}

/**
 * The parser's own paragraph would drop a line's leading spaces, and a line
 * that reads as a link's definition: both are shown as they are.
 */
private fun guarded(text: String): String = text.split("\n").joinToString("\n") { line ->
    val body = line.trimStart(' ', '\t')
    val spaces = line.take(line.length - body.length).replace("\t", "    ").replace(' ', '\u00A0')
    spaces + if (definition.containsMatchIn(body)) "\\$body" else body
}

private val definition = Regex("""^\[[^\]]+]:""")

/** An address in running text, without the sentence's own punctuation. */
private fun trimmed(url: String): String {
    var out = url.trimEnd('.', ',', ';', ':', '!', '?', '\'', '*', '_')
    while (out.endsWith(')') && out.count { it == ')' } > out.count { it == '(' }) out = out.dropLast(1)
    return out
}

private fun words(node: Node): String = buildString {
    fun walk(parent: Node) {
        var n = parent.firstChild
        while (n != null) {
            when (n) {
                is Text -> append(n.literal)
                is Code -> append(n.literal)
                is SoftLineBreak -> append(' ')
                else -> walk(n)
            }
            n = n.next
        }
    }
    walk(node)
}

/**
 * What each block draws, as `StreamArrivals` compares it. A table is the same
 * whatever it holds: it's revealed once, whole.
 */
fun drawnBlocks(markdown: String): List<String> = markdownBlocks(markdown).map {
    when (it) {
        is MarkdownBlock.Text -> inlineMarkdown(it.text, plain).text
        is MarkdownBlock.Heading -> inlineMarkdown(it.text, plain).text
        is MarkdownBlock.Code -> it.code
        is MarkdownBlock.Table -> "\u0001table"
    }
}

/**
 * Links from a transcript open only after the user has seen the whole address
 * and confirmed.
 */
class LinkGuard {
    var pending by mutableStateOf<String?>(null)
        private set

    fun ask(url: String) {
        if (allowed(url)) pending = url
    }

    fun done() {
        pending = null
    }

    companion object {
        fun allowed(url: String): Boolean =
            url.substringBefore(':', "").lowercase() in setOf("http", "https", "mailto")
    }
}

val LocalLinks = staticCompositionLocalOf { LinkGuard() }
