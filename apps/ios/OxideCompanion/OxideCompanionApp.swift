// OxIDE Companion: answer OxIDE's agent sessions from an iPhone or iPad (ADR 0026).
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
    @State private var toasts: ToastWindow?
    @Environment(\.scenePhase) private var phase

    init() {
        Oxide.install()
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .oxideStyle()
                .environment(app)
                .environment(lock)
                .overlay {
                    if phase != .active {
                        // Still opening: the launch screen stays, behind
                        // Face ID's prompt too.
                        if lock.state == .locked || lock.state == .unlocking {
                            LaunchView()
                        } else {
                            PrivacyCover()
                        }
                    }
                }
                .task {
                    await app.start()
                    if phase == .active { lock.unlock() }
                }
                .onChange(of: phase == .active && lock.state == .unlocked, initial: true) { _, shown in
                    if toasts == nil { toasts = ToastWindow(app.toaster) }
                    app.toaster.isOnScreen = shown
                }
                .onChange(of: phase) { _, now in
                    switch now {
                    case .active:
                        // Unlocked once this launch: just connect, if
                        // the connection wasn't kept.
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
            if !app.ready || lock.state == .unlocking {
                LaunchView(spins: !app.ready)
            } else if lock.state != .unlocked {
                LockView()
            } else if app.macs.isEmpty {
                PairingView()
            } else {
                // The sessions and their transcripts lay out the keyboard
                // themselves (the chat's composer rides it in UIKit), so
                // nothing here resizes for it: a swipe back from a chat
                // with the keyboard up would otherwise show the list
                // growing from above the keyboard to the screen's bottom.
                SessionListView()
                    .ignoresSafeArea(.keyboard)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // Behind everything, to the screen's edges whatever the keyboard.
        .background { Oxide.background.ignoresSafeArea() }
        .alert(
            app.message?.title ?? "",
            isPresented: Binding(
                // An open preview says it over its own sheet.
                get: {
                    app.message != nil && lock.state == .unlocked && app.previewScreens == 0
                },
                set: { if !$0 { app.message = nil } })
        ) {
            Button("OK") { app.message = nil }
        } message: {
            Text(app.message?.text ?? "")
        }
    }
}

/// The launch screen (`UILaunchScreen` in `Config/Info.plist`), drawn by the
/// app until it's ready: the app icon at the same size in the middle of the
/// whole screen, so nothing moves when one takes over from the other.
struct LaunchView: View {
    /// Whether a spinner joins the icon when this takes over a second.
    var spins = false
    @State private var slow = false

    var body: some View {
        ZStack {
            Oxide.background
            Image("appIcon")
                .overlay(alignment: .bottom) {
                    if spins && slow { ProgressView().offset(y: 52) }
                }
        }
        .ignoresSafeArea()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Starting…")
        .task {
            try? await Task.sleep(for: .seconds(1))
            slow = !Task.isCancelled
        }
    }
}

struct LockView: View {
    @Environment(AppLock.self) private var lock

    var body: some View {
        VStack(spacing: 16) {
            OxideIcon("lock", size: 40)
            Text("OxIDE Companion is locked").font(Oxide.bodyBold)
            switch lock.state {
            case .noPasscode:
                Text("Set a passcode for this \(Device.name) in Settings to use OxIDE Companion: its keys need one.")
                    .multilineTextAlignment(.center).foregroundStyle(Oxide.textSecondary)
            case .failed(let why):
                Text(why).foregroundStyle(Oxide.textSecondary).multilineTextAlignment(.center)
                Button("Unlock") { lock.unlock() }.buttonStyle(.borderedProminent)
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
            Oxide.background.ignoresSafeArea()
            VStack(spacing: 12) {
                OxideIcon("lock", size: 44)
                Text("OxIDE Companion").font(Oxide.bodyBold).foregroundStyle(Oxide.textSecondary)
            }
        }
    }
}
