// The paired Macs (ADR 0026): each one's pinned key fingerprint, name,
// addresses and scopes, kept in the Keychain, readable after the first
// unlock and on this device only (never in a backup or another phone).
// One item a Mac, so more than one can be paired.

import Foundation
import Security

struct StoredMac: Codable, Identifiable, Equatable, Sendable {
    /// The pairing's id: names its keys and its cache folder.
    var id: String
    /// SHA-256 of the Mac's channel key: the pin.
    var fingerprint: Data
    var name: String
    var addresses: [String]
    var scopes: StoredScopes
    var pairedAt: Date
    /// When the app last reached it: its cache expires 30 days after
    /// (D-1797200935).
    var lastReached: Date

    var paired: PairedMac {
        PairedMac(
            fingerprint: fingerprint, name: name, addresses: addresses, scopes: scopes.scopes)
    }
}

struct StoredScopes: Codable, Equatable, Sendable {
    var watch, answer, prompt, modes, always: Bool

    init(_ s: Scopes) {
        (watch, answer, prompt, modes, always) = (s.watch, s.answer, s.prompt, s.modes, s.always)
    }

    var scopes: Scopes {
        Scopes(watch: watch, answer: answer, prompt: prompt, modes: modes, always: always)
    }
}

enum MacStore {
    private static let service = "com.childishforces.oxide-companion.macs"

    static func all() -> [StoredMac] {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitAll,
        ]
        var items: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &items) == errSecSuccess,
            let list = items as? [Data]
        else { return [] }
        return list.compactMap { try? JSONDecoder().decode(StoredMac.self, from: $0) }
            .sorted { $0.pairedAt < $1.pairedAt }
    }

    static func get(_ id: String) -> StoredMac? {
        all().first { $0.id == id }
    }

    static func save(_ mac: StoredMac) throws {
        let data = try JSONEncoder().encode(mac)
        let match: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: mac.id,
        ]
        let update: [String: Any] = [kSecValueData as String: data]
        var status = SecItemUpdate(match as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var add = match
            add[kSecValueData as String] = data
            add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            status = SecItemAdd(add as CFDictionary, nil)
        }
        guard status == errSecSuccess else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status))
        }
    }

    /// Erases the pin and what's kept with it.
    static func delete(_ id: String) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
        ]
        SecItemDelete(query as CFDictionary)
    }
}
