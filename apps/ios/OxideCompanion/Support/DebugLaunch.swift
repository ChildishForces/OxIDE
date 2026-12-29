// DEBUG SIMULATOR BUILDS ONLY: launch arguments that drive the app the way
// a tap would, for screenshots and checks from the command line
// (`xcrun simctl launch booted com.childishforces.oxide-companion -pairInvite "oxide-companion:pair?…"`).
// Neither a release build nor any device build contains this.
//
// - `-pairInvite TEXT`: pairs with the invite TEXT, as if the camera had
//   scanned it (a simulator has no camera).
// - `-openFirstSession YES`: opens the first session once the list arrives.
// - `-openFirstSessionAfter SECS`: the same, that many seconds later.
// - `-answerFirstCard YES`: answers the open session's first permission card
//   with its first option (signed as a tap's would be, Face ID included).
// - `-answerAsk allow|refuse`: answers the first thing OxIDE asks (a run,
//   a push), 4 s after it arrives.
// - `-readOpened YES`: reads a file the agent opens in the open session,
//   2 s after it does.
// - `-choose model|mode`: switches the open session to its last one, 4 s
//   after its pickers show.
// - `-queueAct edit|save|send|remove`: does that to the open session's
//   second queued message (or its only one), 4 s after the queue shows:
//   `edit` puts it in the field, `save` also saves it changed 2 s later.
// - `-openPreview YES`: opens the first preview once the previews arrive.
// - `-previewNumber N`: the Nth one (from 1) instead.
// - `-changePreview device|light|refresh`: makes that change 4 s later.
// - `-openSession N`: opens the Nth session (from 1) instead of the first.
// - `-switchSessions SECS`: that long after the first session opens, goes
//   back to the list, into the next session and back to the first, staying
//   2 s at each, as taps would.
// - `-fillQuestion TEXT`: in the first open question, picks each choice's
//   first option, or "Other" with TEXT where it's taken, and puts 60 in text
//   fields.
// - `-stepQuestion SECS`: then goes through its questions to the last and
//   back to the first, one every SECS, as Next and Previous would.
// - `-submitQuestion YES`: then submits it, 4 s later.
// - `-composerText TEXT`: puts TEXT in the composer when a session opens.
// - `-chatTop YES`: shows a session's transcript from its top, not pinned
//   to its bottom.
// - `-openRuns SECS`: opens every run of steps that long after the chat
//   appears, as taps would.
// - `-tapTool TITLE`, `-tapToolAt SECS,SECS…`: opens or closes the tool
//   call titled TITLE that long after its row appears, at each time.
// - `-composerMedia PATHS`: attaches these files (comma-separated paths,
//   which the simulator reads from the Mac) to the composer, as a pick
//   from the library would.
// - `-composerPaste PATHS`: 3 s after the composer appears, pastes these
//   files into it from a clipboard of its own (never the simulator's, which
//   the Mac may share), through the edit menu's own Paste.
// - `-composerSend YES`: taps Send 4 s after the composer appears.
// - `-openMedia YES`: opens the open session's first picture, 4 s after it
//   comes; `-openMedia video`, its first video. `-openMediaFrom first|last`
//   taps its tile in the first or last message in sight that shows it.
// - `-galleryStep SECS`: in the gallery, turns to the next picture that
//   long after it opens; `-galleryBack YES`, then back to the first after
//   as long again.
// - `-galleryClose SECS`: closes the gallery that long after it opens, as
//   Close would.
// - `-tapJump SECS`: taps Jump to Latest that long after the chat appears
//   (with `-chatTop`).
// - `-scrollTables SECS`: scrolls each table too wide for the screen to its
//   last column that long after it appears.
// - `-composerFocus YES`: focuses the composer 3 s after it appears, once
//   the transcript has arrived (the keyboard comes up).
// - `-composerType TEXT`: types TEXT into the composer a character at a
//   time (`\n` a new line), 3 s after it appears, as fingers would.
// - `-openConnection SECS`: opens the list's connection dropdown that long
//   after the list appears.
// - `-searchSessions TEXT`: 3 s after the list appears, taps its search
//   field, then types TEXT a character at a time.
// - `-tapProjects NAME,NAME…`: 3 s after the list appears, taps those
//   projects' headings, one a second.
// - `-newSession YES`: opens the New Session sheet once the projects arrive.
// - `-startSession PROMPT`: the same, then starts a session in the first
//   project with its first agent, sending PROMPT (`-` for none), as a tap
//   on Start would.
// - `-startWorktree YES`: New Worktree is chosen in the New Session sheet
//   (and by `-startSession`), where the project can have one.
// - `-showToasts N`: pushes N made-up toasts, one a second, from 3 s after
//   the list appears (for many at once, or a whole stack in a screenshot).

#if DEBUG && targetEnvironment(simulator)
import SwiftUI

@MainActor
enum DebugLaunch {
    private static var paired = false
    private static var opened = false

    static func pairIfAsked(_ model: PairingModel, app: AppModel) {
        let defaults = UserDefaults.standard
        if let text = defaults.string(forKey: "pairInvite"), !paired {
            paired = true
            model.begin(text, app: app)
        }
    }

    private static var answered = false

    /// `-answerFirstCard YES`: taps the first open permission card's first
    /// option once the transcript is there.
    static func answerIfAsked(_ app: AppModel, ref: SessionRef) {
        guard UserDefaults.standard.bool(forKey: "answerFirstCard"), !answered, app.canAct else {
            return
        }
        for entry in app.transcripts[ref] ?? [] {
            if case .permission(let request, _, let options, nil) = entry.body, let first = options.first {
                answered = true
                app.act(
                    .answer(request: request, option: first.id), session: ref, request: request,
                    label: first.name)
                return
            }
        }
    }

    private static var askAnswered = false

    /// `-answerAsk allow|refuse`: taps the first ask's button.
    static func answerAskIfAsked(_ app: AppModel) {
        guard let how = UserDefaults.standard.string(forKey: "answerAsk"), !askAnswered,
            let ask = app.asks.first(where: { $0.allow != nil })
        else { return }
        askAnswered = true
        Task {
            try? await Task.sleep(for: .seconds(4))
            app.answer(ask, allow: how == "allow")
        }
    }

    /// `-readOpened YES`.
    static func readOpened() -> Bool { UserDefaults.standard.bool(forKey: "readOpened") }

    private static var chosen = false

    /// `-choose model|mode`.
    static func chooseIfAsked(_ app: AppModel, ref: SessionRef) {
        guard let what = UserDefaults.standard.string(forKey: "choose"), !chosen else { return }
        chosen = true
        Task {
            try? await Task.sleep(for: .seconds(4))
            let offered = app.choices[ref]
            if what == "mode" {
                if let last = offered?.mode?.options.last { app.setMode(last.id, session: ref) }
            } else if let last = offered?.model?.options.last {
                app.setModel(last.id, session: ref)
            }
        }
    }

    private static var queueActed = false

    /// `-queueAct edit|save|send|remove`.
    static func queueActIfAsked(
        _ app: AppModel, ref: SessionRef, edit: @escaping (QueuedPrompt) -> Void
    ) {
        guard let what = UserDefaults.standard.string(forKey: "queueAct"), !queueActed else { return }
        queueActed = true
        Task {
            try? await Task.sleep(for: .seconds(4))
            let prompts = app.queues[ref]?.prompts ?? []
            guard let q = prompts.dropFirst().first ?? prompts.first else { return }
            switch what {
            case "send": app.sendQueued(q, session: ref)
            case "remove": app.removeQueued(q, session: ref)
            default: edit(q)
            }
        }
    }

    /// `-queueAct save`: Send is tapped once the edited text has changed.
    static func queueSave() -> Bool { UserDefaults.standard.string(forKey: "queueAct") == "save" }

    private static var previewOpened = false

    /// `-openPreview YES`, `-changePreview WHAT`.
    static func openPreviewIfAsked(_ app: AppModel, show: inout PreviewedProject?) {
        let n = max(1, UserDefaults.standard.integer(forKey: "previewNumber"))
        guard UserDefaults.standard.bool(forKey: "openPreview"), !previewOpened,
            let first = app.previews.dropFirst(n - 1).first
        else { return }
        previewOpened = true
        show = PreviewedProject(id: first.project)
        guard let what = UserDefaults.standard.string(forKey: "changePreview") else { return }
        Task {
            try? await Task.sleep(for: .seconds(4))
            guard let p = app.preview(of: first.project) else { return }
            switch what {
            case "device": if let d = p.devices.last { app.change(p, .device(device: d.id)) }
            case "light": app.change(p, .appearance(dark: false))
            default: app.change(p, .refresh)
            }
        }
    }

    private static var filled = false

    /// `-fillQuestion TEXT`, `-submitQuestion YES`: fills in the first open
    /// question as taps and typing would, then submits it.
    static func fillIfAsked(_ app: AppModel, ref: SessionRef) {
        let defaults = UserDefaults.standard
        guard let text = defaults.string(forKey: "fillQuestion"), !filled, app.canAct else { return }
        for entry in app.transcripts[ref] ?? [] {
            guard case .question(let request, _, let fields, nil) = entry.body else { continue }
            filled = true
            var draft = QuestionDraft()
            for field in fields {
                switch field.kind {
                case .text:
                    draft.texts[field.id] = "60"
                case .choice(let options, let multiple, let other):
                    if other {
                        draft.toggleOther(of: field, multiple: multiple)
                        draft.texts[field.id] = text
                    } else if let first = options.first {
                        draft.toggle(first.label, of: field, multiple: multiple)
                    }
                }
            }
            app.drafts[request] = draft
            let pause = defaults.double(forKey: "stepQuestion")
            if pause > 0 {
                Task {
                    let last = fields.count - 1
                    for step in Array(0...last).dropFirst() + (0..<last).reversed() {
                        try? await Task.sleep(for: .seconds(pause))
                        withAnimation(QuestionCard.slide) { app.drafts[request]?.step = step }
                    }
                }
            }
            guard defaults.bool(forKey: "submitQuestion") else { return }
            Task {
                try? await Task.sleep(for: .seconds(4))
                app.act(
                    .answerQuestion(request: request, answers: fields.map(draft.answer)),
                    session: ref, request: request, label: "Answer")
            }
            return
        }
    }

    private static var mediaOpened = false

    /// `-openMedia YES`: taps the first picture in the transcript, yours or
    /// one the agent showed; `-openMedia video`, the first video.
    static func openMediaIfAsked(_ app: AppModel, ref: SessionRef) {
        let asked = UserDefaults.standard.string(forKey: "openMedia")
        guard let asked, asked != "NO", !mediaOpened else { return }
        let video = asked == "video"
        for entry in app.transcripts[ref] ?? [] {
            let media: [EntryMedia]
            switch entry.body {
            case .user(_, let m, _), .agent(_, let m): media = m
            default: continue
            }
            guard
                let first = media.first(where: {
                    if case .image = app.thumbnails[$0.id] { return $0.video == video }
                    return false
                })
            else { continue }
            mediaOpened = true
            Task {
                try? await Task.sleep(for: .seconds(4))
                let tiles = MediaSources.shared.views(for: first.id)
                    .filter { $0.window != nil }
                    .sorted { $0.convert($0.bounds, to: nil).minY < $1.convert($1.bounds, to: nil).minY }
                switch UserDefaults.standard.string(forKey: "openMediaFrom") {
                case "first": MediaSources.shared.tapped = tiles.first
                case "last": MediaSources.shared.tapped = tiles.last
                default: break
                }
                app.viewedMedia = first
            }
            return
        }
    }

    /// `-composerText TEXT`: the composer's text when it first appears.
    static func composerText() -> String? {
        UserDefaults.standard.string(forKey: "composerText")
    }

    /// `-composerMedia PATHS`: the files attached to the composer.
    static func composerMedia() -> [String] {
        (UserDefaults.standard.string(forKey: "composerMedia") ?? "")
            .split(separator: ",").map(String.init)
    }

    /// `-composerPaste PATHS`: pastes the files as the edit menu would, if
    /// the field offers Paste for them.
    static func pasteIfAsked(into view: PromptTextView) {
        let paths = (UserDefaults.standard.string(forKey: "composerPaste") ?? "")
            .split(separator: ",").map(String.init)
        guard !paths.isEmpty else { return }
        let board = UIPasteboard.withUniqueName()
        board.itemProviders = paths.compactMap { NSItemProvider(contentsOf: URL(fileURLWithPath: $0)) }
        view.pasteboard = board
        Task {
            try? await Task.sleep(for: .seconds(3))
            let offered = view.canPerformAction(#selector(UIResponder.paste(_:)), withSender: nil)
            print("composerPaste: \(board.types) offered \(offered)")
            if offered { view.paste(nil) }
        }
    }

    /// `-composerSend YES`: Send is tapped once the composer is ready.
    static func composerSend() -> Bool {
        UserDefaults.standard.bool(forKey: "composerSend")
    }

    /// `-chatTop YES`: the transcript opens at its top, until Jump to
    /// Latest is tapped.
    static var chatTopUntilJump = UserDefaults.standard.bool(forKey: "chatTop")
    static func chatTop() -> Bool { chatTopUntilJump }

    /// `-openRuns SECS`: when to open the runs of steps (0: never).
    static func openRuns() -> Double {
        UserDefaults.standard.double(forKey: "openRuns")
    }

    /// `-tapTool TITLE`, `-tapToolAt SECS,SECS…`.
    static func tapTool(_ title: String, tap: () -> Void) async {
        let defaults = UserDefaults.standard
        guard defaults.string(forKey: "tapTool") == title else { return }
        var now = 0.0
        for at in (defaults.string(forKey: "tapToolAt") ?? "").split(separator: ",").compactMap({ Double($0) }) {
            try? await Task.sleep(for: .seconds(at - now))
            guard !Task.isCancelled else { return }
            now = at
            tap()
        }
    }

    /// `-tapJump SECS`: when to tap Jump to Latest (0: never).
    static func tapJump() -> Double {
        UserDefaults.standard.double(forKey: "tapJump")
    }

    /// `-galleryStep SECS`, `-galleryClose SECS`: the gallery's pages
    /// turned and its closing, timed from its opening.
    static func driveGallery(_ state: GalleryState, close: @escaping @MainActor () -> Void) {
        let step = UserDefaults.standard.double(forKey: "galleryStep")
        let shut = UserDefaults.standard.double(forKey: "galleryClose")
        Task {
            if step > 0, state.items.count > 1 {
                try? await Task.sleep(for: .seconds(step))
                state.turn?(1)
                if UserDefaults.standard.bool(forKey: "galleryBack") {
                    try? await Task.sleep(for: .seconds(step))
                    state.turn?(-1)
                }
            }
            if shut > 0 {
                try? await Task.sleep(for: .seconds(shut))
                close()
            }
        }
    }

    /// `-scrollTables SECS`: when to scroll wide tables (0: never).
    static func scrollTables() -> Double {
        UserDefaults.standard.double(forKey: "scrollTables")
    }

    /// `-composerType TEXT`: what to type into the composer.
    static func composerType() -> String? {
        UserDefaults.standard.string(forKey: "composerType")?
            .replacingOccurrences(of: "\\n", with: "\n")
    }

    /// `-composerFocus YES`: the composer takes focus when it appears.
    static func composerFocus() -> Bool {
        UserDefaults.standard.bool(forKey: "composerFocus")
    }

    /// `-openFirstSessionAfter SECS`: waits that long first (to watch the
    /// push from the list once Face ID is done).
    static func openFirstDelay() -> Double {
        UserDefaults.standard.double(forKey: "openFirstSessionAfter")
    }

    /// `-openConnection SECS`: when to open the dropdown (0: never).
    static func openConnection() -> Double {
        UserDefaults.standard.double(forKey: "openConnection")
    }

    private static var searched = false

    /// `-searchSessions TEXT`.
    static func searchIfAsked(text: Binding<String>, searching: Binding<Bool>) async {
        guard let typed = UserDefaults.standard.string(forKey: "searchSessions"), !searched else { return }
        searched = true
        try? await Task.sleep(for: .seconds(3))
        searching.wrappedValue = true
        try? await Task.sleep(for: .seconds(1.5))
        for c in typed {
            text.wrappedValue.append(c)
            try? await Task.sleep(for: .milliseconds(150))
        }
    }

    private static var projectsTapped = false

    /// `-tapProjects NAME,NAME…`.
    static func tapProjectsIfAsked(tap: (String) -> Void) async {
        guard let names = UserDefaults.standard.string(forKey: "tapProjects"), !projectsTapped else { return }
        projectsTapped = true
        try? await Task.sleep(for: .seconds(3))
        for name in names.split(separator: ",") {
            tap(String(name))
            try? await Task.sleep(for: .seconds(1))
        }
    }

    private static var newSessionShown = false
    private static var startAsked = false

    /// `-newSession YES` or `-startSession PROMPT`: the New Session sheet.
    static func newSessionIfAsked(_ app: AppModel, show: inout Bool) {
        let defaults = UserDefaults.standard
        guard !newSessionShown, app.canStart,
            defaults.bool(forKey: "newSession") || defaults.string(forKey: "startSession") != nil
        else { return }
        newSessionShown = true
        show = true
    }

    /// `-startWorktree YES`: New Worktree chosen.
    static var worktree: Bool { UserDefaults.standard.bool(forKey: "startWorktree") }

    /// `-startSession PROMPT`: taps Start once the sheet is up.
    static func startIfAsked(_ app: AppModel) {
        guard !startAsked, let prompt = UserDefaults.standard.string(forKey: "startSession"),
            let project = app.startable.first, let agent = project.agents.first
        else { return }
        startAsked = true
        app.start(
            NewSession(
                project: project.id, agent: agent.id, worktree: worktree && project.worktrees,
                prompt: prompt == "-" ? "" : prompt))
    }

    private static var toasted = false

    /// `-showToasts N`.
    static func showToastsIfAsked(_ app: AppModel) async {
        let n = UserDefaults.standard.integer(forKey: "showToasts")
        guard n > 0, !toasted else { return }
        toasted = true
        try? await Task.sleep(for: .seconds(3))
        let samples = [
            Toast(key: "", level: .info, title: "Split the parser", body: "Agent has finished.", icon: "agentClaude"),
            Toast(
                key: "", level: .error, title: "Update the docs", body: "Agent stopped with an error."),
            Toast(
                key: "", level: .done, title: "Prompt sent to Fake Mac",
                body: "Find out why the login test fails about one run in ten, and fix it without making the suite slower."),
            Toast(
                key: "", level: .attention, title: "Add rate limiting", body: "Agent is waiting for a response.",
                icon: "agentClaude", action: .init(title: "Open") {}),
        ]
        for i in 0..<n {
            var t = samples[i % samples.count]
            t.key = "sample\(i)"
            app.toaster.push(t)
            try? await Task.sleep(for: .seconds(1))
        }
    }

    private static var switched = false

    /// `-switchSessions SECS`: another session, then the first again.
    static func switchIfAsked(_ app: AppModel, show: @escaping ([SessionRef]) -> Void) {
        let delay = UserDefaults.standard.double(forKey: "switchSessions")
        guard delay > 0, opened, !switched, app.sessions.count > 1 else { return }
        switched = true
        let (first, second) = (app.sessions[0].id, app.sessions[1].id)
        Task {
            try? await Task.sleep(for: .seconds(delay))
            for path in [[], [second], [], [first]] {
                show(path)
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    static func openFirstIfAsked(_ app: AppModel, path: inout [SessionRef]) {
        guard UserDefaults.standard.bool(forKey: "openFirstSession"), !opened,
            !app.sessions.isEmpty
        else { return }
        opened = true
        let n = max(1, UserDefaults.standard.integer(forKey: "openSession"))
        path = [app.sessions[min(n, app.sessions.count) - 1].id]
    }
}
#endif
