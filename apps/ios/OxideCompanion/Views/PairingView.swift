// The pairing screen: scan the Mac's QR code (or paste its text), then
// compare the six-digit code with the Mac's and wait for Approve there.
// While the screen is being recorded or mirrored, the code and the pasted
// invite are hidden (iOS offers no way to keep a screen out of screenshots).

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
                case .entering, .failed:
                    entering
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

    private var entering: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Text("On your Mac, open OxIDE's Settings ▸ Tools ▸ Mobile Devices, turn it on, and click Pair a Device. Then scan the code it shows.")
                    .foregroundStyle(Oxide.textSecondary)
                if case .failed(let why) = model.step {
                    Label(why, systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(Oxide.error)
                }
                CameraArea { text in model.begin(text, app: app) }
                VStack(alignment: .leading, spacing: 8) {
                    Text("Or paste the code").font(Oxide.bodyBold)
                    Text("Copy the pairing code's text from your Mac and paste it here.")
                        .font(Oxide.small).foregroundStyle(Oxide.textSecondary)
                    HStack {
                        Group {
                            if captured.isCaptured {
                                Text("Hidden while the screen is recorded")
                                    .foregroundStyle(Oxide.textSecondary)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            } else {
                                TextField("oxide-companion:pair?…", text: $model.pasted, axis: .vertical)
                                    .lineLimit(1...4)
                                    .font(Oxide.mono())
                                    .textInputAutocapitalization(.never)
                                    .autocorrectionDisabled()
                            }
                        }
                        .padding(8)
                        .background(Oxide.codeBlock, in: RoundedRectangle(cornerRadius: 8))
                        PasteButton(payloadType: String.self) { strings in
                            if let s = strings.first { model.pasted = s }
                        }
                        .labelStyle(.iconOnly)
                    }
                    Button {
                        model.begin(model.pasted, app: app)
                    } label: {
                        Text("Pair").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(model.pasted.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .padding()
        }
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
            Text("If they match, click Approve on your Mac. If they don't, click Refuse there: someone else may be trying to pair.")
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
