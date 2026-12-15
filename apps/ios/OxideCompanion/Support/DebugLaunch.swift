// DEBUG SIMULATOR BUILDS ONLY: launch arguments that drive the app the way
// a tap would, for screenshots and checks from the command line
// (`xcrun simctl launch booted com.childishforces.oxide.dev -pairInvite "oxide-companion:pair?…"`).
// Neither a release build nor any device build contains this.
//
// - `-pasteInvite TEXT`: puts TEXT in the pairing screen's paste field.
// - `-pairInvite TEXT`: the same, then taps Pair.
// - `-openFirstSession YES`: opens the first session once the list arrives.
// - `-answerFirstCard YES`: answers the open session's first permission card
//   with its first option (signed as a tap's would be, Face ID included).
// - `-composerText TEXT`: puts TEXT in the composer when a session opens.
// - `-chatTop YES`: shows a session's transcript from its top, not pinned
//   to its bottom.
// - `-composerMedia PATHS`: attaches these files (comma-separated paths,
//   which the simulator reads from the Mac) to the composer, as a pick
//   from the library would.
// - `-composerSend YES`: taps Send 4 s after the composer appears.
// - `-composerFocus YES`: focuses the composer 3 s after it appears, once
//   the transcript has arrived (the keyboard comes up).
// - `-newSession YES`: opens the New Session sheet once the projects arrive.
// - `-startSession PROMPT`: the same, then starts a session in the first
//   project with its first agent, sending PROMPT (`-` for none), as a tap
//   on Start would.

#if DEBUG && targetEnvironment(simulator)
import Foundation

@MainActor
enum DebugLaunch {
    private static var paired = false
    private static var opened = false

    static func pairIfAsked(_ model: PairingModel, app: AppModel) {
        let defaults = UserDefaults.standard
        if let text = defaults.string(forKey: "pairInvite"), !paired {
            paired = true
            model.begin(text, app: app)
        } else if let text = defaults.string(forKey: "pasteInvite"), !paired {
            paired = true
            model.pasted = text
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

    /// `-composerText TEXT`: the composer's text when it first appears.
    static func composerText() -> String? {
        UserDefaults.standard.string(forKey: "composerText")
    }

    /// `-composerMedia PATHS`: the files attached to the composer.
    static func composerMedia() -> [String] {
        (UserDefaults.standard.string(forKey: "composerMedia") ?? "")
            .split(separator: ",").map(String.init)
    }

    /// `-composerSend YES`: Send is tapped once the composer is ready.
    static func composerSend() -> Bool {
        UserDefaults.standard.bool(forKey: "composerSend")
    }

    /// `-chatTop YES`: the transcript opens at its top.
    static func chatTop() -> Bool {
        UserDefaults.standard.bool(forKey: "chatTop")
    }

    /// `-composerFocus YES`: the composer takes focus when it appears.
    static func composerFocus() -> Bool {
        UserDefaults.standard.bool(forKey: "composerFocus")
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

    /// `-startSession PROMPT`: taps Start once the sheet is up.
    static func startIfAsked(_ app: AppModel) {
        guard !startAsked, let prompt = UserDefaults.standard.string(forKey: "startSession"),
            let project = app.startable.first, let agent = project.agents.first
        else { return }
        startAsked = true
        app.start(NewSession(project: project.id, agent: agent.id, prompt: prompt == "-" ? "" : prompt))
    }

    static func openFirstIfAsked(_ app: AppModel, path: inout [SessionRef]) {
        guard UserDefaults.standard.bool(forKey: "openFirstSession"), !opened,
            let first = app.sessions.first
        else { return }
        opened = true
        path = [first.id]
    }
}
#endif
