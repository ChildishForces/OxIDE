// A session's transcript as the chat tab shows it: messages, thoughts,
// tool calls, diffs, the plan, usage and notices, with permission cards
// and questions to answer, and the composer floating below in Liquid
// Glass, as Messages' does: the transcript scrolls under it, fading out
// at the bottom edge (D-1797272482).

import SwiftUI

struct TranscriptView: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app
    @State private var links = LinkGuard()

    var body: some View {
        let entries = app.transcripts[ref] ?? []
        ScrollViewReader { scroller in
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
            }
            .scrollEdgeEffectStyle(.soft, for: .bottom)
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: entries.last?.id) { _, last in
                if let last { withAnimation { scroller.scrollTo(last, anchor: .bottom) } }
                #if DEBUG && targetEnvironment(simulator)
                DebugLaunch.answerIfAsked(app, ref: ref)
                #endif
            }
            .onAppear {
                if let last = entries.last?.id { scroller.scrollTo(last, anchor: .bottom) }
            }
        }
        // A bar rather than an inset: the transcript scrolls under the
        // composer, and its bottom edge gets the scroll edge effect.
        .safeAreaBar(edge: .bottom) {
            ComposerView(ref: ref)
        }
        .guardingLinks(links)
        .navigationTitle(app.summary(ref)?.title ?? "Session")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { app.open(ref) }
        .onDisappear { app.close(ref) }
        .overlay(alignment: .top) { Toast() }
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
    @State private var text = ""
    @FocusState private var focused: Bool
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
                            .focused($focused)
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
        .onAppear { if text.isEmpty, let debug = DebugLaunch.composerText() { text = debug } }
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
