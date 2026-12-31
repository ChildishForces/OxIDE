// A session's transcript as the chat tab shows it: messages, thoughts,
// tool calls, diffs, the plan, usage and notices, with permission cards
// and questions to answer, and the composer floating below in Liquid
// Glass, as Messages' does. The list is UIKit's (`ChatViewController`),
// its rows SwiftUI (D-1797272482).

import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

struct TranscriptView: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app
    @State private var links = LinkGuard()
    @State private var previewed: PreviewedProject?
    @State private var reading: OpenedFile?
    @State private var shown = false

    var body: some View {
        let entries = app.transcripts[ref] ?? []
        ChatView(
            session: ref, notices: notices(app.transcripts[ref]), entries: entries,
            asks: app.asks(of: ref), working: working(app.transcripts[ref]), app: app,
            openURL: links.action, viewed: app.viewedMedia
        )
        // The list lays itself out under the bars, the home indicator and
        // the keyboard, from its own safe area.
        .ignoresSafeArea()
        #if DEBUG && targetEnvironment(simulator)
        .onChange(of: entries.last?.id) {
            DebugLaunch.answerIfAsked(app, ref: ref)
            DebugLaunch.fillIfAsked(app, ref: ref)
        }
        .onChange(of: app.thumbnails.count) {
            DebugLaunch.openMediaIfAsked(app, ref: ref)
        }
        #endif
        .guardingLinks(links)
        .navigationTitle(app.summary(ref)?.title ?? "Session")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            let files = app.files(of: ref)
            if !files.isEmpty {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        ForEach(files, id: \.id) { f in
                            Button(f.name) { reading = f }
                        }
                    } label: {
                        OxideIcon("docRead", size: 20)
                    }
                    .accessibilityLabel("Files the agent opened")
                }
            }
            if app.preview(of: ref.project) != nil {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { previewed = PreviewedProject(id: ref.project) } label: {
                        OxideIcon("preview", size: 20)
                    }
                    .accessibilityLabel("Preview")
                }
            }
        }
        .sheet(item: $previewed) { PreviewView(project: $0.id) }
        .sheet(item: $reading) { OpenedFileView(file: $0) }
        .onChange(of: app.files(of: ref).first) { old, new in
            // Not those there already as the session opens or reconnects.
            guard let new, shown, (old?.id ?? 0) < new.id else { return }
            app.toaster.push(
                Toast(
                    key: "file", level: .info, title: "Opened \(new.name)", icon: "docRead",
                    action: .init(title: "Show") { reading = new }))
            #if DEBUG && targetEnvironment(simulator)
            if DebugLaunch.readOpened() {
                Task {
                    try? await Task.sleep(for: .seconds(2))
                    reading = new
                }
            }
            #endif
        }
        .onAppear {
            app.open(ref)
            shown = true
        }
        .onDisappear {
            app.close(ref)
            // Its link shows the file here.
            app.toaster.dismiss(key: "file")
        }
        // A toast's link led elsewhere: what's over the chat goes.
        .onChange(of: app.destination) {
            previewed = nil
            reading = nil
            app.viewedMedia = nil
        }
    }

    /// What the agent is doing, for the line at the transcript's end. Not
    /// said of a saved copy, or once the Mac can't be reached: it isn't
    /// known then.
    private func working(_ entries: [Entry]?) -> String? {
        guard let entries, !app.cachedOnly.contains(ref), app.link == .connected || app.resuming
        else { return nil }
        let state = app.summary(ref)?.state
        guard state == .working || state == .waiting else { return nil }
        // The usage line is always last, and a call's changes come after it.
        let last = entries.last {
            switch $0.body {
            case .usage, .diff: false
            default: true
            }
        }
        let step: LastEntry =
            switch last?.body {
            case .thought: .thought
            case .agent: .agent
            case .tool(_, let tool, let status, _): .tool(tool: tool, status: status)
            default: .other
            }
        return workingLabel(last: step, waiting: state == .waiting)
    }

    /// The rows above the entries.
    private func notices(_ entries: [Entry]?) -> [ChatRow] {
        var rows: [ChatRow] = []
        if app.cachedOnly.contains(ref) {
            rows.append(
                .cached(
                    app.link != .connected
                        ? "Saved copy. Your Mac can't be reached right now."
                        : app.listing == .noProjects
                            ? "Saved copy. No project is open on your Mac."
                            : "Saved copy. Your Mac is loading the session."))
        }
        switch entries {
        case nil where app.link == .connected && app.listing == .noProjects:
            rows.append(.placeholder("Open a project in OxIDE on your Mac to load this session."))
        case nil:
            rows.append(.placeholder(app.link == .connected ? "Loading…" : "Nothing saved for this session."))
        case let e? where e.isEmpty:
            rows.append(.placeholder("Nothing here yet. Send a prompt to start."))
        default:
            break
        }
        return rows
    }
}

/// The session's model and permission mode over the composer, as under the
/// desktop composer's field: each a menu of what this iPhone may choose.
struct ChoicesRow: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app

    var body: some View {
        let offered = app.choices[ref]
        let model = app.scopes.prompt ? offered?.model : nil
        let mode = app.scopes.modes ? offered?.mode : nil
        if model != nil || mode != nil {
            HStack(spacing: 8) {
                if let model {
                    menu(model, label: "Model") { app.setModel($0, session: ref) }
                }
                if let mode {
                    menu(mode, label: "Permission mode") { app.setMode($0, session: ref) }
                }
            }
            .disabled(!app.canAct || app.isChoosing(in: ref))
            #if DEBUG && targetEnvironment(simulator)
            .onAppear { DebugLaunch.chooseIfAsked(app, ref: ref) }
            #endif
        }
    }

    private func menu(_ c: Choices, label: String, pick: @escaping (String) -> Void) -> some View {
        Menu {
            ForEach(c.options, id: \.id) { o in
                Toggle(isOn: Binding(get: { o.id == c.current }, set: { if $0 { pick(o.id) } })) {
                    Text(o.name)
                    if let d = o.description { Text(d) }
                }
            }
        } label: {
            HStack(spacing: 4) {
                Text(c.name).font(Oxide.small).foregroundStyle(Oxide.textSecondary).lineLimit(1)
                OxideIcon("chevronDown", size: 14)
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 32)
            .contentShape(.capsule)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .capsule)
        .accessibilityLabel(label)
        .accessibilityValue(c.name)
    }
}

/// The prompt field and its buttons, floating over the transcript in Liquid
/// Glass with no bar behind them: a capsule holding the field and, once
/// there's text, the send button; beside it a round Stop button while the
/// agent is working or waits for an answer. The text, the icons and the send button's blue are the
/// desktop composer's (D-1797297111).
struct ComposerView: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app
    @State private var text = ""
    /// Pictures and videos for the next prompt, and the picker's choice
    /// while they're copied out of the library.
    @State private var media: [ComposerMedia] = []
    @State private var picks: [PhotosPickerItem] = []
    /// The queued message whose text the field holds, and what was typed
    /// there before, which comes back after.
    @State private var editing: QueuedPrompt?
    @State private var draft = ""
    @State private var focused = false
    @Namespace private var glass
    /// The send button's box, and the capsule's height on one line.
    private static let button: CGFloat = 44

    var body: some View {
        // Its turn is still under way while it waits for an answer.
        let state = app.summary(ref)?.state
        let working = state == .working || state == .waiting
        let hasText =
            !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || (editing == nil && !media.isEmpty)
        GlassEffectContainer(spacing: 8) {
            VStack(alignment: .leading, spacing: 8) {
                QueuedPrompts(ref: ref, editing: editing?.id, edit: edit)
                ChoicesRow(ref: ref)
                if !app.scopes.prompt {
                    Text("This \(Device.name) may answer but not send prompts.")
                        .font(Oxide.small).foregroundStyle(Oxide.textGrey)
                        .padding(.horizontal, 16).padding(.vertical, 10)
                        .glassEffect(.regular, in: .capsule)
                } else {
                    HStack(alignment: .bottom, spacing: 8) {
                        if working {
                            Button {
                                app.act(.stop, session: ref, label: "Stop")
                            } label: {
                                OxideIcon("runStop", size: 20)
                                    .frame(width: 44, height: 44)
                            }
                            .buttonStyle(.plain)
                            .glassEffect(.regular.interactive(), in: .circle)
                            .glassEffectID("stop", in: glass)
                            .accessibilityLabel("Stop")
                            .disabled(!app.canAct || app.isPending(session: ref))
                        }
                        PhotosPicker(
                            selection: $picks,
                            maxSelectionCount: max(1, Self.most - media.count),
                            matching: .any(of: [.images, .videos]),
                            photoLibrary: .shared()
                        ) {
                            OxideIcon("attach", size: 20)
                                .frame(width: 44, height: 44)
                        }
                        .buttonStyle(.plain)
                        .glassEffect(.regular.interactive(), in: .circle)
                        .glassEffectID("attach", in: glass)
                        .accessibilityLabel("Add pictures or videos")
                        .disabled(media.count >= Self.most || editing != nil)
                        // Only the field sizes the capsule: the send button
                        // floats over its trailing end, in room the field keeps
                        // for it, so it never changes the composer's height.
                        VStack(alignment: .leading, spacing: 0) {
                            if let editing {
                                EditingQueued(attached: editing.attached, cancel: stopEditing)
                            } else if !media.isEmpty {
                                ComposerMediaRow(media: $media)
                            }
                            PromptField(
                                placeholder: "Describe a task", text: $text, focused: $focused,
                                pasteMedia: pasteMedia
                            )
                                .padding(.leading, 16)
                                .padding(.trailing, hasText ? Self.button : 16)
                                .padding(.vertical, 11)
                                .frame(minHeight: Self.button)
                        }
                            .overlay(alignment: .bottomTrailing) {
                                if hasText {
                                    Button(action: send) {
                                        Image("arrowUp")
                                            .renderingMode(.template)
                                            .resizable()
                                            .frame(width: 18, height: 18)
                                            .foregroundStyle(Oxide.buttonDefaultText)
                                            .frame(width: 32, height: 32)
                                            .background(Oxide.checked, in: Circle())
                                            .frame(width: Self.button, height: Self.button)
                                            .contentShape(.rect)
                                    }
                                    .buttonStyle(.plain)
                                    .accessibilityLabel(editing == nil ? "Send" : "Save")
                                    .disabled(!app.canAct)
                                    .opacity(app.canAct ? 1 : 0.4)
                                    .transition(.scale.combined(with: .opacity))
                                }
                            }
                        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22))
                        .glassEffectID("field", in: glass)
                    }
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
        .animation(.smooth(duration: 0.25), value: hasText)
        .animation(.smooth(duration: 0.25), value: media)
        .animation(.smooth(duration: 0.25), value: editing)
        .animation(.smooth(duration: 0.25), value: app.queues[ref])
        .onChange(of: app.queues[ref]) { _, queue in
            // The one being edited was sent, changed or removed meanwhile:
            // what's typed stays, as a message of its own.
            guard let queue, let editing, queue.more == 0,
                !queue.prompts.contains(where: { $0.id == editing.id })
            else { return }
            self.editing = nil
            text = Self.joined(text, draft)
            draft = ""
            app.toaster.push(
                Toast(
                    key: "queue", level: .attention, title: "No longer queued",
                    body: "The message was sent, changed or removed. Your text is still in the field."))
        }
        .onChange(of: picks) { _, items in
            guard !items.isEmpty else { return }
            picks = []
            Task {
                for item in items {
                    if media.count >= Self.most { break }
                    if let m = await ComposerMedia.load(item) {
                        media.append(m)
                    } else {
                        app.message = Message(
                            title: "Couldn't add it",
                            text: "That picture or video couldn't be read.")
                    }
                }
            }
        }
        .animation(.smooth(duration: 0.25), value: working)
        #if DEBUG && targetEnvironment(simulator)
        .onChange(of: editing) { _, q in
            guard q != nil, DebugLaunch.queueSave() else { return }
            Task {
                try? await Task.sleep(for: .seconds(2))
                text += " (edited)"
                send()
            }
        }
        .onAppear {
            if text.isEmpty, let debug = DebugLaunch.composerText() { text = debug }
            if media.isEmpty {
                for path in DebugLaunch.composerMedia() {
                    guard let picked = try? PickedFile(copying: URL(fileURLWithPath: path)) else {
                        continue
                    }
                    let type = UTType(filenameExtension: picked.url.pathExtension)
                    var m = ComposerMedia(
                        url: picked.url, mediaType: type?.preferredMIMEType ?? "image/png")
                    m.thumbnail = UIImage(contentsOfFile: picked.url.path)?
                        .preparingThumbnail(of: CGSize(width: 160, height: 160))
                    media.append(m)
                }
            }
            if DebugLaunch.composerSend() {
                Task {
                    try? await Task.sleep(for: .seconds(4))
                    send()
                }
            }
            if DebugLaunch.composerFocus() {
                Task {
                    try? await Task.sleep(for: .seconds(3))
                    focused = true
                }
            }
            if let typed = DebugLaunch.composerType() {
                Task {
                    try? await Task.sleep(for: .seconds(3))
                    focused = true
                    for c in typed {
                        try? await Task.sleep(for: .milliseconds(40))
                        text.append(c)
                    }
                }
            }
        }
        #endif
        .onChange(of: app.unsent[ref]) { _, prompt in
            // A prompt that wasn't done comes back to be sent again.
            if let prompt {
                if editing == nil {
                    text = Self.joined(prompt, text)
                } else {
                    draft = Self.joined(prompt, draft)
                }
            }
            app.unsent[ref] = nil
        }
        .onChange(of: app.unsentMedia[ref]) { _, back in
            if let back, media.isEmpty { media = back }
            app.unsentMedia[ref] = nil
        }
    }

    /// Pictures and videos a prompt carries at most (the protocol's
    /// limit).
    private static let most = 8

    /// `first`, then what was typed, as the desktop puts a queued message
    /// back in its field.
    private static func joined(_ first: String, _ typed: String) -> String {
        if typed.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return first }
        if first.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return typed }
        return "\(first)\n\n\(typed)"
    }

    /// A queued message's text in the field. It stays in the queue, and in
    /// its place, until it's saved.
    private func edit(_ q: QueuedPrompt) {
        if editing == nil { draft = text }
        editing = q
        text = q.text
        focused = true
    }

    private func stopEditing() {
        editing = nil
        text = draft
        draft = ""
        focused = false
    }

    /// What pasting media does: nothing while a queued message is edited,
    /// which keeps the attachments it has.
    private var pasteMedia: (([NSItemProvider]) -> Void)? {
        editing == nil ? { paste($0) } : nil
    }

    /// Pasted pictures and videos join those picked from the library.
    private func paste(_ items: [NSItemProvider]) {
        let room = max(0, Self.most - media.count)
        if items.count > room {
            app.message = Message(
                title: "Too many pictures",
                text: "A message carries at most \(Self.most) pictures and videos.")
        }
        // Immediate: every item starts loading during the paste itself.
        let loads = items.prefix(room).map { item in
            Task.immediate { await ComposerMedia.load(item) }
        }
        Task {
            for load in loads {
                guard let m = await load.value else {
                    app.message = Message(
                        title: "Couldn't paste it",
                        text: "That picture or video couldn't be read.")
                    continue
                }
                // Others may have been added meanwhile.
                if media.count < Self.most { media.append(m) } else { m.discard() }
            }
        }
    }

    private func send() {
        if let q = editing {
            let new = text
            stopEditing()
            if new != q.text { app.editQueued(q.id, text: new, session: ref) }
            return
        }
        let prompt = text
        let files = media.map(\.file)
        app.act(
            .prompt(text: prompt, media: files), session: ref, label: "Prompt", media: media)
        text = ""
        // The copies are deleted once the act is done, or come back here.
        media = []
        focused = false
    }
}
