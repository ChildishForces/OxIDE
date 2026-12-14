// A session's transcript as the chat tab shows it: messages, thoughts,
// tool calls, diffs, the plan, usage and notices, with permission cards
// and questions to answer, and the composer below.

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
        .safeAreaInset(edge: .bottom) {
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

struct ComposerView: View {
    let ref: SessionRef
    @Environment(AppModel.self) private var app
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        let working = app.summary(ref)?.state == .working
        let allowed = app.scopes.prompt
        VStack(spacing: 0) {
            Divider()
            if !allowed {
                Text("This iPhone may answer but not send prompts.")
                    .font(.footnote).foregroundStyle(.secondary).padding(10)
            } else {
                HStack(alignment: .bottom, spacing: 8) {
                    TextField("Message the agent", text: $text, axis: .vertical)
                        .lineLimit(1...6)
                        .focused($focused)
                        .padding(8)
                        .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 18))
                    if working {
                        Button {
                            app.act(.stop, session: ref, label: "Stop")
                        } label: {
                            Image(systemName: "stop.circle.fill").font(.title)
                        }
                        .accessibilityLabel("Stop")
                        .disabled(!app.canAct || app.isPending(session: ref))
                    }
                    Button {
                        let prompt = text
                        app.act(.prompt(text: prompt), session: ref, label: "Prompt")
                        text = ""
                        focused = false
                    } label: {
                        Image(systemName: "arrow.up.circle.fill").font(.title)
                    }
                    .accessibilityLabel("Send")
                    .disabled(
                        !app.canAct || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                .padding(.horizontal, 10).padding(.vertical, 8)
            }
        }
        .background(.bar)
        .onChange(of: app.unsent[ref]) { _, prompt in
            // A prompt that wasn't done comes back to be sent again.
            if let prompt, text.isEmpty { text = prompt }
            app.unsent[ref] = nil
        }
    }
}
