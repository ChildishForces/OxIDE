// Toasts: short messages that come and go over whatever the app shows, as
// the desktop's do (`crates/oxide-ui/src/kit/widgets/toasts.rs`). This is
// the owner's side: `push` a `Toast`; `ToastStack` draws them, in a window
// of their own (`ToastWindow`).
//
// Each toast has a key saying what it's about. A toast pushed with the key
// of one showing takes its place, and `dismiss(key:)` sends one whose news
// is over (a session answered on the Mac).

import Observation
import SwiftUI

struct Toast {
    enum Level {
        /// Something this iPhone sent was done.
        case done
        case info
        /// Something waits for the user.
        case attention
        case error

        /// How long it shows: the desktop's times (`motion::TOAST_LINGER`,
        /// `TOAST_LINGER_ERROR`), less for what the user just did.
        var linger: Duration {
            switch self {
            case .done: .seconds(3)
            case .info: .seconds(4)
            case .attention, .error: .seconds(8)
            }
        }
    }

    struct Action {
        var title: String
        var run: @MainActor () -> Void
    }

    var key: String
    var level: Level
    var title: String
    /// Text under the title, cut at three lines.
    var body = ""
    /// An icon in place of the level's: whose news it is.
    var icon: String?
    /// A link under the text. Tapping the toast does it too.
    var action: Action?
}

@MainActor @Observable
final class Toaster {
    /// A toast in the stack, moving.
    struct Card: Identifiable {
        let id: Int
        let toast: Toast
        /// How long it has left, counted only while it shows and nothing
        /// holds the stack.
        var left: Duration
        /// Its own height, once laid out (0 until then).
        var height: CGFloat = 0
        /// Laid out, and on its way to its place (or there).
        var arrived = false
        /// Going: fading as it moves away.
        var gone = false
        /// Where it was in the stack when it was sent.
        var from: CGFloat = 0
        /// Moved by a finger.
        var drag = CGSize.zero
    }

    /// How many show at once, stacked (opened out, as many as fit).
    static let visible = 3
    /// The desktop's `SPRING_TOAST`: stiffness 300, critically damped.
    static let spring = Animation.interpolatingSpring(mass: 1, stiffness: 300, damping: 34.64)
    /// Reduce Motion: nothing moves, so only the fade is seen.
    static let fade = Animation.easeOut(duration: 0.2)
    /// Between toasts opened out; how much of each one behind shows.
    static let gap: CGFloat = 10
    static let peek: CGFloat = 10
    /// Until a card sent away has faded and can be dropped.
    private static let leaving: Duration = .milliseconds(450)

    /// Newest first, those going included.
    private(set) var cards: [Card] = []
    /// Opened out into a column by a tap.
    private(set) var expanded = false
    /// The app is in front and unlocked: else none show, and none count
    /// down. Toasts name sessions, so the window hides with the app.
    var isOnScreen = false {
        didSet { if isOnScreen != oldValue { recount() } }
    }
    /// Where the stack is in its window, for touches: all others go through.
    @ObservationIgnored var area = CGRect.zero

    private var nextId = 0
    /// A finger is on a toast.
    private var held = false
    private var countdown: Task<Void, Never>?
    private var countingSince: ContinuousClock.Instant?

    var showing: [Card] { cards.filter { !$0.gone } }

    private var motion: Animation {
        UIAccessibility.isReduceMotionEnabled ? Self.fade : Self.spring
    }

    // MARK: The owner's side

    func push(_ toast: Toast) {
        settle()
        if let i = cards.firstIndex(where: { !$0.gone && $0.toast.key == toast.key }) {
            send(cards[i].id)
        }
        nextId += 1
        // VoiceOver takes a while to get to a toast with something to do.
        let reading = UIAccessibility.isVoiceOverRunning && toast.action != nil
        cards.insert(
            Card(id: nextId, toast: toast, left: reading ? .seconds(20) : toast.level.linger), at: 0)
        if isOnScreen {
            AccessibilityNotification.Announcement(
                [toast.title, toast.body].filter { !$0.isEmpty }.joined(separator: ". ")
            ).post()
            switch toast.level {
            case .attention: UINotificationFeedbackGenerator().notificationOccurred(.warning)
            case .error: UINotificationFeedbackGenerator().notificationOccurred(.error)
            case .done, .info: break
            }
        }
        recount()
    }

    /// Sends the toast about `key`, if it's still there.
    func dismiss(key: String) {
        for c in showing where c.toast.key == key { dismiss(c.id) }
    }

    /// Takes every toast away at once: what they say must not be shown any
    /// longer (a Mac forgotten, or that revoked this iPhone).
    func clear() {
        cards = []
        expanded = false
        held = false
        recount()
    }

    // MARK: The stack's side

    func dismiss(_ id: Int) {
        settle()
        send(id)
        recount()
    }

    func act(_ id: Int) {
        guard let card = showing.first(where: { $0.id == id }) else { return }
        dismiss(id)
        card.toast.action?.run()
    }

    func expand(_ on: Bool) {
        guard on != expanded else { return }
        settle()
        withAnimation(motion) { expanded = on }
        recount()
    }

    /// A card was laid out: the first time, it sets off from above its
    /// place.
    func measured(_ id: Int, height: CGFloat) {
        guard let i = cards.firstIndex(where: { $0.id == id }), cards[i].height != height else { return }
        cards[i].height = height
        guard !cards[i].arrived else { return }
        // After the frame that draws it where it starts from.
        Task {
            guard let i = cards.firstIndex(where: { $0.id == id }) else { return }
            withAnimation(motion) { cards[i].arrived = true }
        }
    }

    /// A finger moves toast `id`: it follows up and to the sides, and gives
    /// only a little when pulled down.
    func drag(_ id: Int, by t: CGSize) {
        guard let i = cards.firstIndex(where: { $0.id == id && !$0.gone }) else { return }
        if !held {
            settle()
            held = true
            recount()
        }
        cards[i].drag =
            abs(t.width) > abs(t.height)
            ? CGSize(width: t.width, height: 0)
            : CGSize(width: 0, height: t.height < 0 ? t.height : 12 * (1 - exp(-t.height / 60)))
    }

    /// The finger lifted, on its way to `end`: far or fast enough sends the
    /// toast the way it was going; pulled down, the stack opens out.
    func drop(_ id: Int, at t: CGSize, end: CGSize) {
        settle()
        held = false
        defer { recount() }
        guard let i = cards.firstIndex(where: { $0.id == id && !$0.gone }) else { return }
        let across = abs(t.width) > abs(t.height)
        let (moved, going) = across ? (abs(t.width), abs(end.width)) : (-t.height, -end.height)
        let sameWay = !across || (t.width < 0) == (end.width < 0)
        if sameWay, moved > Self.swipe || going > Self.flick {
            if across { cards[i].drag.width = t.width }
            send(id, across: across ? (t.width < 0 ? -1 : 1) : nil)
            return
        }
        if !across, t.height > 20, showing.count > 1 { expand(true) }
        withAnimation(motion) { cards[i].drag = .zero }
    }

    /// The system took the touch.
    func cancelDrag() {
        guard held else { return }
        settle()
        held = false
        withAnimation(motion) {
            for i in cards.indices where !cards[i].gone { cards[i].drag = .zero }
        }
        recount()
    }

    /// A swipe this far, or one that would have gone this far, sends it.
    private static let swipe: CGFloat = 45
    private static let flick: CGFloat = 120

    private func send(_ id: Int, across: CGFloat? = nil) {
        guard let i = cards.firstIndex(where: { $0.id == id && !$0.gone }) else { return }
        let ahead = showing.prefix { $0.id != id }
        cards[i].from =
            expanded
            ? ahead.reduce(0) { $0 + $1.height + Self.gap }
            : CGFloat(min(ahead.count, Self.visible - 1)) * Self.peek
        withAnimation(motion) {
            cards[i].gone = true
            if let across { cards[i].drag.width = across * 500 }
            if showing.count < 2 { expanded = false }
        }
        Task {
            try? await Task.sleep(for: Self.leaving)
            cards.removeAll { $0.id == id }
        }
    }

    // MARK: Counting down

    /// Takes the time passed off those that were counting.
    private func settle() {
        guard let since = countingSince else { return }
        countingSince = nil
        let passed = ContinuousClock.now - since
        for id in showing.prefix(Self.visible).map(\.id) {
            if let i = cards.firstIndex(where: { $0.id == id }) { cards[i].left -= passed }
        }
    }

    /// Waits for the next one due to go: one timer, and none while nothing
    /// counts (none showing, a finger on one, opened out, the app away).
    private func recount() {
        settle()
        countdown?.cancel()
        countdown = nil
        guard isOnScreen, !held, !expanded,
            let next = showing.prefix(Self.visible).map(\.left).min()
        else { return }
        countingSince = .now
        countdown = Task { [weak self] in
            try? await Task.sleep(for: max(next, .zero))
            guard !Task.isCancelled, let self else { return }
            self.settle()
            for c in self.showing.prefix(Self.visible) where c.left <= .milliseconds(20) {
                self.send(c.id)
            }
            self.recount()
        }
    }
}
