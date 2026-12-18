// A streaming reply's new text arrives with a blur: each glyph fades in from
// a blur and settles a moment after the one before it, as SwiftUI's
// numeric text transition does (D-1797604609). Rows are recycled, so when
// each part of a reply arrived is kept here, by entry, outside the views
// (`StreamArrivals`, fed by `ChatViewController.show`); a paragraph's text
// is split at those points and its new parts drawn by `RevealRenderer`.
// Only text that arrives while the transcript is on screen is revealed: a
// transcript that loads, or a session opened again, appears as it is.

import SwiftUI

/// The text of a block up to `end` (in characters, as drawn) arrived at
/// `time` (seconds since the reference date).
struct StreamArrival: Equatable {
    let end: Int
    let time: TimeInterval
}

/// How long a glyph takes to settle, how long after the one before it each
/// starts, and how far it's blurred and lowered when it starts.
enum StreamReveal {
    static let duration: TimeInterval = 0.4
    static let stagger: TimeInterval = 0.012
    /// The most a run's last glyph waits after its first.
    static let staggerCap: TimeInterval = 0.2
    static let blur: CGFloat = 3
    static let rise: CGFloat = 4
    /// With Reduce Motion on: a short fade, no blur or movement.
    static let fade: TimeInterval = 0.2

    /// Sleeps until `end`, then calls `done`: a reveal leaves its timeline
    /// once it has settled, as one left on screen keeps SwiftUI's display
    /// link running (about 9% CPU in the simulator) though its schedule
    /// has no dates left.
    static func wait(until end: TimeInterval, _ done: @MainActor () -> Void) async {
        let left = end - Date.timeIntervalSinceReferenceDate
        if left > 0 { try? await Task.sleep(for: .seconds(left + 0.02)) }
        if !Task.isCancelled { await done() }
    }

    /// When text that arrived at `time` has settled.
    static func settled(_ time: TimeInterval) -> TimeInterval {
        time + duration + staggerCap
    }
}

/// When each part of each agent reply arrived, by entry id, then by block.
@MainActor
final class StreamArrivals {
    private var blocks: [UInt64: [[StreamArrival]]] = [:]
    /// What each block drew, as last seen.
    private var drawn: [UInt64: [String]] = [:]

    /// A reply's text, as `ChatViewController.show` sees it. With `live`,
    /// whatever is new since it was last seen arrived now; else all of it
    /// is old (a transcript loading, or the first sight of an entry).
    func update(_ id: UInt64, markdown: String, live: Bool, now: TimeInterval = Date.timeIntervalSinceReferenceDate) {
        let next = MarkdownText.drawn(markdown)
        let before = drawn[id]
        guard next != before else { return }
        let old = before ?? []
        let had = blocks[id] ?? []
        var out: [[StreamArrival]] = []
        for (i, text) in next.enumerated() {
            let count = text.count
            guard live else {
                out.append([StreamArrival(end: count, time: 0)])
                continue
            }
            let previous = i < old.count ? old[i] : ""
            let same = previous.commonPrefix(with: text).count
            var arrivals = (i < had.count ? had[i] : []).compactMap { a -> StreamArrival? in
                a.end <= same ? a : (same > 0 ? StreamArrival(end: same, time: a.time) : nil)
            }
            // Arrivals clipped to the same end: keep the first.
            arrivals = arrivals.reduce(into: []) { kept, a in
                if kept.last?.end != a.end { kept.append(a) }
            }
            if count > same { arrivals.append(StreamArrival(end: count, time: now)) }
            out.append(arrivals)
        }
        blocks[id] = out
        drawn[id] = next
    }

    /// A reply first seen while the transcript is on screen: all of it is new.
    func arrived(_ id: UInt64, markdown: String, now: TimeInterval = Date.timeIntervalSinceReferenceDate) {
        let next = MarkdownText.drawn(markdown)
        blocks[id] = next.map { [StreamArrival(end: $0.count, time: now)] }
        drawn[id] = next
    }

    /// Forgets the entries no longer in the transcript.
    func keep(_ ids: Set<UInt64>) {
        blocks = blocks.filter { ids.contains($0.key) }
        drawn = drawn.filter { ids.contains($0.key) }
    }

    func blocks(_ id: UInt64) -> [[StreamArrival]]? {
        blocks[id]
    }
}

extension EnvironmentValues {
    @Entry var streamArrivals: StreamArrivals? = nil
}

/// A run of text that arrived at `time`.
struct ArrivedText: TextAttribute {
    let time: TimeInterval
}

/// Draws text that's still arriving: each glyph of a run marked
/// `ArrivedText` fades in from a blur, rising into place, a moment after
/// the one before it. Settled text is drawn as it is.
struct RevealRenderer: TextRenderer {
    var now: TimeInterval
    var still: Bool

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        // Glyphs of each arrival so far: a part that arrived together
        // settles in reading order across its runs (inline code and the
        // text after it are runs of their own) and lines.
        var counts: [TimeInterval: Int] = [:]
        for line in layout {
            for run in line {
                guard let arrived = run[ArrivedText.self] else {
                    context.draw(run)
                    continue
                }
                for glyph in run {
                    let i = counts[arrived.time, default: 0]
                    counts[arrived.time] = i + 1
                    let delay = still ? 0 : min(Double(i) * StreamReveal.stagger, StreamReveal.staggerCap)
                    let length = still ? StreamReveal.fade : StreamReveal.duration
                    let t = min(1, max(0, (now - arrived.time - delay) / length))
                    if t >= 1 {
                        context.draw(glyph)
                        continue
                    }
                    // Ease out: quick at first, settling gently.
                    let p = 1 - (1 - t) * (1 - t) * (1 - t)
                    var copy = context
                    copy.opacity = p
                    if !still {
                        let blur = (1 - p) * StreamReveal.blur
                        if blur > 0.05 { copy.addFilter(.blur(radius: blur)) }
                        copy.translateBy(x: 0, y: (1 - p) * StreamReveal.rise)
                    }
                    copy.draw(glyph)
                }
            }
        }
    }
}

/// Frames from now until `end`, then none: the reveal's timeline stops once
/// its last glyph has settled, so a still transcript costs nothing.
struct RevealSchedule: TimelineSchedule {
    let end: Date

    func entries(from start: Date, mode: TimelineScheduleMode) -> AnySequence<Date> {
        // Asked again once it has ended (any update to the view asks), it
        // has nothing more: a date already passed would draw at once and
        // ask again, every frame.
        guard start < end else { return AnySequence([]) }
        if mode == .lowFrequency { return AnySequence([end]) }
        var next = start
        var done = false
        return AnySequence(AnyIterator {
            guard !done else { return nil }
            if next >= end {
                done = true
                return end
            }
            defer { next += 1.0 / 120 }
            return next
        })
    }
}

/// Text whose parts arrived at the times given: new parts are revealed,
/// and once all of it has settled it's plain text.
struct RevealText: View {
    let text: AttributedString
    let arrivals: [StreamArrival]?
    @Environment(\.accessibilityReduceMotion) private var still
    /// Bumped when the reveal ends, so the text is drawn plain again.
    @State private var ended = 0

    var body: some View {
        let last = arrivals?.map(\.time).max() ?? 0
        let end = StreamReveal.settled(last)
        let _ = ended
        if let arrivals, end > Date.timeIntervalSinceReferenceDate {
            TimelineView(RevealSchedule(end: Date(timeIntervalSinceReferenceDate: end))) { frame in
                Self.split(text, arrivals)
                    .textRenderer(RevealRenderer(now: frame.date.timeIntervalSinceReferenceDate, still: still))
            }
            .task(id: end) { await StreamReveal.wait(until: end) { ended += 1 } }
        } else {
            Text(text)
        }
    }

    /// The text cut where each part arrived, each part marked with when.
    static func split(_ text: AttributedString, _ arrivals: [StreamArrival]) -> Text {
        let total = text.characters.count
        var out = Text("")
        var from = 0
        for a in arrivals {
            let to = min(a.end, total)
            guard to > from else { continue }
            let lo = text.characters.index(text.startIndex, offsetBy: from)
            let hi = text.characters.index(text.startIndex, offsetBy: to)
            let part = Text(AttributedString(text[lo..<hi])).customAttribute(ArrivedText(time: a.time))
            out = Text("\(out)\(part)")
            from = to
        }
        if from < total {
            let lo = text.characters.index(text.startIndex, offsetBy: from)
            out = Text("\(out)\(Text(AttributedString(text[lo...])))")
        }
        return out
    }
}

/// A block that can't be cut by characters (a table): revealed whole when
/// it first arrives.
struct RevealBlock: ViewModifier {
    let time: TimeInterval?
    @Environment(\.accessibilityReduceMotion) private var still
    /// Bumped when the reveal ends, so the block is drawn plain again.
    @State private var ended = 0

    func body(content: Content) -> some View {
        let _ = ended
        if let time, StreamReveal.settled(time) > Date.timeIntervalSinceReferenceDate {
            TimelineView(RevealSchedule(end: Date(timeIntervalSinceReferenceDate: StreamReveal.settled(time)))) { frame in
                let t = min(1, max(0, (frame.date.timeIntervalSinceReferenceDate - time) / (still ? StreamReveal.fade : StreamReveal.duration)))
                let p = 1 - (1 - t) * (1 - t) * (1 - t)
                content
                    .opacity(p)
                    .blur(radius: still ? 0 : (1 - p) * StreamReveal.blur)
                    .offset(y: still ? 0 : (1 - p) * StreamReveal.rise)
            }
            .task(id: time) { await StreamReveal.wait(until: StreamReveal.settled(time)) { ended += 1 } }
        } else {
            content
        }
    }
}
