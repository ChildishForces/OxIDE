// The phone's keys for one paired Mac (ADR 0026): a channel key, which
// signs every TLS handshake, and an act key, which signs every answer,
// prompt and stop and needs the owner's biometrics: those the app was
// unlocked with at launch (`SessionAuth`, D-1797295529), else fresh ones.
// Both are P-256 keys made in the Secure Enclave at pairing, usable on
// this device only; their private halves never leave it, and Rust only
// ever asks them for signatures (`EnclaveKey`).
//
// The simulator has no Secure Enclave. Under `targetEnvironment(simulator)`
// alone, the keys are software keys in the simulator's Keychain, so the
// app can be developed there. That code isn't compiled for a device.

import Foundation
import LocalAuthentication
import Security

enum KeyRole: String {
    case channel
    case act
}

enum KeyFailure: Error, LocalizedError {
    case create(String)
    case missing
    case noPublicKey

    var errorDescription: String? {
        switch self {
        case .create(let why): "Couldn't make a key in the Secure Enclave (\(why))."
        case .missing: "This \(Device.name)'s key for the Mac is gone. Pair again."
        case .noPublicKey: "Couldn't read a key's public half."
        }
    }
}

/// Where a key lives in the Keychain: its application tag.
private func tag(_ role: KeyRole, pairing: String) -> Data {
    Data("com.childishforces.oxide-companion.\(role.rawValue).\(pairing)".utf8)
}

enum Keys {
    /// Makes both keys for a new pairing, named by `pairing` (the paired
    /// Mac's id in the app's store).
    static func create(pairing: String) throws {
        try make(.channel, pairing: pairing)
        do {
            try make(.act, pairing: pairing)
        } catch {
            delete(pairing: pairing)
            throw error
        }
    }

    /// Erases both keys for a pairing (revocation, forgetting a Mac, a
    /// pairing that didn't finish).
    static func delete(pairing: String) {
        for role in [KeyRole.channel, .act] {
            let query: [String: Any] = [
                kSecClass as String: kSecClassKey,
                kSecAttrApplicationTag as String: tag(role, pairing: pairing),
            ]
            SecItemDelete(query as CFDictionary)
        }
    }

    static func exists(pairing: String) -> Bool {
        (try? reference(.channel, pairing: pairing, context: nil)) != nil
    }

    /// The key as Rust sees it.
    static func enclaveKey(_ role: KeyRole, pairing: String, macName: String) -> EnclaveKey {
        PairingKey(role: role, pairing: pairing, macName: macName)
    }

    #if targetEnvironment(simulator)
    // SIMULATOR ONLY: software P-256 keys in the simulator's Keychain. A
    // device build never contains this branch.
    private static func make(_ role: KeyRole, pairing: String) throws {
        let attributes: [String: Any] = [
            kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
            kSecAttrKeySizeInBits as String: 256,
            kSecPrivateKeyAttrs as String: [
                kSecAttrIsPermanent as String: true,
                kSecAttrApplicationTag as String: tag(role, pairing: pairing),
                kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            ] as [String: Any],
        ]
        var error: Unmanaged<CFError>?
        guard SecKeyCreateRandomKey(attributes as CFDictionary, &error) != nil else {
            throw KeyFailure.create(error.map { "\($0.takeRetainedValue())" } ?? "unknown")
        }
    }
    #else
    private static func make(_ role: KeyRole, pairing: String) throws {
        // The channel key signs handshakes without the user (it must work
        // whenever the app connects); the act key only after a
        // biometric check, and it's invalidated if the enrolled faces or
        // fingers change (the device pairs again).
        let flags: SecAccessControlCreateFlags =
            role == .act ? [.privateKeyUsage, .biometryCurrentSet] : [.privateKeyUsage]
        let protection =
            role == .act
            ? kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly
            : kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        var error: Unmanaged<CFError>?
        guard let access = SecAccessControlCreateWithFlags(nil, protection, flags, &error) else {
            throw KeyFailure.create(error.map { "\($0.takeRetainedValue())" } ?? "access control")
        }
        let attributes: [String: Any] = [
            kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
            kSecAttrKeySizeInBits as String: 256,
            kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
            kSecPrivateKeyAttrs as String: [
                kSecAttrIsPermanent as String: true,
                kSecAttrApplicationTag as String: tag(role, pairing: pairing),
                kSecAttrAccessControl as String: access,
            ] as [String: Any],
        ]
        guard SecKeyCreateRandomKey(attributes as CFDictionary, &error) != nil else {
            throw KeyFailure.create(error.map { "\($0.takeRetainedValue())" } ?? "unknown")
        }
    }
    #endif

    fileprivate static func reference(_ role: KeyRole, pairing: String, context: LAContext?) throws
        -> SecKey
    {
        var query: [String: Any] = [
            kSecClass as String: kSecClassKey,
            kSecAttrApplicationTag as String: tag(role, pairing: pairing),
            kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
            kSecReturnRef as String: true,
        ]
        if let context {
            query[kSecUseAuthenticationContext as String] = context
        }
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
            let item, CFGetTypeID(item) == SecKeyGetTypeID()
        else {
            throw KeyFailure.missing
        }
        return item as! SecKey  // checked above
    }
}

/// One of a pairing's keys, for Rust: its public point, and signatures
/// made by the enclave. Called on Rust's threads, never the main one.
final class PairingKey: EnclaveKey, @unchecked Sendable {
    let role: KeyRole
    let pairing: String
    let macName: String

    init(role: KeyRole, pairing: String, macName: String) {
        self.role = role
        self.pairing = pairing
        self.macName = macName
    }

    func point() -> Data {
        guard let key = try? Keys.reference(role, pairing: pairing, context: nil),
            let pub = SecKeyCopyPublicKey(key),
            let data = SecKeyCopyExternalRepresentation(pub, nil) as Data?
        else {
            // Rust refuses anything but a 65-byte point.
            return Data()
        }
        return data
    }

    func sign(message: Data) throws -> Data {
        var context = LAContext()
        if role == .act {
            if let unlocked = SessionAuth.current {
                // The launch's authentication: the enclave signs without
                // asking again (D-1797295529).
                context = unlocked
            } else {
                context.localizedReason = "Confirm this action for \(macName)"
                #if targetEnvironment(simulator)
                // SIMULATOR ONLY: the software act key has no biometric
                // gate, so ask the simulator's (enrolled) Face ID here when
                // it has one and the app wasn't unlocked with it. A
                // simulator without one signs without asking.
                try Self.simulatorPresence(context)
                #endif
            }
        }
        let key: SecKey
        do {
            key = try Keys.reference(role, pairing: pairing, context: context)
        } catch {
            throw KeyError.Failed(message: "the key is gone")
        }
        var error: Unmanaged<CFError>?
        guard
            let signature = SecKeyCreateSignature(
                key, .ecdsaSignatureMessageX962SHA256, message as CFData, &error)
        else {
            let e = error?.takeRetainedValue()
            let code = e.map { CFErrorGetCode($0) } ?? 0
            if code == Int(errSecUserCanceled) || code == LAError.userCancel.rawValue
                || code == LAError.appCancel.rawValue || code == LAError.systemCancel.rawValue
            {
                throw KeyError.Canceled
            }
            throw KeyError.Failed(message: e.map { "\($0)" } ?? "signing failed")
        }
        return signature as Data
    }

    #if targetEnvironment(simulator)
    private static func simulatorPresence(_ context: LAContext) throws {
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
        else { return }
        let done = DispatchSemaphore(value: 0)
        nonisolated(unsafe) var ok = false
        context.evaluatePolicy(
            .deviceOwnerAuthenticationWithBiometrics, localizedReason: context.localizedReason
        ) { success, _ in
            ok = success
            done.signal()
        }
        done.wait()
        if !ok { throw KeyError.Canceled }
    }
    #endif
}
