// The session list: every agent session the Mac remembers and lets this
// device see, open there or not, its project, agent and state, and how many
// cards wait for an answer. Shown from the cache until the Mac answers.
// The search field at the bottom filters them, and a tap on a project's
// heading collapses it to that line. A session opens over the list on an
// iPhone, and beside it on an iPad.

import SwiftUI

struct SessionListView: View {
    @Environment(AppModel.self) private var app
    @State private var showSettings = false
    @State private var newSession = false
    /// The project whose preview is open.
    @State private var previewed: PreviewedProject?
    /// The file an agent opened that's being read.
    @State private var reading: OpenedFile?
    /// The open session, or none.
    @State private var path: [SessionRef] = []
    /// Which of the iPad's columns show: both, until the list is hidden.
    @State private var shownColumns = NavigationSplitViewVisibility.all
    @Environment(\.horizontalSizeClass) private var width
    /// What's in the search field.
    @State private var search = ""
    /// Whether a keyboard is on screen, and whether it came up over the list
    /// (for a session's composer or a sheet's field), not for the search.
    @State private var keyboardUp = false
    @State private var othersKeyboard = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if Device.isPad { columns } else { stack }
        }
        .sheet(isPresented: $showSettings) { SettingsView() }
        .sheet(isPresented: $newSession) { NewSessionView() }
        .sheet(item: $previewed) { PreviewView(project: $0.id) }
        .sheet(item: $reading) { OpenedFileView(file: $0) }
        // A session this device started: opened once the agent has, and
        // the New Session sheet closed. The sheet can't watch for this
        // itself: it may update only once this has cleared `started`,
        // and would stay open.
        .onChange(of: app.started) {
            guard let ref = app.started else { return }
            app.started = nil
            newSession = false
            path = [ref]
        }
        // A toast's link: whatever is open over the list closes first.
        .onChange(of: app.destination) { _, to in
            showSettings = false
            newSession = false
            previewed = nil
            reading = nil
            if let session = to.session {
                path = [session]
            } else if beside {
                // The list is beside the session: nothing to leave.
                shownColumns = .all
            } else {
                path = []
            }
        }
        // Beside the list, a session can be open as another Mac is chosen:
        // it's the other one's.
        .onChange(of: app.selected) { path = [] }
        // One chosen from what a search found: the keyboard has done its
        // work. Over the list, the search field lets go of it (`covered`).
        .onChange(of: path) { if beside { Keyboard.dismiss() } }
        .onChange(of: covered) { _, now in othersKeyboard = now || keyboardUp }
        .onReceive(keyboard(UIResponder.keyboardWillShowNotification)) { _ in keyboardUp = true }
        .onReceive(keyboard(UIResponder.keyboardDidHideNotification)) { _ in
            keyboardUp = false
            othersKeyboard = covered
        }
        #if DEBUG && targetEnvironment(simulator)
        .task { await DebugLaunch.showToastsIfAsked(app) }
        .task { await DebugLaunch.tapProjectsIfAsked(tap: toggle) }
        .onChange(of: app.listing) {
            guard app.listing == .live else { return }
            let delay = DebugLaunch.openFirstDelay()
            defer { DebugLaunch.switchIfAsked(app) { path = $0 } }
            guard delay > 0 else { return DebugLaunch.openFirstIfAsked(app, path: &path) }
            Task {
                try? await Task.sleep(for: .seconds(delay))
                DebugLaunch.openFirstIfAsked(app, path: &path)
            }
        }
        .onChange(of: app.asks) { DebugLaunch.answerAskIfAsked(app) }
        .onChange(of: app.previews) { DebugLaunch.openPreviewIfAsked(app, show: &previewed) }
        .onChange(of: app.projects) { DebugLaunch.newSessionIfAsked(app, show: &newSession) }
        #endif
    }

    /// The iPhone's: a session opens over the list.
    private var stack: some View {
        NavigationStack(path: $path) {
            dressed(List { rows })
                .navigationDestination(for: SessionRef.self) { chat($0) }
        }
    }

    /// The iPad's: the list on the left and the session on the right, in
    /// portrait too. In a window too narrow for both, the system makes them
    /// one stack, as the iPhone's.
    private var columns: some View {
        NavigationSplitView(columnVisibility: $shownColumns) {
            dressed(columnList)
                .navigationSplitViewColumnWidth(min: 300, ideal: 360, max: 420)
        } detail: {
            NavigationStack {
                if let ref = path.last { chat(ref) } else { NoSession() }
            }
        }
        .navigationSplitViewStyle(.balanced)
    }

    /// A sidebar's rows beside a session, the chosen one filled; the
    /// iPhone's cards in a narrow window.
    @ViewBuilder
    private var columnList: some View {
        let list = List(selection: selection) { rows }
        if beside {
            // The tint is the chosen row's fill, under text that keeps its
            // colors.
            list.listStyle(.sidebar).tint(Oxide.fillStrong)
        } else {
            list.listStyle(.insetGrouped)
        }
    }

    private var selection: Binding<SessionRef?> {
        Binding(get: { path.last }, set: { path = $0.map { [$0] } ?? [] })
    }

    /// Its own view for each: going straight from one session to another
    /// (a toast's link, the iPad's list) closes the first and opens the
    /// second.
    private func chat(_ ref: SessionRef) -> some View {
        TranscriptView(ref: ref).id(ref)
    }

    /// The list with its title, buttons and search field.
    private func dressed(_ list: some View) -> some View {
        list
            .scrollContentBackground(.hidden)
            .background { Oxide.shell.ignoresSafeArea() }
            .navigationTitle(app.macName ?? app.mac?.name ?? "OxIDE")
            // Ours, as the system's (`.immediately`) takes the keyboard away
            // in a single frame.
            .scrollDismissesKeyboard(.never)
            .gesture(ScrollStart { Keyboard.dismiss() })
            // At the bottom, where a thumb reaches it.
            .safeAreaBar(edge: .bottom) {
                SessionSearchField(text: $search, covered: covered) { othersKeyboard = false }
            }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { ConnectionButton() }
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        showSettings = true
                    } label: {
                        OxideIcon("generalSettings", size: 20)
                    }
                    .accessibilityLabel("Settings")
                }
                if app.offersStart {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            newSession = true
                        } label: {
                            OxideIcon("generalAdd", size: 20)
                        }
                        .accessibilityLabel("New Session")
                        .disabled(!app.canStart)
                    }
                }
            }
            // Only the search field's keyboard makes room for itself: one
            // left up by a session's composer, as a swipe back reveals the
            // list under it, mustn't shrink the list and show the window's
            // black below it. Beside a session, the field stays in sight
            // above its keyboard, as the composer does.
            .ignoresSafeArea(covered || (othersKeyboard && !beside) ? .keyboard : [])
            .refreshable { app.retryNow() }
    }

    @ViewBuilder
    private var rows: some View {
        let words = SessionSearch.words(search)
        if words.isEmpty { askCards }
        if words.isEmpty, !app.previews.isEmpty {
            Section {
                ForEach(app.previews, id: \.project) { p in
                    Button { previewed = PreviewedProject(id: p.project) } label: { PreviewRow(preview: p) }
                }
            } header: {
                Text("Previews").font(Oxide.smallBold).foregroundStyle(Oxide.text).textCase(nil)
            }
            .listRowBackground(rowFill)
            .listRowSeparatorTint(Oxide.fill)
        }
        let files = app.otherFiles
        if words.isEmpty, !files.isEmpty {
            Section {
                ForEach(files, id: \.id) { f in
                    Button { reading = f } label: { OpenedFileRow(file: f) }
                }
            } header: {
                Text("Opened for you").font(Oxide.smallBold).foregroundStyle(Oxide.text)
                    .textCase(nil)
            }
            .listRowBackground(rowFill)
            .listRowSeparatorTint(Oxide.fill)
        }
        let all = app.listed
        let sessions = words.isEmpty ? all : all.filter { SessionSearch.matches($0, words) }
        if !all.isEmpty, sessions.isEmpty {
            Section {
                Text("No sessions match “\(words.joined(separator: " "))”.")
                    .font(Oxide.small).foregroundStyle(Oxide.textGrey)
            }
            .listRowBackground(rowFill)
        } else if sessions.isEmpty {
            Section {
                Text(emptyText).font(Oxide.small).foregroundStyle(Oxide.textGrey)
                if app.canStart {
                    Button("New Session") { newSession = true }
                        .buttonStyle(OxideButtonStyle(primary: true))
                        .padding(.vertical, 2)
                }
            }
            .listRowBackground(rowFill)
        } else {
            ForEach(projects(sessions), id: \.self) { project in
                let its = sessions.filter { $0.projectName == project }
                // What a search finds always shows, whatever is
                // collapsed.
                let collapsed = words.isEmpty && app.collapsedProjects.contains(project)
                Section {
                    if !collapsed {
                        ForEach(its, id: \.id) { s in
                            NavigationLink(value: s.id) { SessionRow(session: s) }
                        }
                    }
                } header: {
                    ProjectHeader(
                        name: project, sessions: its, collapsed: collapsed,
                        toggle: words.isEmpty ? { toggle(project) } : nil)
                }
                // Collapsed headings are lines of one list, close
                // together.
                .listSectionSpacing(collapsed ? .custom(0) : .default)
                .listRowBackground(rowFill)
                .listRowSeparatorTint(Oxide.fill)
            }
        }
        // Not filtered out, as an agent waits for each, but under
        // what was found: the keyboard leaves little room.
        if !words.isEmpty { askCards }
    }

    /// Behind a row: a card's, or what the sidebar draws itself (its fill
    /// for the chosen one, and the keyboard's focus).
    private var rowFill: Color? { beside ? nil : Oxide.background }

    /// Whether sessions open beside the list, not over it.
    private var beside: Bool { Device.isPad && width == .regular }

    /// Whether a session or a sheet is open over the list.
    private var covered: Bool {
        (!beside && !path.isEmpty) || showSettings || newSession || previewed != nil || reading != nil
    }

    private func keyboard(_ name: Notification.Name) -> NotificationCenter.Publisher {
        NotificationCenter.default.publisher(for: name)
    }

    /// What's asked by no session listed, a section each: the card is the
    /// section's own container.
    private var askCards: some View {
        ForEach(app.otherAsks, id: \.id) { ask in
            Section { AskCard(ask: ask, showsProject: true) }
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
        }
    }

    private var emptyText: String {
        switch app.link {
        case .connected where app.listing == .noProjects:
            "Open a project in OxIDE on your Mac to see its agent sessions."
        case .connected:
            app.scopes.watch
                ? "Your Mac has no agent sessions yet."
                : "This \(Device.name) isn't allowed to see sessions. You can allow it on your Mac in Settings ▸ Tools ▸ Mobile Devices."
        default:
            "Nothing to show until your Mac can be reached."
        }
    }

    private func toggle(_ project: String) {
        withAnimation(reduceMotion ? nil : .snappy(duration: 0.3)) { app.toggleCollapsed(project) }
    }

    private func projects(_ sessions: [SessionSummary]) -> [String] {
        var seen: [String] = []
        for s in sessions where !seen.contains(s.projectName) { seen.append(s.projectName) }
        return seen
    }
}

/// What the iPad shows beside the list before a session is chosen.
private struct NoSession: View {
    var body: some View {
        VStack(spacing: 12) {
            OxideIcon("toolWindowAgents", size: 40)
            Text("Choose a session from the list.")
                .font(Oxide.body).foregroundStyle(Oxide.textGrey)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { Oxide.background.ignoresSafeArea() }
        .accessibilityElement(children: .combine)
    }
}

/// The list's search field: iOS's in looks, but ours, as the system's
/// (`searchable`) can't keep up with the keyboard. Being tapped, it holds
/// the main thread for over 100 ms while the keyboard is already on its way,
/// which then covers it (D-1797978877). Its focus is its own, so that taking
/// it doesn't update the list either.
struct SessionSearchField: View {
    @Binding var text: String
    /// Whether something is open over the list: the field lets go of the
    /// keyboard, or it would come back with the list, for no tap.
    let covered: Bool
    /// Called as it's about to bring up the keyboard.
    let focuses: () -> Void
    @FocusState private var focused: Bool

    var body: some View {
        GlassEffectContainer(spacing: 8) {
            HStack(spacing: 8) {
                HStack(spacing: 8) {
                    OxideIcon("generalSearch", size: 18).accessibilityHidden(true)
                    TextField(
                        "Search sessions", text: $text,
                        prompt: Text("Search sessions").foregroundStyle(Oxide.textGrey)
                    )
                    .font(Oxide.body)
                    .foregroundStyle(Oxide.text)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .submitLabel(.search)
                    .focused($focused)
                    .accessibilityAddTraits(.isSearchField)
                }
                .padding(.horizontal, 14)
                .frame(minHeight: 44)
                // All of it takes the tap, not only the text's line.
                .contentShape(.capsule)
                .onTapGesture { focused = true }
                .glassEffect(.regular.interactive(), in: .capsule)
                if focused || !text.isEmpty {
                    Button {
                        text = ""
                        // Not `focused = false`: the field would jump to the
                        // bottom at once, ahead of the keyboard.
                        Keyboard.dismiss()
                    } label: {
                        OxideIcon("closeSmall", size: 20)
                            .frame(width: 44, height: 44)
                            .contentShape(.circle)
                    }
                    .buttonStyle(.plain)
                    .glassEffect(.regular.interactive(), in: .circle)
                    .accessibilityLabel("Close Search")
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .onChange(of: focused) { _, now in if now { focuses() } }
        .onChange(of: covered) { _, now in if now { focused = false } }
        #if DEBUG && targetEnvironment(simulator)
        .task {
            await DebugLaunch.searchIfAsked(
                text: $text, searching: Binding { focused } set: { focused = $0 })
        }
        #endif
    }
}

/// The keyboard, dismissed through UIKit: SwiftUI then hears of it from the
/// keyboard itself, and moves what sits on it with the keyboard's animation.
/// Clearing a `FocusState` lays out without one (D-1798327204).
@MainActor
private enum Keyboard {
    static func dismiss() {
        UIApplication.shared.sendAction(
            #selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }
}

/// Says when a finger starts to scroll a list up or down, beside the list's
/// own gestures and without taking anything from them. `onScrollPhaseChange`
/// would, but a `List` never calls it as it's scrolled (iOS 27.2).
private struct ScrollStart: UIGestureRecognizerRepresentable {
    let action: () -> Void

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let pan = UIPanGestureRecognizer()
        pan.cancelsTouchesInView = false
        pan.delegate = context.coordinator
        return pan
    }

    func handleUIGestureRecognizerAction(_ pan: UIPanGestureRecognizer, context: Context) {
        if pan.state == .began { action() }
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        /// Not a swipe sideways.
        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let pan = recognizer as? UIPanGestureRecognizer else { return false }
            let velocity = pan.velocity(in: pan.view)
            return abs(velocity.y) > abs(velocity.x)
        }

        func gestureRecognizer(
            _: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith _: UIGestureRecognizer
        ) -> Bool { true }
    }
}

/// What the search field finds: the sessions with every word typed somewhere
/// in what their rows and headings say (the title, the project, the agent),
/// in any order, whatever the case and accents.
enum SessionSearch {
    static func words(_ text: String) -> [String] {
        text.split(whereSeparator: \.isWhitespace).map(String.init)
    }

    static func matches(_ session: SessionSummary, _ words: [String]) -> Bool {
        let texts = [session.shownTitle, session.projectName, session.agent]
        return words.allSatisfy { word in texts.contains { $0.localizedStandardContains(word) } }
    }
}

extension SessionSummary {
    /// Its title as the list says it.
    var shownTitle: String { title.isEmpty ? "Untitled session" : title }
}

/// The connection to the Mac, in the list's toolbar: its state as a dot,
/// and what there is to say about it in a dropdown.
struct ConnectionButton: View {
    @Environment(AppModel.self) private var app
    @State private var open = false

    var body: some View {
        Button {
            open = true
        } label: {
            HStack(spacing: 5) {
                ConnectionDot(link: app.shownLink)
                OxideIcon("chevronDown", size: 14)
            }
        }
        .accessibilityLabel("Connection")
        .accessibilityValue(app.shownLink.title)
        .popover(isPresented: $open) {
            ConnectionDetails()
                .oxideStyle()
                // A dropdown on the iPhone too, not a sheet.
                .presentationCompactAdaptation(.popover)
        }
        #if DEBUG && targetEnvironment(simulator)
        .task {
            let delay = DebugLaunch.openConnection()
            guard delay > 0 else { return }
            try? await Task.sleep(for: .seconds(delay))
            open = true
        }
        #endif
    }
}

/// Filled when connected, a ring when not (told apart without color), a
/// spinner between.
struct ConnectionDot: View {
    let link: LinkState

    var body: some View {
        Group {
            switch link {
            case .connected: Circle().fill(Oxide.success).frame(width: 10, height: 10)
            case .connecting, .idle: ProgressView().controlSize(.small)
            case .offline:
                Circle().strokeBorder(Oxide.attention, lineWidth: 2.5).frame(width: 10, height: 10)
            }
        }
        .frame(width: 18, height: 18)
    }
}

/// The dropdown: kept current while it's open.
struct ConnectionDetails: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                ConnectionDot(link: app.shownLink).accessibilityHidden(true)
                Text(app.shownLink.title).font(Oxide.smallBold).foregroundStyle(Oxide.text)
            }
            switch app.shownLink {
            case .connected:
                if app.listing == .noProjects { detail("No project is open on your Mac.") }
            case .connecting, .idle:
                EmptyView()
            case .offline(let why, let retry):
                detail(why)
                if let retry { detail("Trying again in \(retry) s.") }
                Button("Try Again") { app.retryNow() }
                    .buttonStyle(OxideButtonStyle())
                    .padding(.top, 4)
            }
        }
        // The popover takes its height from the ideal size, where text
        // that wraps counts as one line unless the width is fixed.
        .frame(width: wraps ? 280 : nil, alignment: .leading)
        .padding(16)
    }

    private var wraps: Bool {
        if case .offline = app.shownLink { true } else { false }
    }

    private func detail(_ text: String) -> some View {
        Text(text).font(Oxide.small).foregroundStyle(Oxide.textGrey)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A session as the desktop's Agent Sessions window lists it: its agent's
/// icon (a spinner in its place while it works, an orange dot on it when it
/// waits for you), its title, and how long ago at the right; under them the
/// agent and what it's doing.
struct SessionRow: View {
    let session: SessionSummary

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            AgentIcon(agent: session.agent, state: session.state)
                .padding(.top, 2)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(session.shownTitle)
                        .font(Oxide.body)
                        .foregroundStyle(Oxide.text)
                        .lineLimit(2)
                    Spacer(minLength: 4)
                    if session.updated > 0 {
                        Text(Self.ago(session.updated))
                            .font(Oxide.small)
                            .foregroundStyle(Oxide.textGrey)
                    }
                }
                HStack(spacing: 6) {
                    Text(session.agent).foregroundStyle(Oxide.textSecondary)
                    StateText(session: session)
                }
                .font(Oxide.small)
            }
        }
        .padding(.vertical, 4)
    }

    /// How long ago, as the desktop's list says it: now, 5m, 3h, 2d, 4w.
    static func ago(_ t: UInt64) -> String {
        let now = UInt64(max(Date().timeIntervalSince1970, 0))
        let d = now > t ? now - t : 0
        switch d {
        case 0..<60: return "now"
        case 60..<3600: return "\(d / 60)m"
        case 3600..<86_400: return "\(d / 3600)h"
        case 86_400..<604_800: return "\(d / 86_400)d"
        default: return "\(d / 604_800)w"
        }
    }
}

/// An agent's icon from the desktop (each agent's crate draws its own), by
/// its name; the agents' icon when it's none OxIDE knows. A spinner takes
/// its place while the session works, and a dot sits on it while it waits.
struct AgentIcon: View {
    let agent: String
    var state: SessionState = .idle

    var body: some View {
        ZStack(alignment: .topTrailing) {
            if state == .working {
                ProgressView().controlSize(.small).frame(width: 18, height: 18)
            } else {
                OxideIcon(Self.icon(agent), size: 18)
            }
            if state == .waiting {
                Circle().fill(Oxide.attention)
                    .frame(width: 8, height: 8)
                    .overlay(Circle().stroke(Oxide.background, lineWidth: 1.5))
                    .offset(x: 3, y: -3)
            }
        }
        .frame(width: 18, height: 18)
    }

    static func icon(_ agent: String) -> String {
        let a = agent.lowercased()
        if a.contains("claude") { return "agentClaude" }
        if a.contains("codex") { return "agentCodex" }
        if a.contains("gemini") { return "agentGemini" }
        if a.contains("opencode") { return "agentOpencode" }
        return "toolWindowAgents"
    }
}

/// What a session is doing, after its agent's name: nothing when idle.
struct StateText: View {
    let session: SessionSummary

    var body: some View {
        switch session.state {
        case .working:
            Text("· Working").foregroundStyle(Oxide.textSecondary)
        case .waiting:
            Text(session.waiting > 1 ? "· \(session.waiting) need input" : "· Needs input")
                .foregroundStyle(Oxide.attention)
        case .failed:
            Text("· Failed").foregroundStyle(Oxide.error)
        case .idle:
            EmptyView()
        }
    }
}

/// A project's heading: its tile (initials on its colour, as the desktop's
/// project picker and sessions list show it) and its name in bold. A tap
/// collapses the project's sessions or shows them again; collapsed, it says
/// how many there are and whether one works, failed or waits for you.
struct ProjectHeader: View {
    let name: String
    let sessions: [SessionSummary]
    let collapsed: Bool
    /// Nil while there's a search: there's nothing to collapse.
    let toggle: (() -> Void)?

    var body: some View {
        Group {
            if let toggle {
                Button(action: toggle) { line }
                    .buttonStyle(.plain)
                    .accessibilityLabel(name)
                    .accessibilityValue(spoken)
                    .accessibilityHint(collapsed ? "Shows its sessions" : "Hides its sessions")
            } else {
                line.accessibilityElement(children: .combine)
            }
        }
        .accessibilityAddTraits(.isHeader)
        .textCase(nil)
    }

    private var line: some View {
        HStack(spacing: 8) {
            Text(Oxide.initials(name))
                .font(Oxide.font(9, .bold, relativeTo: .caption2))
                .foregroundStyle(.white)
                .frame(width: 20, height: 20)
                .background(Oxide.projectColour(name), in: RoundedRectangle(cornerRadius: 5))
                .accessibilityHidden(true)
            Text(name)
                .font(Oxide.smallBold)
                .foregroundStyle(Oxide.text)
                .lineLimit(1)
            Spacer(minLength: 4)
            if collapsed {
                if let state { Text(state.text).foregroundStyle(state.colour).lineLimit(1) }
                Text("\(sessions.count)").foregroundStyle(Oxide.textGrey)
            }
            if toggle != nil {
                OxideIcon("chevronRight", size: 14)
                    .rotationEffect(.degrees(collapsed ? 0 : 90))
            }
        }
        .font(Oxide.small)
        // The whole line takes the tap, not only its words.
        .frame(minHeight: toggle == nil ? nil : OxideShape.control)
        .contentShape(Rectangle())
    }

    /// What matters most of what its sessions are doing: a collapsed project
    /// mustn't hide an agent that waits.
    private var state: (text: String, colour: Color)? {
        let waiting = sessions.filter { $0.state == .waiting }.count
        if waiting > 0 { return (waiting > 1 ? "\(waiting) need input" : "Needs input", Oxide.attention) }
        let failed = sessions.filter { $0.state == .failed }.count
        if failed > 0 { return (failed > 1 ? "\(failed) failed" : "Failed", Oxide.error) }
        let working = sessions.filter { $0.state == .working }.count
        if working > 0 { return (working > 1 ? "\(working) working" : "Working", Oxide.textSecondary) }
        return nil
    }

    private var spoken: String {
        guard collapsed else { return "Expanded" }
        let count = sessions.count == 1 ? "1 session" : "\(sessions.count) sessions"
        return ["Collapsed", count, state?.text].compactMap { $0 }.joined(separator: ", ")
    }
}
