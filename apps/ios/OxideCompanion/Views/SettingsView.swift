// The paired Macs (choose one, pair another, forget one) and the app's
// acknowledgments.

import SwiftUI

struct SettingsView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var pairing = false
    @State private var forgetting: StoredMac?
    /// The Mac whose row is swiped open.
    @State private var swiped: StoredMac.ID?

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(app.macs) { mac in
                        // Forgetting asks first: the row stays until then.
                        SlidingRow(
                            id: mac.id, open: $swiped, isFirst: mac.id == app.macs.first?.id,
                            title: "Forget"
                        ) {
                            app.select(mac.id)
                        } action: {
                            forgetting = mac
                        } content: {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(mac.name).foregroundStyle(Oxide.text)
                                    Text(formatFingerprint(fingerprint: mac.fingerprint).prefix(19) + "…")
                                        .font(Oxide.mono(12)).foregroundStyle(Oxide.textSecondary)
                                    Text("Last reached \(mac.lastReached.formatted(.relative(presentation: .named)))")
                                        .font(Oxide.caption).foregroundStyle(Oxide.textSecondary)
                                }
                                Spacer()
                                if mac.id == app.selected {
                                    Image(systemName: "checkmark").foregroundStyle(Oxide.checked)
                                }
                            }
                        }
                    }
                    Button("Pair Another Mac", systemImage: "plus") { pairing = true }
                } header: {
                    Text("Paired Macs").font(Oxide.smallBold).foregroundStyle(Oxide.text).textCase(nil)
                } footer: {
                    Text("Forgetting a Mac erases this \(Device.name)'s keys and saved transcripts for it. Remove the \(Device.name) on the Mac too, in Settings ▸ Tools ▸ Mobile Devices.")
                        .font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                }
                .listRowBackground(Oxide.background)
                Section {
                    NavigationLink("Acknowledgments") { Acknowledgments() }
                } header: {
                    Text("About").font(Oxide.smallBold).foregroundStyle(Oxide.text).textCase(nil)
                }
                .listRowBackground(Oxide.background)
            }
            .slidingRows(open: $swiped)
            .scrollContentBackground(.hidden)
            .background(Oxide.shell)
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .sheet(isPresented: $pairing) { PairingView(cancelable: true) }
            .confirmationDialog(
                "Forget \(forgetting?.name ?? "this Mac")?",
                isPresented: Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } }),
                titleVisibility: .visible, presenting: forgetting
            ) { mac in
                Button("Forget", role: .destructive) { withAnimation { app.forget(mac.id) } }
            } message: { _ in
                Text("This \(Device.name)'s keys and saved transcripts for it are erased. To use it again, pair again.")
            }
        }
    }
}

struct Acknowledgments: View {
    var body: some View {
        ScrollView {
            Text(Self.text)
                .font(Oxide.mono(11))
                .textSelection(.enabled)
                .padding()
        }
        .background(Oxide.background)
        .navigationTitle("Acknowledgments")
    }

    private static var text: String {
        guard let url = Bundle.main.url(forResource: "THIRD-PARTY-NOTICES", withExtension: "txt"),
            let text = try? String(contentsOf: url, encoding: .utf8)
        else { return "The third-party notices are missing from this build." }
        return text
    }
}
