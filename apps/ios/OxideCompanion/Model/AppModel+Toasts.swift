// What the app says in toasts: what this iPhone sent was done, and what
// happens in sessions the user isn't looking at (one waits for a response,
// or has finished). What failed is still said in an alert: it explains
// itself at length, and mustn't go by unseen.

import Foundation

/// Where a toast's link leads: a session, or the list (nil). Each has a
/// number of its own, so the same place can be asked for twice.
struct Destination: Equatable {
    var number = 0
    var session: SessionRef?
}

/// What the toasts have already told of one Mac's sessions.
struct Told {
    /// Its list came since it was chosen. The first is where things stand,
    /// not news.
    var listed = false
    /// When each session was last used, as of its last rest: a turn moves
    /// that on. An agent only opening its session also counts as working,
    /// but doesn't.
    var rested: [SessionRef: UInt64] = [:]
    var asks: Set<String> = []
}

extension AppModel {
    private var macTitle: String { macName ?? "your Mac" }

    // MARK: What this iPhone sent

    func toastSent(_ act: PendingAct?) {
        var toast = Toast(
            key: "sent", level: .done, title: "\(act?.label ?? "Done") sent to \(macTitle)")
        if let act, act.prompt != nil { toast.body = Self.excerpt(act) }
        toaster.push(toast)
    }

    /// A session started with no prompt (one sent says so itself).
    func toastStarted(_ start: NewSession) {
        let agent = projects.first { $0.id == start.project }?.agents.first { $0.id == start.agent }?.name
        toaster.push(
            Toast(
                key: "sent", level: .done, title: "Session started on \(macTitle)", body: agent ?? ""))
    }

    /// A prompt in a line or so, or what was sent without words.
    private static func excerpt(_ act: PendingAct) -> String {
        let words = (act.prompt ?? "").split(whereSeparator: \.isWhitespace).prefix(40)
        if !words.isEmpty { return words.joined(separator: " ") }
        switch act.media.count {
        case 0: return ""
        case 1: return "1 attachment"
        case let n: return "\(n) attachments"
        }
    }

    // MARK: What happens in sessions

    /// The Mac's list came: what's new in sessions not on the screen.
    func toastChanges(from old: [SessionSummary]) {
        let before = Dictionary(old.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        for s in sessions {
            let was = before[s.id]
            let rested = told.rested[s.id]
            if s.state == .idle { told.rested[s.id] = s.updated }
            guard told.listed, !isOpen(s.id) else { continue }
            if s.state == .waiting {
                // Another request while one waits is news too.
                if was?.state != .waiting || s.waiting > (was?.waiting ?? 0) {
                    push(
                        s, .attention,
                        s.waiting > 1
                            ? "\(s.agent) is waiting for \(s.waiting) responses."
                            : "\(s.agent) is waiting for a response.")
                }
            } else if s.state == .failed {
                if was?.state != .failed { push(s, .error, "\(s.agent) stopped with an error.") }
            } else if s.state == .idle, was?.state == .working, s.updated > rested ?? 0 {
                push(s, .info, "\(s.agent) has finished.")
            } else if s.state != was?.state {
                // Answered on the Mac, or at work again.
                toaster.dismiss(key: Self.key(s.id))
            }
        }
        let listed = Set(sessions.map(\.id))
        for gone in before.keys where !listed.contains(gone) {
            toaster.dismiss(key: Self.key(gone))
        }
        told.listed = true
    }

    private func push(_ s: SessionSummary, _ level: Toast.Level, _ body: String) {
        let ref = s.id
        toaster.push(
            Toast(
                key: Self.key(ref), level: level,
                title: s.title.isEmpty ? "Untitled session" : s.title, body: body,
                icon: AgentIcon.icon(s.agent),
                action: .init(title: "Open") { [weak self] in self?.go(to: ref) }))
    }

    /// The Mac's asks came. One for a session shows as that session
    /// waiting; one of none is at the top of the list, so it's only told
    /// over a session.
    func toastAsks() {
        for a in otherAsks where told.asks.insert(a.id).inserted && hasOpenSession {
            toaster.push(
                Toast(
                    key: "ask:\(a.id)", level: .attention, title: a.title, body: a.text,
                    action: .init(title: "Show") { [weak self] in self?.go(to: nil) }))
        }
        let now = Set(asks.map(\.id))
        for id in told.asks where !now.contains(id) { toaster.dismiss(key: "ask:\(id)") }
        told.asks.formIntersection(now)
    }

    /// The user opened `ref`: its news is in front of them.
    func toastsRead(_ ref: SessionRef) { toaster.dismiss(key: Self.key(ref)) }

    private func go(to session: SessionRef?) {
        destination = Destination(number: destination.number + 1, session: session)
    }

    private static func key(_ s: SessionRef) -> String { "session:\(s.project):\(s.session)" }
}
