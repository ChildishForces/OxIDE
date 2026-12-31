// The pairing screen: scan the Mac's QR code with the camera (the only way
// in: the code is a secret, never copied or typed), then compare the
// six-digit code with the Mac's and wait for Pair there. While the screen is
// being recorded or mirrored, the six digits are hidden (iOS offers no way to
// keep a screen out of screenshots).

import SwiftUI

struct PairingView: View {
    @Environment(AppModel.self) private var app
    @State private var model = PairingModel()
    @State private var captured = ScreenCapture()
    var cancelable = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                switch model.step {
                case .scanning:
                    scanning
                case .failed(let why):
                    failed(why)
                case .connecting:
                    VStack(spacing: 16) {
                        ProgressView()
                        Text("Connecting to your Mac…").foregroundStyle(Oxide.textSecondary)
                        Button("Cancel") { model.cancel() }
                    }
                case .code(let code, let mac):
                    compare(code: code, mac: mac)
                case .done:
                    VStack(spacing: 12) {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(size: 48)).foregroundStyle(Oxide.success)
                        Text("Paired").font(Oxide.font(22, .bold, relativeTo: .title2))
                    }
                    .task {
                        try? await Task.sleep(for: .seconds(1))
                        if cancelable { dismiss() }
                    }
                }
            }
            .frame(maxWidth: 600, maxHeight: 800)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .navigationTitle("Pair with OxIDE")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if cancelable {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") {
                            model.cancel()
                            dismiss()
                        }
                    }
                }
            }
        }
        .onDisappear { model.cancel() }
        #if DEBUG && targetEnvironment(simulator)
        .task { DebugLaunch.pairIfAsked(model, app: app) }
        #endif
    }

    private var scanning: some View {
        VStack(spacing: 20) {
            VStack(spacing: 6) {
                Text("Scan the code on your Mac")
                    .font(Oxide.font(22, .bold, relativeTo: .title2))
                Text("In OxIDE, open Settings ▸ Tools ▸ Mobile Devices and click Pair a Device.")
                    .foregroundStyle(Oxide.textSecondary)
            }
            .multilineTextAlignment(.center)
            CameraArea { text in model.begin(text, app: app) }
        }
        .padding()
    }

    /// Scanning waits for a tap: the code that failed is likely still in
    /// front of the camera.
    private func failed(_ why: String) -> some View {
        VStack(spacing: 16) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 44)).foregroundStyle(Oxide.warning)
            Text("Not paired").font(Oxide.font(22, .bold, relativeTo: .title2))
            Text(why)
                .multilineTextAlignment(.center)
                .foregroundStyle(Oxide.textSecondary)
            Button("Scan Again") { model.again() }
                .foregroundStyle(Oxide.buttonDefaultText)
                .buttonStyle(.borderedProminent)
        }
        .padding()
    }

    private func compare(code: String, mac: String) -> some View {
        VStack(spacing: 20) {
            Spacer()
            Text("Compare this code with the one on \(mac)")
                .font(Oxide.bodyBold)
                .multilineTextAlignment(.center)
            Text(captured.isCaptured ? "••• •••" : code)
                .font(.custom("Menlo-Bold", size: 44, relativeTo: .largeTitle))
                .accessibilityLabel(code.map(String.init).joined(separator: " "))
            Text("If they match, click Pair on your Mac. If they don't, click Don't Pair there: someone else may be trying to pair.")
                .multilineTextAlignment(.center)
                .foregroundStyle(Oxide.textSecondary)
            ProgressView()
            Spacer()
            Button("Cancel", role: .cancel) { model.cancel() }
        }
        .padding()
    }
}

/// Whether the screen is being recorded, mirrored or shared.
@MainActor @Observable
final class ScreenCapture {
    var isCaptured = false
    @ObservationIgnored private var observer: NSObjectProtocol?

    init() {
        isCaptured = Self.now
        observer = NotificationCenter.default.addObserver(
            forName: UIScreen.capturedDidChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.isCaptured = Self.now }
        }
    }

    private static var now: Bool {
        UIApplication.shared.connectedScenes
            .compactMap { ($0 as? UIWindowScene)?.screen.isCaptured }
            .contains(true)
    }
}
