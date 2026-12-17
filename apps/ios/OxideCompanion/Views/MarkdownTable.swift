// Markdown tables (GFM), read and drawn as the desktop's chat draws them
// (`crates/oxide-ui/src/kit/widgets/doc_popup.rs`, D-269, D-473): a line
// round the table and between its cells, the header in bold on a tint. As
// there, the columns that want little keep it and only the longest wrap.
// A phone is narrower, so a table whose columns would be too thin to read
// scrolls sideways instead, as code does (D-1797514871).

import SwiftUI

/// A table's text: its header and its rows, each as wide as the header.
struct MarkdownTable: Equatable {
    enum Align: Equatable { case leading, center, trailing }

    let aligns: [Align]
    let header: [String]
    let rows: [[String]]

    /// The table whose header is line `at`, and the line after its last
    /// one; nil if none starts there (GFM: a header, then a line of dashes
    /// with as many cells).
    static func read(_ lines: [Substring], at start: Int) -> (table: MarkdownTable, end: Int)? {
        guard start + 1 < lines.count, lines[start].contains("|"), lines[start + 1].contains("|")
        else { return nil }
        let header = cells(lines[start])
        let dashes = cells(lines[start + 1])
        guard header.count == dashes.count else { return nil }
        var aligns: [Align] = []
        for cell in dashes {
            guard let align = align(cell) else { return nil }
            aligns.append(align)
        }
        var rows: [[String]] = []
        var end = start + 2
        while end < lines.count, !endsTable(lines[end]) {
            let row = cells(lines[end]).prefix(header.count)
            rows.append(row + Array(repeating: "", count: header.count - row.count))
            end += 1
        }
        return (MarkdownTable(aligns: aligns, header: header, rows: rows), end)
    }

    /// A line's cells: between its bars, without those at its ends. `\|`
    /// is a bar in the text, in code too.
    private static func cells(_ line: Substring) -> [String] {
        var text = Substring(line.trimmingCharacters(in: .whitespaces))
        if text.hasPrefix("|") { text = text.dropFirst() }
        var out: [String] = []
        var cell = ""
        var escaped = false
        for c in text {
            if c == "|" {
                if escaped {
                    cell.removeLast()
                    cell.append(c)
                } else {
                    out.append(cell)
                    cell = ""
                }
            } else {
                cell.append(c)
            }
            escaped = c == "\\" && !escaped
        }
        // What follows the bar at the line's end isn't a cell.
        if !cell.isEmpty || out.isEmpty { out.append(cell) }
        return out.map { $0.trimmingCharacters(in: .whitespaces) }
    }

    /// `---`, `:--`, `:-:` or `--:`.
    private static func align(_ cell: String) -> Align? {
        let left = cell.hasPrefix(":")
        let right = cell.count > 1 && cell.hasSuffix(":")
        let dashes = cell.dropFirst(left ? 1 : 0).dropLast(right ? 1 : 0)
        guard !dashes.isEmpty, dashes.allSatisfy({ $0 == "-" }) else { return nil }
        return right ? (left ? .center : .trailing) : .leading
    }

    /// An empty line, or one that starts another block.
    private static func endsTable(_ line: Substring) -> Bool {
        let text = line.trimmingCharacters(in: .whitespaces)
        return text.isEmpty
            || ["```", "~~~", ">", "- ", "* ", "+ "].contains { text.hasPrefix($0) }
            || text.drop { $0 == "#" }.hasPrefix(" ")
    }
}

/// A table in the transcript: as wide as its columns need up to the room
/// there is, wrapping its longest; scrolled sideways when that would leave
/// them too thin.
struct TableBlock: View {
    let table: MarkdownTable
    let colour: Color
    let lines: Color
    @Environment(\.dynamicTypeSize) private var typeSize
    /// The width a column that wraps keeps at least.
    @ScaledMetric(relativeTo: .subheadline) private var legible: CGFloat = 84

    var body: some View {
        let rows = ([table.header] + table.rows).map { row in
            row.map { MarkdownText.inline($0, code: 13) }
        }
        let words = Self.words(rows, typeSize)
        let shape = OxideShape.rect(OxideShape.block)
        // The first is as wide as its columns' least widths when asked what
        // it needs, so it's the one shown if those fit.
        ViewThatFits(in: .horizontal) {
            grid(rows, words: words, scrolls: false)
            SidewaysScroll { grid(rows, words: words, scrolls: true) }
        }
        .clipShape(shape)
        .overlay { shape.strokeBorder(lines, lineWidth: 1).allowsHitTesting(false) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Table, \(table.aligns.count) columns, \(table.rows.count) rows")
    }

    private func grid(_ rows: [[AttributedString]], words: [CGFloat], scrolls: Bool) -> some View {
        let columns = table.aligns.count
        // `TableGrid` places these by their order.
        return TableGrid(columns: columns, rows: rows.count, words: words, legible: legible, scrolls: scrolls) {
            Rectangle().fill(Oxide.tableHeader).accessibilityHidden(true)
            ForEach(0..<(rows.count * columns), id: \.self) { i in
                cell(rows, row: i / columns, column: i % columns)
            }
            ForEach(0..<(rows.count + columns - 2), id: \.self) { _ in
                Rectangle().fill(lines).accessibilityHidden(true)
            }
        }
    }

    @ViewBuilder
    private func cell(_ rows: [[AttributedString]], row: Int, column: Int) -> some View {
        let text = rows[row][column]
        let view = Text(text)
            .font(row == 0 ? Oxide.smallBold : Oxide.small)
            .foregroundStyle(colour)
            .multilineTextAlignment(table.aligns[column].text)
            .padding(OxideShape.cellPadding)
            .frame(maxWidth: .infinity, alignment: table.aligns[column].frame)
        if row == 0 {
            view.accessibilityAddTraits(.isHeader)
        } else if text.runs.contains(where: { $0.link != nil }) {
            // Its own label, so its links can still be opened.
            view
        } else {
            view.accessibilityLabel(Text("\(Text(rows[0][column])), \(Text(text))"))
        }
    }

    /// Each column's longest piece that can't wrap, with its cell's padding.
    private static func words(_ rows: [[AttributedString]], _ size: DynamicTypeSize) -> [CGFloat] {
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
        func font(_ name: String, _ points: CGFloat, _ style: UIFont.TextStyle) -> UIFont {
            let font = UIFont(name: name, size: points) ?? .systemFont(ofSize: points)
            return UIFontMetrics(forTextStyle: style).scaledFont(for: font, compatibleWith: traits)
        }
        let regular = font(Oxide.Weight.regular.rawValue, 14, .subheadline)
        let bold = font(Oxide.Weight.bold.rawValue, 14, .subheadline)
        let mono = font("Menlo-Regular", 13, .footnote)
        let padding = OxideShape.cellPadding.leading + OxideShape.cellPadding.trailing
        var out = [CGFloat](repeating: 0, count: rows[0].count)
        for (r, row) in rows.enumerated() {
            for (c, cell) in row.enumerated() {
                let text = NSMutableAttributedString()
                for run in cell.runs {
                    let intent = run.inlinePresentationIntent ?? []
                    let font =
                        intent.contains(.code)
                        ? mono : r == 0 || intent.contains(.stronglyEmphasized) ? bold : regular
                    text.append(
                        NSAttributedString(
                            string: String(cell[run.range].characters), attributes: [.font: font]))
                }
                for range in pieces(text.string) {
                    out[c] = max(out[c], ceil(text.attributedSubstring(from: range).size().width) + padding)
                }
            }
        }
        return out
    }

    /// The text between the places a line may break, without the spaces.
    private static func pieces(_ text: String) -> [NSRange] {
        let string = text as NSString
        let all = CFRange(location: 0, length: string.length)
        let breaks = CFStringTokenizerCreate(nil, string, all, kCFStringTokenizerUnitLineBreak, nil)
        var out: [NSRange] = []
        while !CFStringTokenizerAdvanceToNextToken(breaks).isEmpty {
            let token = CFStringTokenizerGetCurrentTokenRange(breaks)
            let piece = string.substring(with: NSRange(location: token.location, length: token.length)) as NSString
            let end = piece.rangeOfCharacter(from: .whitespacesAndNewlines.inverted, options: .backwards)
            if end.location != NSNotFound {
                out.append(NSRange(location: token.location, length: NSMaxRange(end)))
            }
        }
        return out
    }
}

/// Scrolls sideways, fading at a side with more to see: a column may end
/// just at the edge, and look like the last.
private struct SidewaysScroll<Content: View>: View {
    @ViewBuilder let content: Content
    @State private var more = More()
    @State private var position = ScrollPosition(edge: .leading)
    private let fade: CGFloat = 28

    private struct More: Equatable {
        var before = false
        var after = false
    }

    var body: some View {
        ScrollView(.horizontal) { content }
            .scrollIndicators(.hidden)
            .scrollPosition($position)
            .onScrollGeometryChange(for: More.self) { g in
                More(
                    before: g.visibleRect.minX > 1,
                    after: g.visibleRect.maxX < g.contentSize.width - 1)
            } action: { _, now in
                more = now
            }
            .mask {
                HStack(spacing: 0) {
                    LinearGradient(
                        colors: [.black.opacity(more.before ? 0 : 1), .black],
                        startPoint: .leading, endPoint: .trailing
                    ).frame(width: fade)
                    Color.black
                    LinearGradient(
                        colors: [.black, .black.opacity(more.after ? 0 : 1)],
                        startPoint: .leading, endPoint: .trailing
                    ).frame(width: fade)
                }
            }
            #if DEBUG && targetEnvironment(simulator)
            .task {
                let wait = DebugLaunch.scrollTables()
                guard wait > 0 else { return }
                try? await Task.sleep(for: .seconds(wait))
                withAnimation(.easeInOut(duration: 1.5)) { position.scrollTo(edge: .trailing) }
            }
            #endif
    }
}

extension MarkdownTable.Align {
    fileprivate var text: TextAlignment {
        switch self {
        case .leading: .leading
        case .center: .center
        case .trailing: .trailing
        }
    }

    fileprivate var frame: Alignment {
        switch self {
        case .leading: .leading
        case .center: .center
        case .trailing: .trailing
        }
    }
}

/// Places a table's views, in this order: the header's tint, the cells row
/// by row, the lines between rows, the lines between columns.
private struct TableGrid: Layout {
    let columns: Int
    let rows: Int
    /// Each column's longest word, which it doesn't break.
    let words: [CGFloat]
    let legible: CGFloat
    /// In a sideways scroll: every column as wide as it needs, up to
    /// `widest`.
    let scrolls: Bool
    /// A longer word than this breaks, and a scrolled column wraps at it.
    private let widest: CGFloat = 240

    init(columns: Int, rows: Int, words: [CGFloat], legible: CGFloat, scrolls: Bool) {
        self.columns = columns
        self.rows = rows
        self.words = words
        self.legible = legible
        self.scrolls = scrolls
    }

    struct Cache {
        /// Each column's widest cell on one line.
        var natural: [CGFloat]
        /// The last layout: its columns' widths and its rows' heights.
        var last: (widths: [CGFloat], heights: [CGFloat])?
    }

    func makeCache(subviews: Subviews) -> Cache {
        var natural = [CGFloat](repeating: 0, count: columns)
        for i in 0..<(rows * columns) {
            let width = subviews[1 + i].sizeThatFits(.unspecified).width
            natural[i % columns] = max(natural[i % columns], ceil(width))
        }
        return Cache(natural: natural)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
        let laid = lay(proposal.width, subviews, &cache)
        return CGSize(width: laid.widths.reduce(0, +), height: laid.heights.reduce(0, +))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) {
        let (widths, heights) = lay(proposal.width, subviews, &cache)
        func place(_ i: Int, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat?) {
            subviews[i].place(
                at: CGPoint(x: bounds.minX + x, y: bounds.minY + y),
                proposal: ProposedViewSize(width: width, height: height))
        }
        place(0, 0, 0, bounds.width, heights[0])
        let lines = 1 + rows * columns
        var y: CGFloat = 0
        for r in 0..<rows {
            if r > 0 { place(lines + r - 1, 0, y, bounds.width, 1) }
            var x: CGFloat = 0
            for c in 0..<columns {
                place(1 + r * columns + c, x, y, widths[c], nil)
                if r == 0, c > 0 { place(lines + rows - 1 + c - 1, x, 0, 1, bounds.height) }
                x += widths[c]
            }
            y += heights[r]
        }
    }

    private func lay(_ width: CGFloat?, _ subviews: Subviews, _ cache: inout Cache)
        -> (widths: [CGFloat], heights: [CGFloat])
    {
        let widths = widths(width, cache.natural)
        if let last = cache.last, last.widths == widths { return last }
        var heights = [CGFloat](repeating: 0, count: rows)
        for i in 0..<(rows * columns) {
            let size = subviews[1 + i].sizeThatFits(ProposedViewSize(width: widths[i % columns], height: nil))
            heights[i / columns] = max(heights[i / columns], ceil(size.height))
        }
        cache.last = (widths, heights)
        return (widths, heights)
    }

    private func widths(_ width: CGFloat?, _ natural: [CGFloat]) -> [CGFloat] {
        let mins = zip(natural, words).map { n, word in min(n, widest, max(word, legible)) }
        if scrolls { return zip(natural, mins).map { n, m in max(m, min(n, widest)) } }
        guard let width else { return mins }
        if natural.reduce(0, +) <= width { return natural }
        return Self.fill(mins: mins, goals: natural, width: width)
    }

    /// The desktop's `fill_columns` (D-473): each column its goal up to one
    /// cap, the same for all, and at least its min, so only the longest
    /// wrap. Whole points; what rounding leaves over goes one each to the
    /// columns held to the cap.
    static func fill(mins: [CGFloat], goals: [CGFloat], width: CGFloat) -> [CGFloat] {
        func at(_ cap: CGFloat) -> [CGFloat] {
            zip(mins, goals).map { m, g in max(min(g, cap), m).rounded(.down) }
        }
        let room = width.rounded(.down)
        var low: CGFloat = 0
        var high = goals.max() ?? 0
        for _ in 0..<40 {
            let mid = (low + high) / 2
            if at(mid).reduce(0, +) <= room { low = mid } else { high = mid }
        }
        var widths = at(low)
        var left = room - widths.reduce(0, +)
        while left >= 1 {
            let held = widths.indices.filter { widths[$0] + 1 <= goals[$0] }
                .sorted { goals[$0] > goals[$1] }
            if held.isEmpty { break }
            for i in held where left >= 1 {
                widths[i] += 1
                left -= 1
            }
        }
        return widths
    }
}
