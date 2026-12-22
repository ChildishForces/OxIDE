// New Session: an agent session started on the Mac, in one of its open
// or recent projects (one that isn't open opens in a window of its own),
// with one of the agents that can start there, and a first prompt if
// there is one. The Mac opens it behind the tab it shows; the
// list opens it here once the agent has started it, and the prompt goes
// to it as one sent from the composer would (ADR 0026: the `prompt`
// scope; the Mac still refuses a session in a mode that skips approvals).

import SwiftUI

struct NewSessionView: View {
    /// The project to start in, if the user chose one already.
    var project: String?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var projectId = ""
    @State private var agentId = ""
    @State private var worktree = false
    @State private var prompt = ""
    @State private var asked = false
    @FocusState private var promptFocused: Bool

    var body: some View {
        NavigationStack {
            Form {
                if let why = app.startFailure {
                    Section {
                        Label {
                            Text(why).font(Oxide.small).foregroundStyle(Oxide.text)
                        } icon: {
                            OxideIcon("statusError", size: 16)
                        }
                    } header: {
                        Text("Not started").font(Oxide.smallBold).foregroundStyle(Oxide.error).textCase(nil)
                    }
                    .listRowBackground(Oxide.background)
                }
                Section {
                    Picker("Project", selection: $projectId) {
                        ForEach(app.startable, id: \.id) { p in
                            Text(p.name).tag(p.id)
                        }
                    }
                    Picker("Agent", selection: $agentId) {
                        ForEach(agents, id: \.id) { a in
                            Label {
                                Text(a.name)
                            } icon: {
                                OxideIcon(AgentIcon.icon(a.name), size: 18)
                            }
                            .tag(a.id)
                        }
                    }
                    .pickerStyle(.navigationLink)
                } footer: {
                    Text("It opens on your Mac too, in a tab behind the one you're working in. A project that isn't open there opens in a new window.")
                        .font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                }
                .listRowBackground(Oxide.background)
                // The Mac's choice above a new session's prompt, where the
                // Mac offers it (the project is in a repository).
                if canUseWorktree {
                    Section {
                        Picker("Works in", selection: $worktree) {
                            Text("Local").tag(false)
                            Text("New Worktree").tag(true)
                        }
                    } footer: {
                        Text(
                            worktree
                                ? "On a new branch from your Mac's current commit, in a folder of its own: your working copy isn't touched."
                                : "In the project's folder on your Mac, with your working copy."
                        )
                        .font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                    }
                    .listRowBackground(Oxide.background)
                }
                Section {
                    TextField("What should the agent do? (optional)", text: $prompt, axis: .vertical)
                        .lineLimit(3...10)
                        .focused($promptFocused)
                } header: {
                    Text("Prompt").font(Oxide.smallBold).foregroundStyle(Oxide.text).textCase(nil)
                } footer: {
                    Text("Sent once the agent has started the session. Leave it empty to write it in the session.")
                        .font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                }
                .listRowBackground(Oxide.background)
            }
            .font(Oxide.body)
            .scrollContentBackground(.hidden)
            .background(Oxide.shell)
            .navigationTitle("New Session")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if app.isStarting {
                        ProgressView().accessibilityLabel("Starting")
                    } else {
                        Button("Start") { start() }
                            .disabled(!canStart)
                    }
                }
            }
            .safeAreaInset(edge: .bottom) {
                if app.isStarting {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Starting \(agentName) on \(app.macName ?? "your Mac")…")
                            .font(Oxide.small).foregroundStyle(Oxide.textSecondary)
                    }
                    .padding(.bottom, 12)
                }
            }
        }
        .onAppear {
            app.startSheetOpen = true
            choose()
            #if DEBUG && targetEnvironment(simulator)
            if DebugLaunch.worktree { worktree = true }
            Task {
                try? await Task.sleep(for: .seconds(1))
                DebugLaunch.startIfAsked(app)
            }
            #endif
        }
        .onDisappear {
            app.startSheetOpen = false
            app.startFailure = nil
        }
        .onChange(of: projectId) { keepAgent() }
        .onChange(of: app.startable) { choose() }
        // Started: the list opens it and closes this sheet. Not started:
        // the reason is shown, the choices kept (`newSession` is cleared
        // only by a start that went).
        .onChange(of: app.isStarting) { if !app.isStarting, app.newSession != nil { asked = false } }
        .interactiveDismissDisabled(app.isStarting)
    }

    private var agents: [AgentChoice] {
        app.startable.first { $0.id == projectId }?.agents ?? []
    }

    private var canUseWorktree: Bool {
        app.startable.first { $0.id == projectId }?.worktrees ?? false
    }

    private var agentName: String {
        agents.first { $0.id == agentId }?.name ?? "the agent"
    }

    private var canStart: Bool {
        app.canStart && agents.contains { $0.id == agentId } && !asked
    }

    /// The choices: the last start's if it didn't go, else the project
    /// given (or the first) and its first agent.
    private func choose() {
        if let last = app.newSession, app.startable.contains(where: { $0.id == last.project }) {
            if projectId.isEmpty {
                projectId = last.project
                agentId = last.agent
                worktree = last.worktree
                prompt = last.prompt
            }
        } else if !app.startable.contains(where: { $0.id == projectId }) {
            projectId = project.flatMap { p in app.startable.first { $0.id == p }?.id }
                ?? app.startable.first?.id ?? ""
        }
        keepAgent()
    }

    /// The agent chosen, if the project has it; else its first.
    private func keepAgent() {
        if !agents.contains(where: { $0.id == agentId }) {
            agentId = agents.first?.id ?? ""
        }
    }

    private func start() {
        promptFocused = false
        asked = true
        app.start(
            NewSession(
                project: projectId, agent: agentId, worktree: worktree && canUseWorktree,
                prompt: prompt))
    }
}
