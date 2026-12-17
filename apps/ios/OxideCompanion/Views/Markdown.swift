// Markdown from the transcript, drawn safely (ADR 0026, T7: the text comes
// from the agent and whatever it read). Nothing is loaded: an image is
// shown as its description, HTML as the text it is, and a link only opens
// after the user has seen its full address and confirmed (`LinkGuard`).
// Code blocks are monospaced text; tables are `MarkdownTable.swift`'s.
// Drawn as the desktop's chat draws it (D-1797297111): prose in
// `editor.popup_prose`, code in `editor.code`, blocks on `ui.code_block`,
// links in `ui.link`.

import SwiftUI

struct MarkdownText: View {
    let markdown: String
    var colour: Color = Oxide.prose
    /// A table's lines: they must show on what the text is on.
    var lines: Color = Oxide.line

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(Self.blocks(markdown).enumerated()), id: \.offset) { _, block in
                switch block {
                case .code(let code):
                    CodeText(text: code)
                case .heading(let text):
                    Text(Self.inline(text)).font(Oxide.font(17, .bold, relativeTo: .headline))
                        .foregroundStyle(Oxide.text)
                        .padding(.top, 4)
                case .table(let table):
                    TableBlock(table: table, colour: colour, lines: lines)
                case .text(let text):
                    Text(Self.inline(text)).font(Oxide.body).foregroundStyle(colour)
                }
            }
        }
        .lineSpacing(2)
        .tint(Oxide.link)
        .textSelection(.enabled)
    }

    enum Block: Equatable {
        case text(String)
        case heading(String)
        case code(String)
        case table(MarkdownTable)
    }

    /// Paragraphs, headings, tables and fenced code, in order.
    static func blocks(_ markdown: String) -> [Block] {
        var out: [Block] = []
        var paragraph: [Substring] = []
        var code: [Substring]? = nil
        func flush() {
            let text = paragraph.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty { out.append(.text(text)) }
            paragraph = []
        }
        let lines = markdown.split(separator: "\n", omittingEmptySubsequences: false)
        var next = 0
        while next < lines.count {
            let line = lines[next]
            next += 1
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
                if let c = code {
                    out.append(.code(c.joined(separator: "\n")))
                    code = nil
                } else {
                    flush()
                    code = []
                }
                continue
            }
            if code != nil {
                code!.append(line)
            } else if trimmed.isEmpty {
                flush()
            } else if trimmed.hasPrefix("#") {
                flush()
                out.append(.heading(String(trimmed.drop { $0 == "#" }).trimmingCharacters(in: .whitespaces)))
            } else if let (table, end) = MarkdownTable.read(lines, at: next - 1) {
                flush()
                out.append(.table(table))
                next = end
            } else {
                paragraph.append(line)
            }
        }
        if let c = code { out.append(.code(c.joined(separator: "\n"))) }
        flush()
        return out
    }

    /// Inline Markdown (emphasis, code, links) with images made into their
    /// descriptions and links kept only for web and mail addresses. Code in
    /// it is `code` points.
    static func inline(_ text: String, code codeSize: CGFloat = 15) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            allowsExtendedAttributes: false,
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible)
        var a = (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
        var images: [Range<AttributedString.Index>] = []
        var badLinks: [Range<AttributedString.Index>] = []
        var code: [Range<AttributedString.Index>] = []
        for run in a.runs {
            if run.inlinePresentationIntent?.contains(.code) == true { code.append(run.range) }
            if run.imageURL != nil { images.append(run.range) }
            if let url = run.link, !LinkGuard.allowed(url) { badLinks.append(run.range) }
        }
        for r in badLinks { a[r].link = nil }
        // Inline code: monospaced in the code colour, no background.
        for r in code {
            a[r].font = Oxide.mono(codeSize)
            a[r].foregroundColor = Oxide.code
        }
        for r in images.reversed() {
            let alt = String(a[r].characters)
            var label = AttributedString("[Image: \(alt.isEmpty ? "no description" : alt)]")
            label.foregroundColor = Oxide.textGrey
            a.replaceSubrange(r, with: label)
        }
        return a
    }
}

/// Monospaced text that scrolls sideways rather than wrapping, on the code
/// background (the desktop's code block, in the phone's shape).
struct CodeText: View {
    let text: String

    var body: some View {
        ScrollView(.horizontal) {
            Text(text)
                .font(Oxide.mono())
                .foregroundStyle(Oxide.code)
                .lineSpacing(3)
                .fixedSize()
                .padding(.horizontal, 14).padding(.vertical, 12)
        }
        .scrollIndicators(.hidden)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Oxide.codeBlock, in: OxideShape.rect(OxideShape.block))
    }
}

/// Links from a transcript open only after the user has seen the whole
/// address and confirmed.
@MainActor @Observable
final class LinkGuard {
    var pending: URL?

    nonisolated static func allowed(_ url: URL) -> Bool {
        ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "")
    }

    var action: OpenURLAction {
        OpenURLAction { [weak self] url in
            if Self.allowed(url) { self?.pending = url }
            return .handled
        }
    }
}

extension View {
    /// Asks before opening a link tapped in this view's transcript text.
    func guardingLinks(_ guardian: LinkGuard) -> some View {
        modifier(LinkConfirmation(guardian: guardian))
    }
}

private struct LinkConfirmation: ViewModifier {
    @Bindable var guardian: LinkGuard
    @Environment(\.openURL) private var open

    func body(content: Content) -> some View {
        content
            .environment(\.openURL, guardian.action)
            .alert(
                "Open this link?",
                isPresented: Binding(
                    get: { guardian.pending != nil },
                    set: { if !$0 { guardian.pending = nil } }),
                presenting: guardian.pending
            ) { url in
                Button("Open") { open(url) }
                Button("Copy Address") { UIPasteboard.general.string = url.absoluteString }
                Button("Cancel", role: .cancel) {}
            } message: { url in
                Text("It came from the agent's transcript and goes to:\n\n\(url.absoluteString)")
            }
    }
}
