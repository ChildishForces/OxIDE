// What the core's errors and the Mac's refusals say, in plain words.

import UIKit

/// The device the app runs on.
enum Device {
    /// Whether it's an iPad. Written once, as the app launches
    /// (`Oxide.install`), as UIKit says it only on the main thread and the
    /// words below are asked for on others.
    nonisolated(unsafe) fileprivate(set) static var isPad = false
    /// What the app calls it.
    static var name: String { isPad ? "iPad" : "iPhone" }

    @MainActor static func install() {
        isPad = UIDevice.current.userInterfaceIdiom == .pad
    }
}

extension Error {
    /// A sentence for the user.
    var plainWords: String {
        if let e = self as? CompanionError { return e.plainWords }
        if let e = self as? KeyFailure { return e.errorDescription ?? "\(e)" }
        return localizedDescription
    }
}

extension CompanionError {
    var plainWords: String {
        switch self {
        case .BadInvite:
            "That isn't an OxIDE pairing code. On your Mac, open Settings ▸ Tools ▸ Mobile Devices and click Pair a Device."
        case .Expired:
            "That pairing code has expired. Start pairing again on your Mac."
        case .Unreachable(let message):
            "Couldn't reach your Mac. Check that it's awake, on the same network or VPN, and that Mobile Devices is on. (\(message))"
        case .WrongMac:
            "Something answered at your Mac's address, but it isn't the Mac this \(Device.name) paired with. Nothing was sent."
        case .Protocol(let message):
            "The connection was closed because of an unexpected message (\(message))."
        case .MacTooNew:
            "OxIDE on your Mac is too new for this version of the app. Update this app to connect."
        case .MacTooOld:
            "OxIDE on your Mac is too old for this version of the app. Update OxIDE on your Mac to connect."
        case .Closed(let reason):
            reason.plainWords
        case .Revoked:
            "Your Mac revoked this \(Device.name)'s access."
        case .Key(let message):
            "This \(Device.name)'s key for your Mac can't be used (\(message)). Forget the Mac in Settings and pair again."
        case .Refused:
            "Pairing was refused on the Mac."
        case .Canceled:
            "Canceled."
        case .TimedOut:
            "Your Mac didn't answer in time."
        }
    }
}

extension ByeReason {
    var plainWords: String {
        switch self {
        case .revoked: "Your Mac revoked this \(Device.name)'s access."
        case .turnedOff: "Mobile Devices was turned off on your Mac."
        case .quitting: "OxIDE quit on your Mac."
        case .pairingRefused: "Pairing was refused on the Mac."
        case .protocolError: "Your Mac closed the connection after an unexpected message."
        case .idle: "The connection was idle for too long."
        }
    }
}

extension Refusal {
    var plainWords: String {
        switch self {
        case .scope(let needed):
            "This \(Device.name) isn't allowed to \(needed.plainWords). You can allow it on your Mac in Settings ▸ Tools ▸ Mobile Devices."
        case .notAllowed:
            "OxIDE doesn't take this from a phone. For example, the session may be in a mode that skips approvals."
        case .badSignature:
            "Your Mac couldn't verify this \(Device.name)'s signature. Pair again."
        case .staleNonce:
            "It took too long to confirm. Try again."
        case .unknownSession:
            "That session is no longer open on your Mac."
        case .unknownRequest:
            "That was already answered, or is no longer waiting."
        case .rateLimited:
            "Too many actions too quickly. Wait a moment and try again."
        case .unsupported:
            "OxIDE on your Mac is too old to do this. Update it, then try again."
        case .failed(let message):
            "Your Mac couldn't do it: \(message)"
        }
    }
}

extension Scope {
    var plainWords: String {
        switch self {
        case .watch: "see sessions"
        case .answer: "answer cards and questions"
        case .prompt: "send prompts or stop a turn"
        case .modes: "change modes, or drive a session in one that asks less, such as Auto"
        case .always: "allow always"
        }
    }
}
