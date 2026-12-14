// A session's transcript as the chat tab shows it: messages, thoughts,
// tool calls, diffs, the plan, usage and notices, with permission cards
// and questions to answer, and the composer floating below in Liquid
// Glass, as Messages' does: the transcript scrolls under it, fading out
// at the bottom edge (D-1797272482). The transcript keeps its bottom
// edge where it was when the keyboard comes and goes, so it moves with
// the keyboard; a tap on it that no control takes dismisses the keyboard.

import SwiftUI
import UIKit

struct TranscriptView: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app
    @State private var links = LinkGuard()
    /// The composer's field has focus: the keyboard is up.
    @FocusState private var composing: Bool
    /// Where the transcript is scrolled; it opens at the bottom.
    @State private var position = ScrollPosition(edge: .bottom)
    /// The scroll view under the transcript, and how far the keyboard
    /// lifts it; kept outside SwiftUI's state, so they don't redraw.
    @State private var keyboard = KeyboardFollower()

    var body: some View {
        let entries = app.transcripts[ref] ?? []
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                if app.cachedOnly.contains(ref) {
                    Label("Saved copy. Your Mac can't be reached right now.", systemImage: "clock")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                if entries.isEmpty {
                    Text(app.link == .connected ? "Loading…" : "Nothing saved for this session.")
                        .foregroundStyle(.secondary)
                }
                ForEach(entries, id: \.id) { entry in
                    EntryView(entry: entry, session: ref)
                        .id(entry.id)
                }
            }
            .padding()
            .background(ScrollViewFinder { keyboard.scrollView = $0 })
        }
        .scrollPosition($position)
        .defaultScrollAnchor(.bottom)
        .scrollEdgeEffectStyle(.soft, for: .bottom)
        .scrollDismissesKeyboard(.interactively)
        // When the keyboard comes or goes, the transcript keeps its distance
        // from its bottom, so it moves in lockstep with the keyboard, as
        // Messages' does (`KeyboardFollower`). Neither SwiftUI's anchors nor
        // following the scroll geometry do: the keyboard changes the scroll
        // view's insets, which a bottom anchor ignores, and the geometry
        // changes a frame or two after the keyboard has started.
        .onScrollGeometryChange(for: [CGFloat].self) { geometry in
            [geometry.contentOffset.y, geometry.contentSize.height, geometry.contentInsets.bottom]
        } action: { _, _ in
            keyboard.track()
        }
        .onReceive(
            NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)
        ) { note in
            keyboard.follow(note)
        }
        // A tap no control takes (buttons, links and cards take theirs
        // first) dismisses the keyboard.
        .contentShape(.rect)
        .onTapGesture { composing = false }
        .onChange(of: entries.last?.id) { _, last in
            if last != nil { withAnimation { position.scrollTo(edge: .bottom) } }
            #if DEBUG && targetEnvironment(simulator)
            DebugLaunch.answerIfAsked(app, ref: ref)
            #endif
        }
        // A bar rather than an inset: the transcript scrolls under the
        // composer, and its bottom edge gets the scroll edge effect.
        .safeAreaBar(edge: .bottom) {
            ComposerView(ref: ref, focused: $composing)
        }
        .guardingLinks(links)
        .navigationTitle(app.summary(ref)?.title ?? "Session")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { app.open(ref) }
        .onDisappear { app.close(ref) }
        .overlay(alignment: .top) { Toast() }
    }
}

/// Moves the transcript's scroll view with the keyboard: when the keyboard
/// lifts the composer, the offset changes by as much, in a UIKit animation
/// with the keyboard's own duration and curve begun from its notification,
/// so Core Animation runs the two together. (A SwiftUI spring doesn't match
/// the keyboard's curve.)
@MainActor
private final class KeyboardFollower {
    weak var scrollView: UIScrollView?
    /// How far the keyboard lifts the composer now.
    private var lift: CGFloat = 0
    /// How far the transcript is scrolled up from its bottom, and the bottom
    /// inset then: what the keyboard keeps when it comes or goes.
    private var fromBottom: CGFloat = 0
    private var inset: CGFloat = 0

    /// Notes where the transcript is, after any scroll or layout.
    func track() {
        guard let scroll = scrollView else { return }
        inset = scroll.adjustedContentInset.bottom
        fromBottom = Self.bottom(scroll, inset: inset) - scroll.contentOffset.y
    }

    func follow(_ note: Notification) {
        guard let info = note.userInfo,
            let end = info[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect,
            let screen = note.object as? UIScreen,
            let scroll = scrollView
        else { return }
        let duration = info[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0.25
        let curve = info[UIResponder.keyboardAnimationCurveUserInfoKey] as? UInt ?? 7
        // The keyboard covers the screen from its top down; the composer sits
        // above the bottom safe area, so it rises by the rest.
        let covered = max(0, screen.bounds.maxY - end.minY)
        let lift = max(0, covered - (scroll.window?.safeAreaInsets.bottom ?? 0))
        let change = lift - self.lift
        self.lift = lift
        guard change != 0 else { return }
        // SwiftUI has usually changed the inset by the time this is called;
        // if not, it will.
        let before = inset
        var after = scroll.adjustedContentInset.bottom
        if abs(after - before) < 0.5 { after = before + change }
        let lowest = -scroll.adjustedContentInset.top
        let to = Self.clamp(Self.bottom(scroll, inset: after) - fromBottom, lowest, Self.bottom(scroll, inset: after))
        inset = after
        // SwiftUI moves the offset itself when it must (when the transcript
        // is at its bottom, or the smaller inset leaves it past the end), in
        // the keyboard's animation, before this is called. UIKit adds
        // animations of a scroll view's bounds together, so animating it
        // again would move the transcript twice: move only what it didn't.
        let now = scroll.contentOffset.y
        guard abs(now - to) >= 0.5 else { return }
        UIView.animate(
            withDuration: duration, delay: 0,
            options: [UIView.AnimationOptions(rawValue: curve << 16)]
        ) {
            scroll.contentOffset.y = to
        }
    }

    /// The offset that shows the transcript's bottom with that bottom inset.
    private static func bottom(_ scroll: UIScrollView, inset: CGFloat) -> CGFloat {
        scroll.contentSize.height + inset - scroll.bounds.height
    }

    private static func clamp(_ value: CGFloat, _ low: CGFloat, _ high: CGFloat) -> CGFloat {
        min(max(value, low), max(low, high))
    }
}

/// Finds the `UIScrollView` a SwiftUI `ScrollView` is drawn by, from a view
/// inside its content.
private struct ScrollViewFinder: UIViewRepresentable {
    let found: (UIScrollView) -> Void

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        return view
    }

    func updateUIView(_ view: UIView, context: Context) {
        DispatchQueue.main.async {
            var parent = view.superview
            while let current = parent, !(current is UIScrollView) { parent = current.superview }
            if let scroll = parent as? UIScrollView { found(scroll) }
        }
    }
}

/// "Allow sent to My Mac." for a moment after an act is done.
struct Toast: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        if let text = app.toast {
            Text(text)
                .font(.footnote.weight(.medium))
                .padding(.horizontal, 14).padding(.vertical, 8)
                .background(.thinMaterial, in: Capsule())
                .padding(.top, 8)
                .transition(.move(edge: .top).combined(with: .opacity))
                .task(id: text) {
                    try? await Task.sleep(for: .seconds(2))
                    app.toast = nil
                }
        }
    }
}

/// The prompt field and its buttons, floating over the transcript in Liquid
/// Glass with no bar behind them: a capsule holding the field and, once
/// there's text, the send button; beside it a round Stop button while the
/// agent is working.
struct ComposerView: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app
    /// The transcript's focus state, so a tap on it can dismiss the keyboard.
    var focused: FocusState<Bool>.Binding
    @State private var text = ""
    @Namespace private var glass

    var body: some View {
        let working = app.summary(ref)?.state == .working
        let hasText = !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        GlassEffectContainer(spacing: 8) {
            if !app.scopes.prompt {
                Text("This iPhone may answer but not send prompts.")
                    .font(.footnote).foregroundStyle(.secondary)
                    .padding(.horizontal, 16).padding(.vertical, 10)
                    .glassEffect(.regular, in: .capsule)
            } else {
                HStack(alignment: .bottom, spacing: 8) {
                    if working {
                        Button {
                            app.act(.stop, session: ref, label: "Stop")
                        } label: {
                            Image(systemName: "stop.fill")
                                .font(.body.weight(.semibold))
                                .frame(width: 44, height: 44)
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(.red)
                        .glassEffect(.regular.interactive(), in: .circle)
                        .glassEffectID("stop", in: glass)
                        .accessibilityLabel("Stop")
                        .disabled(!app.canAct || app.isPending(session: ref))
                    }
                    HStack(alignment: .bottom, spacing: 4) {
                        TextField("Message the agent", text: $text, axis: .vertical)
                            .lineLimit(1...6)
                            .focused(focused)
                            .padding(.leading, 16)
                            .padding(.trailing, hasText ? 0 : 16)
                            .padding(.vertical, 11)
                        if hasText {
                            Button(action: send) {
                                Image(systemName: "arrow.up.circle.fill")
                                    .font(.system(size: 32))
                                    .symbolRenderingMode(.palette)
                                    .foregroundStyle(.white, Color.accentColor)
                            }
                            .buttonStyle(.plain)
                            .padding(6)
                            .accessibilityLabel("Send")
                            .disabled(!app.canAct)
                            .opacity(app.canAct ? 1 : 0.4)
                            .transition(.scale.combined(with: .opacity))
                        }
                    }
                    .frame(minHeight: 44)
                    .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22))
                    .glassEffectID("field", in: glass)
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
        .animation(.smooth(duration: 0.25), value: hasText)
        .animation(.smooth(duration: 0.25), value: working)
        #if DEBUG && targetEnvironment(simulator)
        .onAppear {
            if text.isEmpty, let debug = DebugLaunch.composerText() { text = debug }
            if DebugLaunch.composerFocus() {
                Task {
                    try? await Task.sleep(for: .seconds(3))
                    focused.wrappedValue = true
                }
            }
        }
        #endif
        .onChange(of: app.unsent[ref]) { _, prompt in
            // A prompt that wasn't done comes back to be sent again.
            if let prompt, text.isEmpty { text = prompt }
            app.unsent[ref] = nil
        }
    }

    private func send() {
        let prompt = text
        app.act(.prompt(text: prompt), session: ref, label: "Prompt")
        text = ""
        focused.wrappedValue = false
    }
}
