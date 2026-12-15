// OxIDE Companion: answer OxIDE's agent sessions from an iPhone (ADR 0026).
//
// On start, before anything is shown or any connection made, a marked
// revocation's erasure is finished and old caches expire (D-1797200935).
// Then the app lock asks for Face ID, once per launch (D-1797295529); the
// app switcher only ever shows a cover.

import SwiftUI

@main
struct OxideCompanionApp: App {
    @State private var app = AppModel()
    @State private var lock = AppLock()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(app)
                .environment(lock)
                .overlay {
                    if phase != .active { PrivacyCover() }
                }
                .task {
                    await app.start()
                    if phase == .active { lock.unlock() }
                }
                .onChange(of: phase) { _, now in
                    switch now {
                    case .active:
                        // Unlocked once this launch: just reconnect.
                        if lock.state == .unlocked {
                            app.activate()
                        } else if app.ready {
                            lock.unlock()
                        }
                    case .background:
                        app.deactivate()
                    default:
                        break
                    }
                }
                .onChange(of: lock.state) { _, state in
                    if state == .unlocked { app.activate() }
                }
        }
    }
}

struct RootView: View {
    @Environment(AppModel.self) private var app
    @Environment(AppLock.self) private var lock

    var body: some View {
        Group {
            if !app.ready {
                ProgressView("Starting…")
            } else if lock.state != .unlocked {
                LockView()
            } else if app.macs.isEmpty {
                PairingView()
            } else {
                SessionListView()
            }
        }
        .alert(
            app.message?.title ?? "",
            isPresented: Binding(
                get: { app.message != nil && lock.state == .unlocked },
                set: { if !$0 { app.message = nil } })
        ) {
            Button("OK") { app.message = nil }
        } message: {
            Text(app.message?.text ?? "")
        }
    }
}

struct LockView: View {
    @Environment(AppLock.self) private var lock

    var body: some View {
        VStack(spacing: 16) {
            Image(systemName: "lock.fill").font(.system(size: 40)).foregroundStyle(.secondary)
            Text("OxIDE Companion is locked").font(.headline)
            switch lock.state {
            case .noPasscode:
                Text("Set a passcode for this iPhone in Settings to use OxIDE Companion: its keys need one.")
                    .multilineTextAlignment(.center).foregroundStyle(.secondary)
            case .failed(let why):
                Text(why).foregroundStyle(.secondary).multilineTextAlignment(.center)
                Button("Unlock") { lock.unlock() }.buttonStyle(.borderedProminent)
            case .unlocking:
                ProgressView()
            default:
                Button("Unlock") { lock.unlock() }.buttonStyle(.borderedProminent)
            }
        }
        .padding()
    }
}

/// What the app switcher shows instead of the app.
struct PrivacyCover: View {
    var body: some View {
        ZStack {
            Color(.systemBackground).ignoresSafeArea()
            VStack(spacing: 12) {
                Image(systemName: "lock.shield").font(.system(size: 44)).foregroundStyle(.secondary)
                Text("OxIDE Companion").font(.headline).foregroundStyle(.secondary)
            }
        }
    }
}
