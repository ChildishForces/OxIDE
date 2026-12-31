// One transcript entry, drawn as OxIDE's chat tab draws it (D-1797297111;
// `crates/oxide-workbench/src/agents/log.rs`): your messages in a bubble
// at the right under "You", the agent's replies as plain Markdown under its
// name, thoughts and tool calls as folded lines that open, diffs on the
// code background, and cards for permissions, questions and the plan.
//
// Every text in it is untrusted (ADR 0026, T7): it's drawn as text,
// Markdown without anything loaded, and nothing in it acts by itself: only
// the user's tap on a card's button sends anything.

import SwiftUI

struct EntryView: View {
    let entry: Entry
    let session: SessionRef
    /// Who speaks from this entry on ("You", the agent's name), when it
    /// starts their part of the turn.
    var actor: String? = nil
    @Environment(\.streamArrivals) private var arrivals

    var body: some View {
        VStack(alignment: isUser ? .trailing : .leading, spacing: 4) {
            if let actor { ActorLabel(name: actor) }
            content
        }
        .frame(maxWidth: .infinity, alignment: isUser ? .trailing : .leading)
    }

    private var isUser: Bool {
        if case .user = entry.body { true } else { false }
    }

    @ViewBuilder
    private var content: some View {
        switch entry.body {
        case .user(let text, let media, let files):
            UserMessage(text: text, media: media, files: files, session: session)
        case .agent(let markdown, let media):
            AgentMessage(
                markdown: markdown, media: media, session: session,
                arrivals: arrivals?.blocks(entry.id))
        case .thought(let text):
            ThoughtLine(text: text)
        case .tool(let title, let tool, let status, let detail):
            ToolLine(title: title, tool: tool, status: status, detail: detail)
        case .diff(let path, let patch, let truncated):
            DiffView(path: path, patch: patch, truncated: truncated)
        case .permission(let request, let title, let options, let answered):
            PermissionCard(
                session: session, request: request, title: title, options: options,
                answered: answered)
        case .question(let request, let title, let fields, let answered):
            QuestionCard(
                session: session, request: request, title: title, fields: fields,
                answered: answered)
        case .plan(let steps):
            PlanCard(steps: steps)
        case .usage(let used, let size):
            UsageLine(used: used, size: size)
        case .notice(let text):
            Note(text: text)
        }
    }
}

/// Who speaks from here on, over their part of the turn.
struct ActorLabel: View {
    let name: String

    var body: some View {
        Text(name)
            .font(Oxide.smallBold)
            .foregroundStyle(Oxide.text)
            .padding(.top, 6)
    }
}

/// Your message: what's attached to it, then its text as Markdown in a
/// bubble at the right, only as wide as the text: the desktop's colour
/// (`user_bubble`: `ui.fill_subtle`, no border) in Messages' shape. With
/// nothing typed there's no bubble.
struct UserMessage: View {
    let text: String
    let media: [EntryMedia]
    let files: [String]
    let session: SessionRef

    var body: some View {
        HStack {
            Spacer(minLength: 56)
            VStack(alignment: .trailing, spacing: 6) {
                if !media.isEmpty {
                    MessageMedia(media: media, session: session)
                }
                ForEach(Array(files.enumerated()), id: \.offset) { AttachedFile(name: $0.element) }
                if !text.isEmpty || (media.isEmpty && files.isEmpty) {
                    MarkdownText(markdown: text, lines: Oxide.borderStrong)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 9)
                        .background(Oxide.fillSubtle, in: OxideShape.rect(OxideShape.bubble))
                }
            }
        }
    }
}

/// The agent's message: what it showed (D-1797660549) at the left, then its
/// text as Markdown, plain, as the desktop draws it.
struct AgentMessage: View {
    let markdown: String
    let media: [EntryMedia]
    let session: SessionRef
    var arrivals: [[StreamArrival]]? = nil

    var body: some View {
        if media.isEmpty {
            MarkdownText(markdown: markdown, arrivals: arrivals)
        } else {
            VStack(alignment: .leading, spacing: 6) {
                MessageMedia(media: media, session: session, alignment: .leading)
                if !markdown.isEmpty {
                    MarkdownText(markdown: markdown, arrivals: arrivals)
                }
            }
        }
    }
}

/// An attachment that isn't a picture, by its name: a file, lines of one, a
/// commit. It's on the Mac, so there's nothing to open here.
private struct AttachedFile: View {
    let name: String

    var body: some View {
        HStack(spacing: 6) {
            OxideIcon("attach")
            Text(name)
                .font(Oxide.small)
                .lineLimit(1).truncationMode(.middle)
        }
        .padding(.leading, 10).padding(.trailing, 12).padding(.vertical, 6)
        .background(Oxide.fill, in: Capsule())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Attached: \(name)")
    }
}

/// A grey note in the transcript: "Answered “Allow” from My iPhone",
/// "Stopped from …", what the Mac says.
struct Note: View {
    let text: String

    var body: some View {
        Text(text)
            .font(Oxide.small)
            .foregroundStyle(Oxide.textGrey)
            .textSelection(.enabled)
    }
}

// MARK: Folded lines

/// A line that opens (`FoldLine`): a chevron, the kind's icon, the text,
/// and the status at the right; opened, its body indented behind a rule.
struct FoldLine<Label: View, Content: View>: View {
    let icon: String?
    let status: String?
    let opens: Bool
    var running = false
    @Binding var open: Bool
    @ViewBuilder let label: () -> Label
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                if opens { open.toggle() }
            } label: {
                HStack(spacing: 8) {
                    OxideIcon(open ? "chevronDown" : "chevronRight", size: 14)
                        .opacity(opens ? 0.8 : 0)
                    if let icon { OxideIcon(icon) }
                    label()
                        .font(Oxide.small)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .shimmering(running)
                    Spacer(minLength: 4)
                    if let status { OxideIcon(status) }
                }
                .frame(minHeight: 30)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .disabled(!opens)
            .accessibilityValue(opens ? (open ? "Expanded" : "Collapsed") : "")
            Disclosed(open: open) {
                HStack(alignment: .top, spacing: 11) {
                    Rectangle().fill(Oxide.fill).frame(width: 1)
                    content()
                }
                .padding(.leading, 10)
                .padding(.top, 6)
            }
        }
    }
}

/// What a line opens to: uncovered from its top down as it opens, and
/// covered again as it closes. The content is laid out once, at its full
/// height, and never moves or fades: only how much of it shows changes, and
/// what's below follows its edge.
struct Disclosed<Content: View>: View {
    let open: Bool
    @ViewBuilder let content: () -> Content
    /// How much of it shows, 0 to 1.
    @State private var shown: CGFloat
    /// It's there: from when it starts to open until it has closed.
    @State private var present: Bool
    /// Which opening or closing this is.
    @State private var turn = 0
    @Environment(\.folding) private var folding
    @Environment(\.accessibilityReduceMotion) private var still

    init(open: Bool, @ViewBuilder content: @escaping () -> Content) {
        self.open = open
        self.content = content
        _shown = State(initialValue: open ? 1 : 0)
        _present = State(initialValue: open)
    }

    var body: some View {
        // Always there, to see `open` change.
        Reveal(shown: shown) {
            if present { content() }
        }
        .clipped()
        .allowsHitTesting(open)
        .accessibilityHidden(!open)
        .onChange(of: open) { _, open in
            folding?.changed?(true)
            if open { present = true }
            turn += 1
            let this = turn
            // A curve that ends, not a spring that settles after it's said
            // to be done.
            withAnimation(still ? nil : .easeInOut(duration: 0.25), completionCriteria: .removed) {
                shown = open ? 1 : 0
            } completion: {
                // Not if it was tapped again on the way.
                if !open, turn == this { present = false }
                folding?.changed?(false)
            }
        }
    }
}

/// Its content at its full size, from the top, in `shown` of its height.
private struct Reveal: Layout {
    var shown: CGFloat

    var animatableData: CGFloat {
        get { shown }
        set { shown = newValue }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        let full = content.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        // Whole points on the way, so the row's own rounding doesn't shake it.
        let height = shown == 1 ? full.height : max(0, (full.height * shown).rounded())
        return CGSize(width: full.width, height: height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        subviews.first?.place(
            at: bounds.origin, proposal: ProposedViewSize(width: proposal.width, height: nil))
    }
}

/// Told when a line starts to open or close (true) and when it has (false),
/// so the list can hold its place meanwhile.
@MainActor
final class Folding {
    var changed: ((Bool) -> Void)?
}

extension EnvironmentValues {
    @Entry var folding: Folding? = nil
}

/// A thought: its first line, muted, folded; opened, all of it.
struct ThoughtLine: View {
    let text: String
    @State private var open = false

    var body: some View {
        let first = text.split(separator: "\n", omittingEmptySubsequences: true).first.map(String.init)
        FoldLine(icon: nil, status: nil, opens: !text.isEmpty, open: $open) {
            Text(first ?? "Thinking").foregroundStyle(Oxide.textMuted)
        } content: {
            MarkdownText(markdown: text, colour: Oxide.textMuted)
        }
    }
}

/// A tool call: its kind's icon, its title, and a check or a cross when it
/// ends; it shimmers while it runs. Opened, what it printed.
struct ToolLine: View {
    let title: String
    let tool: ToolKind
    let status: ToolStatus
    let detail: String?
    @State private var open = false

    var body: some View {
        let opens = !(detail ?? "").isEmpty
        FoldLine(
            icon: Self.icon(tool), status: Self.status(status), opens: opens,
            running: status == .running, open: $open
        ) {
            Text(title).foregroundStyle(Oxide.textLabel)
        } content: {
            CodeText(text: detail ?? "")
        }
        #if DEBUG && targetEnvironment(simulator)
        .task { await DebugLaunch.tapTool(title) { open.toggle() } }
        #endif
    }

    /// The call's kind's icon, as the desktop's (`kind_icon`).
    static func icon(_ tool: ToolKind) -> String {
        switch tool {
        case .read: "docRead"
        case .edit: "docEdit"
        case .search: "generalSearch"
        case .execute: "shell"
        case .fetch: "inlineBrowse"
        case .subagent: "toolWindowAgents"
        case .think, .other: "config"
        }
    }

    static func status(_ status: ToolStatus) -> String? {
        switch status {
        case .done: "testPassed"
        case .failed: "testError"
        case .pending, .running: nil
        }
    }
}

/// Two or more steps in a row, as the transcript folds them: which, and
/// what they did.
struct StepsRun: Equatable {
    var entries: [Entry]
    let summary: String
    var actor: String?
    /// It's the transcript's end, so the steps are going on while the
    /// agent works.
    let last: Bool
}

/// The runs of steps that are open, by their first entry: a run's row is
/// made again as steps join it and as it scrolls away, and stays open.
@Observable
final class OpenRuns {
    var ids: Set<UInt64> = []
}

/// A run of steps (the desktop's `Row::Run`): one line saying what they
/// did, "Ran 3 commands · Read 2 files", which shimmers with what's going
/// on now while the agent works; opened, a line each.
struct StepsView: View {
    let run: StepsRun
    let session: SessionRef
    let open: OpenRuns
    @Environment(AppModel.self) private var app

    var body: some View {
        let id = run.entries[0].id
        let working = run.last && app.summary(session)?.state == .working
        let now = working ? current : nil
        VStack(alignment: .leading, spacing: 4) {
            if let actor = run.actor { ActorLabel(name: actor) }
            FoldLine(
                icon: nil, status: nil, opens: true, running: working,
                open: Binding {
                    open.ids.contains(id)
                } set: {
                    if $0 { open.ids.insert(id) } else { open.ids.remove(id) }
                }
            ) {
                HStack(spacing: 8) {
                    Text(run.summary).foregroundStyle(Oxide.textMuted).layoutPriority(1)
                    if let now { Text(now).foregroundStyle(Oxide.textSubtle) }
                }
            } content: {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(run.entries, id: \.id) { EntryView(entry: $0, session: session) }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// What the last step is doing, while it's going on.
    private var current: String? {
        switch run.entries.last?.body {
        case .thought: "Thinking"
        case .tool(let title, _, .running, _), .tool(let title, _, .pending, _): title
        default: nil
        }
    }
}

/// What the agent is doing, shimmering, at the transcript's end for as long
/// as it works (the desktop's `WorkingLine`).
struct WorkingLine: View {
    let label: String

    var body: some View {
        Text(label)
            .font(Oxide.small)
            .foregroundStyle(Oxide.textMuted)
            .shimmering(true)
            .frame(minHeight: 30)
    }
}

extension View {
    /// The desktop's working shimmer: a lighter band sweeping across the
    /// text while `on`.
    func shimmering(_ on: Bool) -> some View {
        modifier(Shimmer(on: on))
    }
}

private struct Shimmer: ViewModifier {
    let on: Bool
    @State private var phase: CGFloat = -1

    func body(content: Content) -> some View {
        if on {
            content
                .overlay {
                    GeometryReader { g in
                        LinearGradient(
                            colors: [.clear, Oxide.shimmerGlow, .clear], startPoint: .leading,
                            endPoint: .trailing
                        )
                        .frame(width: max(g.size.width * 0.4, 40))
                        .offset(x: phase * g.size.width * 1.4)
                    }
                    .mask(content)
                    .allowsHitTesting(false)
                }
                .onAppear {
                    phase = -0.4
                    withAnimation(.linear(duration: 1.4).repeatForever(autoreverses: false)) { phase = 1 }
                }
        } else {
            content
        }
    }
}

// MARK: Diffs

/// A file's changes (`DiffView`): its name with the lines added and removed,
/// then the patch on the code background, 14 lines until opened.
struct DiffView: View {
    let path: String
    let patch: String
    let truncated: Bool
    @State private var all = false
    @State private var viewport: CGFloat = 0
    /// Lines shown folded, as the desktop's.
    private static let folded = 14
    /// Lines drawn at most, so a huge patch can't stall the phone.
    private static let maxLines = 2000

    var body: some View {
        let lines = patch.split(separator: "\n", omittingEmptySubsequences: false)
            .filter { !$0.hasPrefix("+++") && !$0.hasPrefix("---") }
        let added = lines.count { $0.hasPrefix("+") }
        let removed = lines.count { $0.hasPrefix("-") }
        let limit = all ? Self.maxLines : Self.folded
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Text((path as NSString).lastPathComponent).foregroundStyle(Oxide.textGrey)
                if added > 0 { Text("+\(added)").foregroundStyle(Oxide.added) }
                if removed > 0 { Text("−\(removed)").foregroundStyle(Oxide.removed) }
            }
            .font(Oxide.small)
            .padding(.horizontal, 14).padding(.top, 11).padding(.bottom, 7)
            ScrollView(.horizontal) {
                VStack(alignment: .leading, spacing: 0) {
                    // Makes the column at least as wide as the view, so each
                    // line's tint runs to the edge.
                    Color.clear.frame(width: viewport, height: 0)
                    ForEach(Array(lines.prefix(limit).enumerated()), id: \.offset) { _, line in
                        Text(line.isEmpty ? " " : String(line))
                            .font(Oxide.mono(12.5))
                            .foregroundStyle(Self.text(line))
                            .fixedSize()
                            .padding(.horizontal, 14)
                            .frame(minHeight: 19)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            // Square: without a shape it takes the block's corners.
                            .background(Self.fill(line), in: Rectangle())
                    }
                }
                .fixedSize(horizontal: true, vertical: false)
                .padding(.bottom, 11)
            }
            .scrollIndicators(.hidden)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { viewport = $0 }
            if lines.count > limit {
                Button {
                    all = true
                } label: {
                    Text("… \(lines.count - limit) more lines")
                        .font(Oxide.small).foregroundStyle(Oxide.textSecondary)
                        .padding(.horizontal, 14).padding(.bottom, 11)
                }
                .buttonStyle(.plain)
            }
            if truncated || lines.count > Self.maxLines {
                Text("The diff is longer than shown here; see it on your Mac.")
                    .font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                    .padding(.horizontal, 14).padding(.bottom, 11)
            }
        }
        .background(Oxide.codeBlock, in: OxideShape.rect(OxideShape.block))
    }

    private static func fill(_ line: Substring) -> Color {
        if line.hasPrefix("+") { return Oxide.diffAdded }
        if line.hasPrefix("-") { return Oxide.diffRemoved }
        return .clear
    }

    private static func text(_ line: Substring) -> Color {
        if line.hasPrefix("+") { return Oxide.diffAddedText }
        if line.hasPrefix("-") { return Oxide.diffRemovedText }
        if line.hasPrefix("@@") { return Oxide.textSubtle }
        return Oxide.code
    }
}

// MARK: Plan and usage

/// The agent's plan as a to-do list (`plan_card`): a card with "Plan" and a
/// line per step, each with its status.
struct PlanCard: View {
    let steps: [PlanStep]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Plan").font(Oxide.bodyBold).foregroundStyle(Oxide.text)
            ForEach(Array(steps.enumerated()), id: \.offset) { _, step in
                HStack(alignment: .top, spacing: 8) {
                    OxideIcon(step.status == .done ? "testPassed" : "testNotRunYet")
                        .padding(.top, 2)
                    Text(step.text)
                        .font(step.status == .inProgress ? Oxide.font(16, .medium) : Oxide.body)
                        .foregroundStyle(step.status == .pending ? Oxide.textMuted : Oxide.text)
                }
            }
        }
        .padding(OxideShape.cardPadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .oxideCard()
    }
}

/// How much of the context the session uses, as the desktop's meter.
struct UsageLine: View {
    let used: UInt64
    let size: UInt64

    var body: some View {
        HStack(spacing: 8) {
            Text("Context \(Self.tokens(used))/\(Self.tokens(size))")
                .font(Oxide.caption).foregroundStyle(Oxide.textSubtle)
            if size > 0 {
                Capsule().fill(Oxide.fill)
                    .frame(width: 60, height: 4)
                    .overlay(alignment: .leading) {
                        Capsule().fill(Oxide.textSecondary)
                            .frame(width: 60 * min(Double(used) / Double(size), 1), height: 4)
                    }
            }
        }
    }

    static func tokens(_ n: UInt64) -> String {
        switch n {
        case 1_000_000...: String(format: "%gM", (Double(n) / 100_000).rounded() / 10)
        case 1000...: "\(n / 1000)k"
        default: "\(n)"
        }
    }
}

// MARK: Buttons

/// The desktop's button colours in iOS's shape: a capsule as tall as a
/// finger needs, grey, or blue for the default one.
struct OxideButtonStyle: ButtonStyle {
    var primary = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(Oxide.font(16, .medium))
            .lineLimit(1)
            .foregroundStyle(primary ? Oxide.buttonDefaultText : Oxide.buttonText)
            .padding(.horizontal, 18)
            .frame(minHeight: 44)
            .background(primary ? Oxide.buttonDefault : Oxide.fill, in: Capsule())
            .opacity(enabled ? (configuration.isPressed ? 0.75 : 1) : 0.45)
            .contentShape(.capsule)
    }
}

// MARK: Cards

/// A permission request (`permission_card`): "Allow …?" in bold on a card
/// edged in the accent, a button per option, Allow the default. Answered,
/// it becomes a note. Allow Always only shows when this iPhone may use it.
struct PermissionCard: View {
    let session: SessionRef
    let request: String
    let title: String
    let options: [PermissionChoice]
    let answered: String?
    @Environment(AppModel.self) private var app

    var body: some View {
        if let answered {
            let name = options.first { $0.id == answered }?.name ?? answered
            Note(text: "\(name): \(title)")
        } else {
            VStack(alignment: .leading, spacing: 14) {
                Text("Allow \(title)?")
                    .font(Oxide.bodyBold)
                    .foregroundStyle(Oxide.text)
                    .textSelection(.enabled)
                if app.isPending(request: request) {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Sending…").font(Oxide.small).foregroundStyle(Oxide.textGrey)
                    }
                } else if !app.scopes.answer {
                    Note(text: "This \(Device.name) isn't allowed to answer.")
                } else {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 8) { buttons }
                        VStack(alignment: .leading, spacing: 8) { buttons }
                    }
                    .disabled(!app.canAct)
                }
            }
            .padding(OxideShape.cardPadding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .oxideCard(edge: Oxide.accent)
        }
    }

    @ViewBuilder
    private var buttons: some View {
        ForEach(shown, id: \.id) { option in
            Button(option.name) {
                app.act(
                    .answer(request: request, option: option.id), session: session,
                    request: request, label: option.name)
            }
            .buttonStyle(OxideButtonStyle(primary: option.kind == .allowOnce))
        }
    }

    private var shown: [PermissionChoice] {
        options.filter { $0.kind != .allowAlways || app.scopes.always }
    }
}
