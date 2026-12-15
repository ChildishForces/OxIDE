// The app lock (ADR 0026, "On the phone"; D-1797295529): Face ID or Touch
// ID (with the passcode as the system's fallback) once, when the app
// launches. That authentication lasts until the app quits: coming back from
// the background doesn't ask again (the app switcher still shows only a
// cover), and acts sign with the same evaluated context (`SessionAuth`), so
// they don't ask either.

import Foundation
import LocalAuthentication
import Observation
import os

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
        // Handed to `SessionAuth` once evaluated, and only read after that.
        nonisolated(unsafe) let evaluated = context
        context.evaluatePolicy(
            .deviceOwnerAuthentication, localizedReason: "Unlock OxIDE Companion"
        ) { [weak self] ok, error in
            if ok { SessionAuth.begin(evaluated) }
            let why = error?.localizedDescription
            onMain { [weak self] in
                guard let self, self.state == .unlocking else { return }
                self.state = ok ? .unlocked : .failed(why ?? "Not unlocked.")
            }
        }
    }
}

/// The launch's authentication, for the act key: a context the user has
/// already passed, handed to the Keychain with each signature so the
/// Secure Enclave uses the key without asking again. Read on Rust's
/// threads, so it's behind a lock. When the launch was unlocked with the
/// passcode rather than biometrics, the act key (which needs biometrics)
/// still asks for them, once per act.
enum SessionAuth {
    private static let context = OSAllocatedUnfairLock<LAContext?>(
        uncheckedState: nil)

    static func begin(_ evaluated: LAContext) {
        context.withLockUnchecked { $0 = evaluated }
    }

    /// The launch's context, if the user unlocked the app.
    static var current: LAContext? {
        context.withLockUnchecked { $0 }
    }
}
