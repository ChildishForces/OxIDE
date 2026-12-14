// The transcripts cache (ADR 0026, "On the phone"): only sessions the user
// opened, only in files with Data Protection Complete (unreadable while the
// phone is locked), kept out of backups, one folder a Mac. It's erased on
// revocation, on forgetting the Mac, and 30 days after the app last reached
// that Mac, checked before anything cached is shown (D-1797200935).
//
// The files are written and read by the Rust core (`encodeTranscript`,
// `decodeTranscript`), so a cached transcript passes the same checks as
// one from the network.

import CryptoKit
import Foundation

struct CachedSession: Codable, Equatable, Sendable {
    var project: String
    var session: String
    var title: String
    var projectName: String
    var agent: String

    init(_ s: SessionSummary) {
        project = s.id.project
        session = s.id.session
        title = s.title
        projectName = s.projectName
        agent = s.agent
    }

    var ref: SessionRef { SessionRef(project: project, session: session) }
}

enum TranscriptCache {
    /// How long a Mac's cache outlives the last time the app reached it.
    static let expiry: TimeInterval = 30 * 24 * 60 * 60

    private static var root: URL {
        URL.applicationSupportDirectory.appending(path: "Transcripts", directoryHint: .isDirectory)
    }

    private static func folder(_ mac: String) -> URL {
        root.appending(path: mac, directoryHint: .isDirectory)
    }

    private static func file(_ mac: String, _ ref: SessionRef) -> URL {
        let digest = SHA256.hash(data: Data("\(ref.project)\u{0}\(ref.session)".utf8))
        let name = digest.map { String(format: "%02x", $0) }.joined()
        return folder(mac).appending(path: "\(name).transcript")
    }

    private static func index(_ mac: String) -> URL {
        folder(mac).appending(path: "sessions.json")
    }

    private static func prepare(_ mac: String) throws {
        var dir = folder(mac)
        try FileManager.default.createDirectory(
            at: dir, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.complete])
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? dir.setResourceValues(values)
        var top = root
        try? top.setResourceValues(values)
    }

    /// Keeps an opened session's transcript.
    static func store(mac: String, summary: SessionSummary?, ref: SessionRef, entries: [Entry]) {
        guard let bytes = try? encodeTranscript(entries: entries) else { return }
        do {
            try prepare(mac)
            try bytes.write(to: file(mac, ref), options: [.atomic, .completeFileProtection])
            if let summary {
                var list = sessions(mac: mac).filter { $0.ref != ref }
                list.append(CachedSession(summary))
                let data = try JSONEncoder().encode(list)
                try data.write(to: index(mac), options: [.atomic, .completeFileProtection])
            }
        } catch {
            // A cache that can't be written is only a cache.
        }
    }

    static func load(mac: String, ref: SessionRef) -> [Entry]? {
        guard let data = try? Data(contentsOf: file(mac, ref)) else { return nil }
        return try? decodeTranscript(bytes: data)
    }

    /// The opened sessions kept for this Mac.
    static func sessions(mac: String) -> [CachedSession] {
        guard let data = try? Data(contentsOf: index(mac)) else { return [] }
        return (try? JSONDecoder().decode([CachedSession].self, from: data)) ?? []
    }

    /// Erases everything cached for this Mac. Idempotent.
    static func erase(mac: String) {
        try? FileManager.default.removeItem(at: folder(mac))
    }

    /// Erases the Mac's cache if the app hasn't reached it for 30 days.
    /// Call before showing anything cached.
    @discardableResult
    static func expire(_ mac: StoredMac, now: Date = .now) -> Bool {
        guard now.timeIntervalSince(mac.lastReached) > expiry else { return false }
        erase(mac: mac.id)
        return true
    }

    /// Caches of Macs no longer paired (left by an erasure that was cut
    /// short before the pin went, or by a crash).
    static func eraseOrphans(keeping ids: Set<String>) {
        guard
            let dirs = try? FileManager.default.contentsOfDirectory(
                at: root, includingPropertiesForKeys: nil)
        else { return }
        for d in dirs where !ids.contains(d.lastPathComponent) {
            try? FileManager.default.removeItem(at: d)
        }
    }
}
