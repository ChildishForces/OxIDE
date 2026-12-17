// A list row whose content slides aside to show an action, over a background
// that stays where it is (D-1797517859). The system's `swipeActions` move
// the whole cell, its background too, so a rounded section loses its corner
// and shows a square gap while a row is swiped; nothing in a `List` can keep
// its background out of that. This slides only the content, masked by the
// section's shape, and otherwise goes as the system's: past halfway open it
// stays open, a swipe across most of the row does the action, and a tap or a
// scroll anywhere closes it (`slidingRows`).

import SwiftUI

struct SlidingRow<ID: Hashable, Content: View>: View {
    let id: ID
    /// The row that's open, one at a time.
    @Binding var open: ID?
    /// Whether it's its section's first or last row, whose corners are round.
    var isFirst = false
    var isLast = false
    /// What the action is called, on its button and to VoiceOver.
    let title: String
    let tap: () -> Void
    let action: () -> Void
    @ViewBuilder let content: Content

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The action's button's width, at rest.
    @ScaledMetric(relativeTo: .subheadline) private var buttonWidth = 68.0
    @State private var width = 0.0
    /// How far the content is to the side (left is negative).
    @State private var offset = 0.0
    /// Where it was when the finger came down; `nil` with no finger on it.
    @State private var start: Double?
    /// Whether the content is aside, or on its way back. The button is only
    /// there then: hidden, VoiceOver would still find it.
    @State private var aside = false
    /// Whether a finger is on it, to choose it.
    @State private var pressed = false
    /// Whether letting go now does the action.
    @State private var full = false

    private var isOpen: Bool { open == id }
    /// How far open is.
    private var reach: Double { buttonWidth + 2 * OxideShape.actionPadding }

    var body: some View {
        Button(action: tap) { content }
            .buttonStyle(RowStyle(pressed: $pressed))
            .accessibilityAction(named: title, action)
            .overlay {
                // A tap on an open row closes it, and chooses nothing.
                if isOpen {
                    Color.clear.contentShape(.rect).onTapGesture { open = nil }
                        .accessibilityHidden(true)
                }
            }
            .offset(x: offset)
            .background(alignment: .trailing) { if aside { button } }
            // Under what slides, not in it: it stays with the background.
            .background(pressed && !aside ? Oxide.fill : .clear)
            .clipShape(shape)
            .contentShape(.rect)
            .gesture(SidewaysPan(isOpen: isOpen, moved: moved, ended: ended))
            .onGeometryChange(for: Double.self) { $0.size.width } action: { width = $0 }
            .sensoryFeedback(.impact(weight: .medium), trigger: full) { _, now in now }
            .onChange(of: isOpen) { if start == nil { settle() } }
            .onChange(of: reach) { if start == nil { settle() } }
            .listRowInsets(EdgeInsets())
            .alignmentGuide(.listRowSeparatorLeading) { _ in OxideShape.rowPadding.leading }
            .alignmentGuide(.listRowSeparatorTrailing) { $0.width - OxideShape.rowPadding.trailing }
    }

    /// The action, in the room the content has left: growing into it, then
    /// as wide as it.
    private var button: some View {
        let room = max(0, -offset)
        let shown = min(1, room / reach)
        return Button(action: act) {
            Text(title)
                .font(Oxide.small).foregroundStyle(.white)
                .lineLimit(1).minimumScaleFactor(0.7)
                .frame(width: max(buttonWidth, room - 2 * OxideShape.actionPadding))
                .frame(maxHeight: .infinity)
                .background(.red, in: OxideShape.rect(OxideShape.card - OxideShape.actionPadding))
        }
        .buttonStyle(.plain)
        .padding(OxideShape.actionPadding)
        .scaleEffect(shown, anchor: .trailing)
        .opacity(shown)
        .allowsHitTesting(isOpen)
    }

    private var shape: UnevenRoundedRectangle {
        let top = isFirst ? OxideShape.card : 0
        let bottom = isLast ? OxideShape.card : 0
        return UnevenRoundedRectangle(
            topLeadingRadius: top, bottomLeadingRadius: bottom,
            bottomTrailingRadius: bottom, topTrailingRadius: top, style: .continuous)
    }

    private func moved(by x: Double) {
        if start == nil {
            start = offset
            aside = true
            // Another row that's open closes as this one starts.
            if !isOpen { open = nil }
        }
        let to = (start ?? 0) + x
        // Past closed it gives less and less, as a scroll view past its end.
        offset = to <= 0 ? max(to, -width) : 40 * (1 - 1 / (to / 70 + 1))
        full = -offset > max(width * 0.6, reach * 1.5)
    }

    private func ended(speed: Double, canceled: Bool) {
        guard start != nil else { return }
        start = nil
        if full && !canceled {
            full = false
            return act()
        }
        full = false
        // Where it would coast to: a flick opens or closes it.
        let to = canceled ? (isOpen ? -reach : 0) : offset + speed * 0.15
        open = to < -reach / 2 ? id : isOpen ? nil : open
        settle()
    }

    private func act() {
        if isOpen { open = nil }
        settle()
        action()
    }

    private func settle() {
        withAnimation(reduceMotion ? nil : .snappy(duration: 0.3)) {
            offset = isOpen ? -reach : 0
        } completion: {
            if !isOpen && start == nil { aside = false }
        }
    }
}

extension View {
    /// Closes a list's open `SlidingRow` when it's tapped or scrolled. Only
    /// while one is: the gesture keeps taps from the list's own buttons.
    func slidingRows<ID: Hashable>(open: Binding<ID?>) -> some View {
        simultaneousGesture(
            TapGesture().onEnded { open.wrappedValue = nil }, isEnabled: open.wrappedValue != nil
        )
        // Not `onScrollPhaseChange`: a `List` doesn't say when it's dragged.
        .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y } action: { _, _ in
            if open.wrappedValue != nil { open.wrappedValue = nil }
        }
    }
}

/// The row as a button: its padding, and whether it's pressed, for the row
/// to fill as the list's own do.
private struct RowStyle: ButtonStyle {
    @Binding var pressed: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(OxideShape.rowPadding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(.rect)
            .onChange(of: configuration.isPressed) { _, now in pressed = now }
    }
}

/// A drag sideways: left, or either way on an open row. Any other is the
/// list's, to scroll.
private struct SidewaysPan: UIGestureRecognizerRepresentable {
    let isOpen: Bool
    let moved: (Double) -> Void
    let ended: (_ speed: Double, _ canceled: Bool) -> Void

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var isOpen = false

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let pan = recognizer as? UIPanGestureRecognizer else { return true }
            let v = pan.velocity(in: pan.view)
            return abs(v.x) > abs(v.y) && (v.x < 0 || isOpen)
        }
    }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let pan = UIPanGestureRecognizer()
        pan.maximumNumberOfTouches = 1
        pan.delegate = context.coordinator
        context.coordinator.isOpen = isOpen
        return pan
    }

    func updateUIGestureRecognizer(_ pan: UIPanGestureRecognizer, context: Context) {
        context.coordinator.isOpen = isOpen
    }

    func handleUIGestureRecognizerAction(_ pan: UIPanGestureRecognizer, context: Context) {
        switch pan.state {
        case .began, .changed: moved(pan.translation(in: pan.view).x)
        case .ended: ended(pan.velocity(in: pan.view).x, false)
        case .cancelled, .failed: ended(0, true)
        default: break
        }
    }
}
