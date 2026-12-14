// The app lock (ADR 0026, "On the phone"): Face ID or Touch ID (with the
// passcode as the system's fallback) to open the app, again each time it
// comes back from the background. Acts need more: each one's signature
// asks for biometrics itself (the act key).

import Foundation
import LocalAuthentication
import Observation

@MainActor @Observable
final class AppLock {
    enum State: Equatable {
        case locked
        case unlocking
        case unlocked
        /// The phone has no passcode: the app's keys need one.
        case noPasscode
        case failed(String)
    }

    var state: State = .locked

    func lock() {
        state = .locked
    }

    func unlock() {
        guard state != .unlocking, state != .unlocked else { return }
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            #if targetEnvironment(simulator)
            // SIMULATOR ONLY: a simulator without a passcode or enrolled
            // Face ID opens unlocked, so the app can be developed there.
            state = .unlocked
            #else
            state = .noPasscode
            #endif
            return
        }
        state = .unlocking
        context.evaluatePolicy(
            .deviceOwnerAuthentication, localizedReason: "Unlock OxIDE Companion"
        ) { [weak self] ok, error in
            let why = error?.localizedDescription
            onMain { [weak self] in
                guard let self, self.state == .unlocking else { return }
                self.state = ok ? .unlocked : .failed(why ?? "Not unlocked.")
            }
        }
    }
}
