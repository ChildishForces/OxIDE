// The session list: every agent session the Mac lets this iPhone see, its
// project, agent and state, and how many cards wait for an answer.

import SwiftUI

struct SessionListView: View {
    @Environment(AppModel.self) private var app
    @State private var showSettings = false
    @State private var path: [SessionRef] = []

    var body: some View {
        NavigationStack(path: $path) {
            List {
                Section {
                    ConnectionRow()
                }
                let sessions = app.listed
                if sessions.isEmpty {
                    Section {
                        Text(emptyText).foregroundStyle(.secondary)
                    }
                } else {
                    ForEach(projects(sessions), id: \.self) { project in
                        Section(project) {
                            ForEach(sessions.filter { $0.projectName == project }, id: \.id) { s in
                                NavigationLink(value: s.id) { SessionRow(session: s) }
                            }
                        }
                    }
                }
            }
            .navigationTitle(app.macName ?? app.mac?.name ?? "OxIDE")
            .navigationDestination(for: SessionRef.self) { ref in
                TranscriptView(ref: ref)
            }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Settings", systemImage: "gearshape") { showSettings = true }
                }
            }
            .sheet(isPresented: $showSettings) { SettingsView() }
            .refreshable { app.retryNow() }
        }
        #if DEBUG && targetEnvironment(simulator)
        .onChange(of: app.sessions.count) { DebugLaunch.openFirstIfAsked(app, path: &path) }
        #endif
    }

    private var emptyText: String {
        switch app.link {
        case .connected:
            app.scopes.watch
                ? "No agent sessions are open on your Mac."
                : "This iPhone isn't allowed to see sessions. You can allow it on your Mac in Settings ▸ Tools ▸ Mobile Devices."
        default:
            "Nothing to show until your Mac can be reached."
        }
    }

    private func projects(_ sessions: [SessionSummary]) -> [String] {
        var seen: [String] = []
        for s in sessions where !seen.contains(s.projectName) { seen.append(s.projectName) }
        return seen
    }
}

struct ConnectionRow: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        switch app.link {
        case .connected:
            Label("Connected", systemImage: "checkmark.circle.fill")
                .foregroundStyle(.green)
        case .connecting, .idle:
            HStack {
                ProgressView()
                Text("Connecting…").foregroundStyle(.secondary)
            }
        case .offline(let why, let retry):
            VStack(alignment: .leading, spacing: 6) {
                Label("Not connected", systemImage: "wifi.exclamationmark")
                    .foregroundStyle(.orange)
                Text(why).font(.footnote).foregroundStyle(.secondary)
                if let retry {
                    Text("Trying again in \(retry) s.").font(.footnote).foregroundStyle(.secondary)
                }
                Button("Try Again") { app.retryNow() }.font(.footnote)
            }
        }
    }
}

struct SessionRow: View {
    let session: SessionSummary

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text(session.title.isEmpty ? "Untitled session" : session.title)
                    .font(.body.weight(.medium))
                    .lineLimit(2)
                Spacer()
                StateBadge(session: session)
            }
            HStack(spacing: 6) {
                Text(session.agent)
                if session.updated > 0 {
                    Text("·")
                    Text(
                        Date(timeIntervalSince1970: TimeInterval(session.updated))
                            .formatted(.relative(presentation: .named)))
                }
            }
            .font(.footnote)
            .foregroundStyle(.secondary)
        }
        .padding(.vertical, 2)
    }
}

struct StateBadge: View {
    let session: SessionSummary

    var body: some View {
        switch session.state {
        case .working:
            Label("Working", systemImage: "circle.dotted")
                .labelStyle(.titleAndIcon)
                .font(.caption).foregroundStyle(.blue)
        case .waiting:
            Text(session.waiting == 1 ? "1 waiting" : "\(session.waiting) waiting")
                .font(.caption.weight(.semibold))
                .padding(.horizontal, 8).padding(.vertical, 2)
                .background(.orange.opacity(0.2), in: Capsule())
                .foregroundStyle(.orange)
        case .failed:
            Label("Failed", systemImage: "xmark.octagon")
                .font(.caption).foregroundStyle(.red)
        case .idle:
            Text("Idle").font(.caption).foregroundStyle(.secondary)
        }
    }
}
