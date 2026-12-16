// A session's transcript as the chat tab shows it: messages, thoughts,
// tool calls, diffs, the plan, usage and notices, with permission cards
// and questions to answer, and the composer floating below in Liquid
// Glass, as Messages' does. The list is UIKit's (`ChatViewController`),
// its rows SwiftUI (D-1797272482).

import SwiftUI

struct TranscriptView: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app
    @State private var links = LinkGuard()

    var body: some View {
        let entries = app.transcripts[ref] ?? []
        ChatView(
            session: ref, notices: notices(app.transcripts[ref]), entries: entries, app: app,
            openURL: links.action
        )
        // The list lays itself out under the bars, the home indicator and
        // the keyboard, from its own safe area.
        .ignoresSafeArea()
        #if DEBUG && targetEnvironment(simulator)
        .onChange(of: entries.last?.id) { DebugLaunch.answerIfAsked(app, ref: ref) }
        #endif
        .guardingLinks(links)
        .navigationTitle(app.summary(ref)?.title ?? "Session")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { app.open(ref) }
        .onDisappear { app.close(ref) }
        .overlay(alignment: .top) { Toast() }
    }

    /// The rows above the entries.
    private func notices(_ entries: [Entry]?) -> [ChatRow] {
        var rows: [ChatRow] = []
        if app.cachedOnly.contains(ref) { rows.append(.cached) }
        switch entries {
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

/// "Allow sent to My Mac." for a moment after an act is done.
struct Toast: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        if let text = app.toast {
            Text(text)
                .font(Oxide.smallMedium)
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
/// agent is working. The text, the icons and the send button's blue are the
/// desktop composer's (D-1797297111).
struct ComposerView: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app
    @State private var text = ""
    @FocusState private var focused: Bool
    @Namespace private var glass
    /// The send button's box, and the capsule's height on one line.
    private static let button: CGFloat = 44

    var body: some View {
        let working = app.summary(ref)?.state == .working
        let hasText = !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        GlassEffectContainer(spacing: 8) {
            if !app.scopes.prompt {
                Text("This iPhone may answer but not send prompts.")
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
                    // Only the field sizes the capsule: the send button
                    // floats over its trailing end, in room the field keeps
                    // for it, so it never changes the composer's height.
                    TextField("Describe a task", text: $text, axis: .vertical)
                        .font(Oxide.body)
                        .lineLimit(1...6)
                        .focused($focused)
                        .padding(.leading, 16)
                        .padding(.trailing, hasText ? Self.button : 16)
                        .padding(.vertical, 11)
                        .frame(minHeight: Self.button)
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
                                .accessibilityLabel("Send")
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
            if let prompt, text.isEmpty { text = prompt }
            app.unsent[ref] = nil
        }
    }

    private func send() {
        let prompt = text
        app.act(.prompt(text: prompt), session: ref, label: "Prompt")
        text = ""
        focused = false
    }
}
