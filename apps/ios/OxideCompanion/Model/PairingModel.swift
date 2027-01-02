// Pairing with a Mac (ADR 0026, "Pairing"): the invite from its QR code
// (scanned with the camera), new enclave keys for this pairing, the exchange in
// the core, the six-digit code to compare, and Pair on the Mac.

import Foundation
import Observation
import UIKit

@MainActor @Observable
final class PairingModel {
    enum Step: Equatable {
        case scanning
        case connecting
        /// The code to compare with the Mac's.
        case code(String, mac: String)
        case failed(String)
        case done
    }

    var step: Step = .scanning
    private var pairing: Pairing?
    private var id: String?

    /// Starts pairing from a scanned invite's text.
    func begin(_ text: String, app: AppModel) {
        guard step == .scanning else { return }
        let pairing: Pairing
        do {
            pairing = try Pairing(invite: text)
        } catch {
            step = .failed(error.plainWords)
            return
        }
        let id = UUID().uuidString
        self.pairing = pairing
        self.id = id
        step = .connecting
        let name = UIDevice.current.name
        let listener = CodeListener(model: self)
        Task {
            let result = await Background.run { () throws -> PairedMac in
                try Keys.create(pairing: id)
                return try pairing.run(
                    name: name,
                    channel: Keys.enclaveKey(.channel, pairing: id, macName: "your Mac"),
                    act: Keys.enclaveKey(.act, pairing: id, macName: "your Mac"),
                    listener: listener)
            }
            self.finished(result, id: id, app: app)
        }
    }

    fileprivate func show(code: String, mac: String) {
        if step == .connecting { step = .code(code, mac: mac) }
    }

    private func finished(_ result: Result<PairedMac, Error>, id: String, app: AppModel) {
        guard self.id == id else { return }
        // Finished either way: leaving the screen now cancels nothing.
        self.id = nil
        pairing = nil
        switch result {
        case .success(let paired):
            let stored = StoredMac(
                id: id, fingerprint: paired.fingerprint, name: paired.name,
                addresses: paired.addresses, scopes: StoredScopes(paired.scopes),
                pairedAt: .now, lastReached: .now)
            do {
                try MacStore.save(stored)
                step = .done
                app.paired(stored)
            } catch {
                Keys.delete(pairing: id)
                step = .failed("Couldn't keep the pairing on this \(Device.name) (\(error.localizedDescription)).")
            }
        case .failure(let e):
            Keys.delete(pairing: id)
            if case CompanionError.Canceled = e {
                step = .scanning
            } else {
                step = .failed(e.plainWords)
            }
        }
    }

    /// Ends a pairing in progress (its keys go with it); does nothing once
    /// it has finished.
    func cancel() {
        guard let id else { return }
        pairing?.cancel()
        pairing = nil
        Keys.delete(pairing: id)
        self.id = nil
        step = .scanning
    }

    /// Scan Again, after a failure.
    func again() {
        step = .scanning
    }
}

private final class CodeListener: PairingListener, @unchecked Sendable {
    weak var model: PairingModel?
    init(model: PairingModel) { self.model = model }

    func code(code: String, macName: String) {
        onMain { [weak model] in model?.show(code: code, mac: macName) }
    }
}
