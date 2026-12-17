// The toasts as they're drawn: the desktop's stack (D-1086), hung from the
// top of the screen instead, where a phone's thumb, keyboard and composer
// aren't. The newest is in front; each behind shows its bottom edge, a
// little narrower. A tap opens several out into a column; a swipe up or to
// a side sends one away. Every move is the desktop's spring.

import SwiftUI
import UIKit

struct ToastStack: View {
    let toaster: Toaster
    @Environment(\.accessibilityReduceMotion) private var still

    /// How much smaller each one behind is (the desktop's).
    private static let shrink: CGFloat = 0.05
    /// Under the status bar: past a navigation bar, a sheet's too, so its
    /// buttons can still be tapped.
    private static let top: CGFloat = 62
    private static let widest: CGFloat = 420
    private static let more: CGFloat = 26

    /// Where a card is.
    private struct Place {
        var y: CGFloat = 0
        var scale: CGFloat = 1
        var height: CGFloat?
        var opacity: Double = 1
        var content: Double = 1
    }

    var body: some View {
        GeometryReader { screen in
            let room = screen.size.height - Self.top - 16
            let layout = places(room: room)
            ZStack(alignment: .top) {
                // Where touches are the toasts' (`ToastWindow`).
                Color.clear
                    .frame(height: max(layout.bottom, 0))
                    .onGeometryChange(for: CGRect.self) {
                        $0.frame(in: .global)
                    } action: {
                        toaster.area = $0
                    }
                if layout.waiting > 0 {
                    Text("+\(layout.waiting) more")
                        .font(Oxide.captionMedium)
                        .foregroundStyle(Oxide.textSecondary)
                        .padding(.horizontal, 10)
                        .frame(height: Self.more)
                        .background(Oxide.popup, in: Capsule())
                        .overlay(Capsule().strokeBorder(Oxide.popupBorder, lineWidth: 1))
                        .offset(y: layout.bottom - Self.more)
                        .transition(.opacity)
                        .onTapGesture { toaster.expand(true) }
                }
                ForEach(toaster.cards) { card in
                    let place = layout.places[card.id] ?? Place()
                    ToastCard(
                        card: card, toaster: toaster, content: place.content, height: place.height
                    )
                    .scaleEffect(still ? 1 : place.scale, anchor: .bottom)
                    .offset(x: card.drag.width, y: place.y + card.drag.height)
                    .opacity(place.opacity)
                    .zIndex(Double(card.id))
                    .allowsHitTesting(!card.gone && place.opacity > 0)
                    // Those behind are read once the stack is opened out.
                    .accessibilityHidden(card.gone || place.content < 1)
                }
            }
            .frame(maxWidth: Self.widest, alignment: .top)
            .padding(.horizontal, 12)
            .padding(.top, Self.top)
            .frame(maxWidth: .infinity, alignment: .top)
        }
        .oxideStyle()
    }

    /// Each card's place, the stack's bottom, and how many wait their turn
    /// unseen.
    private func places(room: CGFloat) -> (places: [Int: Place], bottom: CGFloat, waiting: Int) {
        var places: [Int: Place] = [:]
        // One not laid out yet moves nothing: the others make room as it
        // sets off.
        let showing = toaster.showing.filter(\.arrived)
        let front = showing.first?.height ?? 0
        let shown = toaster.expanded ? fits(showing.map(\.height), room) : min(showing.count, Toaster.visible)
        var next: CGFloat = 0
        var last: CGFloat = 0
        var bottom: CGFloat = 0
        for (i, card) in showing.enumerated() {
            var p = Place(height: card.height)
            if toaster.expanded {
                if i < shown { last = next }
                p.y = last
                if i < shown {
                    bottom = next + card.height
                    next = bottom + Toaster.gap
                }
            } else {
                let k = CGFloat(min(i, Toaster.visible - 1))
                p.y = k * Toaster.peek
                p.scale = 1 - Self.shrink * k
                p.content = i == 0 ? 1 : 0
                p.height = front
                if i < shown { bottom = front + k * Toaster.peek }
            }
            if i >= shown { p.opacity = 0 }
            places[card.id] = p
        }
        // Those coming start from above the screen, and those going leave
        // that way (a side's swipe carries on instead).
        for card in toaster.cards where card.gone || !card.arrived {
            let up = !still && (!card.gone || card.drag.width == 0)
            places[card.id] = Place(
                y: up ? -card.height - Self.top : card.from,
                height: card.height > 0 ? card.height : nil, opacity: 0)
        }
        let waiting = showing.count - shown
        if waiting > 0 { bottom += 8 + Self.more }
        return (places, bottom, waiting)
    }

    /// How many of `heights` fit opened out in `room`: all, or as many as
    /// leave room for "+N more" (at least one).
    private func fits(_ heights: [CGFloat], _ room: CGFloat) -> Int {
        let all = heights.reduce(0, +) + Toaster.gap * CGFloat(max(heights.count - 1, 0))
        if all <= room { return heights.count }
        var used = 8 + Self.more - Toaster.gap
        var n = 0
        for h in heights {
            if n > 0, used + Toaster.gap + h > room { break }
            used += Toaster.gap + h
            n += 1
        }
        return n
    }
}

private struct ToastCard: View {
    let card: Toaster.Card
    let toaster: Toaster
    /// Its text's opacity: none behind the front one.
    let content: Double
    /// The front one's height, for one behind.
    let height: CGFloat?
    @GestureState private var dragging = false

    private static let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)

    var body: some View {
        let toast = card.toast
        HStack(spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                icon
                VStack(alignment: .leading, spacing: 3) {
                    Text(toast.title)
                        .font(Oxide.smallBold)
                        .foregroundStyle(Oxide.text)
                        .lineLimit(2)
                    if !toast.body.isEmpty {
                        Text(toast.body)
                            .font(Oxide.small)
                            .foregroundStyle(Oxide.textSecondary)
                            .lineLimit(3)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if let action = toast.action {
                Button { toaster.act(card.id) } label: {
                    Text(action.title).font(Oxide.smallMedium).foregroundStyle(Oxide.link)
                        .padding(8).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .padding(-8)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, 16).padding(.vertical, 14)
        .onGeometryChange(for: CGFloat.self) {
            $0.size.height
        } action: {
            toaster.measured(card.id, height: $0)
        }
        .opacity(content)
        .frame(height: height, alignment: .top)
        // Solid, so one never shows through another.
        .background(Oxide.popup, in: Self.shape)
        .clipShape(Self.shape)
        .overlay(Self.shape.strokeBorder(Oxide.popupBorder, lineWidth: 1))
        .background {
            Self.shape.fill(Oxide.popup)
                .shadow(color: Oxide.shadow.opacity(0.8), radius: 14, y: 6)
        }
        .contentShape(Self.shape)
        .onTapGesture { tap() }
        .gesture(
            DragGesture(minimumDistance: 6, coordinateSpace: .global)
                .updating($dragging) { _, on, _ in on = true }
                .onChanged { toaster.drag(card.id, by: $0.translation) }
                .onEnded {
                    toaster.drop(card.id, at: $0.translation, end: $0.predictedEndTranslation)
                }
        )
        // `onEnded` isn't called when the system takes the touch.
        .onChange(of: dragging) { if !dragging { toaster.cancelDrag() } }
        .accessibilityElement(children: .combine)
        .accessibilityAction(.escape) { toaster.dismiss(card.id) }
        .accessibilityAction(named: "Dismiss") { toaster.dismiss(card.id) }
    }

    /// Several: opens them out. Else does what it offers.
    private func tap() {
        if !toaster.expanded, toaster.showing.count > 1 {
            toaster.expand(true)
        } else if card.toast.action != nil {
            toaster.act(card.id)
        }
    }

    private var icon: some View {
        let level =
            switch card.toast.level {
            case .done: "testPassed"
            case .info, .attention: "statusInfo"
            case .error: "statusError"
            }
        return OxideIcon(card.toast.icon ?? level, size: 18)
            .overlay(alignment: .topTrailing) {
                // As in the session list: something waits for the user.
                if card.toast.level == .attention {
                    Circle().fill(Oxide.attention)
                        .frame(width: 8, height: 8)
                        .overlay(Circle().stroke(Oxide.popup, lineWidth: 1.5))
                        .offset(x: 3, y: -3)
                }
            }
    }
}

// MARK: The window

/// The toasts' window, over the app's own: a sheet covers everything in the
/// app's window, toasts there included. It takes only the touches on a
/// toast, and is hidden while there are none, or while the app isn't in
/// front and unlocked (toasts name sessions, and the app switcher's picture
/// must not).
@MainActor
final class ToastWindow {
    private var window: UIWindow?
    private let toaster: Toaster

    init(_ toaster: Toaster) {
        self.toaster = toaster
        follow()
    }

    /// Shows or hides the window as the toasts come and go.
    private func follow() {
        let show = withObservationTracking {
            toaster.isOnScreen && !toaster.cards.isEmpty
        } onChange: { [weak self] in
            onMain { [weak self] in self?.follow() }
        }
        if show, window == nil { open() }
        if window?.isHidden == show { window?.isHidden = !show }
    }

    private func open() {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first
        else { return }
        let root = UIHostingController(rootView: ToastStack(toaster: toaster))
        root.view.backgroundColor = .clear
        let w = PassingWindow(windowScene: scene)
        w.toaster = toaster
        w.windowLevel = .normal + 1
        w.rootViewController = root
        window = w
    }
}

private final class PassingWindow: UIWindow {
    weak var toaster: Toaster?

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard let toaster else { return nil }
        if toaster.area.contains(point) { return super.hitTest(point, with: event) }
        // A touch anywhere else closes an opened stack, and still goes
        // where it was meant.
        if toaster.expanded, event?.type == .touches {
            Task { toaster.expand(false) }
        }
        return nil
    }
}
