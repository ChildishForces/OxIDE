// The cache (ADR 0026, "On the phone"): the session list as the Mac last
// gave it, so it's there as soon as the app shows it (D-1797446961), and the
// transcripts of the sessions the user opened, with their messages' pictures
// (D-1797451023) and the videos played from them (`VideoCache`,
// D-1797941083). Only in files with Data Protection Complete (unreadable
// while the phone is locked), kept out of backups, one folder a Mac. It's erased on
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
    // Not in lists cached by earlier versions of the app.
    var state: String?
    var waiting: UInt32?
    var updated: UInt64?

    init(_ s: SessionSummary) {
        project = s.id.project
        session = s.id.session
        title = s.title
        projectName = s.projectName
        agent = s.agent
        state = Self.word(s.state)
        waiting = s.waiting
        updated = s.updated
    }

    var ref: SessionRef { SessionRef(project: project, session: session) }

    var summary: SessionSummary {
        let state: SessionState =
            switch state {
            case "working": .working
            case "waiting": .waiting
            case "failed": .failed
            default: .idle
            }
        return SessionSummary(
            id: ref, projectName: projectName, agent: agent, title: title,
            state: state, waiting: waiting ?? 0, updated: updated ?? 0)
    }

    private static func word(_ s: SessionState) -> String {
        switch s {
        case .idle: "idle"
        case .working: "working"
        case .waiting: "waiting"
        case .failed: "failed"
        }
    }
}

enum TranscriptCache {
    /// How long a Mac's cache outlives the last time the app reached it.
    static let expiry: TimeInterval = 30 * 24 * 60 * 60

    /// Writes, in order and off the main thread. An erasure waits for those
    /// asked for before it, so none lands after it.
    static let queue = DispatchQueue(label: "transcript-cache", qos: .utility)

    private static var root: URL {
        URL.applicationSupportDirectory.appending(path: "Transcripts", directoryHint: .isDirectory)
    }

    static func folder(_ mac: String) -> URL {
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

    static func prepare(_ mac: String) throws {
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
    static func store(mac: String, ref: SessionRef, entries: [Entry]) {
        queue.async { write(mac: mac, ref: ref, entries: entries) }
    }

    private static func write(mac: String, ref: SessionRef, entries: [Entry]) {
        guard let bytes = try? encodeTranscript(entries: entries) else { return }
        do {
            try prepare(mac)
            try bytes.write(to: file(mac, ref), options: [.atomic, .completeFileProtection])
        } catch {
            // A cache that can't be written is only a cache.
        }
    }

    /// Keeps the session list, in place of the last one. The transcript of
    /// a session no longer listed goes once it's `expiry` old (not at once:
    /// a Mac that's starting lists only some for a moment).
    static func store(mac: String, sessions: [SessionSummary]) {
        queue.async { write(mac: mac, sessions: sessions) }
    }

    private static func write(mac: String, sessions: [SessionSummary]) {
        do {
            try prepare(mac)
            let data = try JSONEncoder().encode(sessions.map(CachedSession.init))
            try data.write(to: index(mac), options: [.atomic, .completeFileProtection])
        } catch {
            return
        }
        let listed = Set(sessions.map { file(mac, $0.id).lastPathComponent })
        let files = try? FileManager.default.contentsOfDirectory(
            at: folder(mac), includingPropertiesForKeys: [.contentModificationDateKey])
        // A picture that old goes too: it's asked for again if it's shown.
        for f in files ?? []
        where f.pathExtension == "thumbnail"
            || (f.pathExtension == "transcript" && !listed.contains(f.lastPathComponent))
        {
            let written = try? f.resourceValues(forKeys: [.contentModificationDateKey])
                .contentModificationDate
            if let written, Date.now.timeIntervalSince(written) > expiry {
                try? FileManager.default.removeItem(at: f)
            }
        }
        // And videos not played for as long.
        VideoCache.expire(mac: mac)
    }

    private static func thumbnail(_ mac: String, _ id: UInt64) -> URL {
        folder(mac).appending(path: "\(id).thumbnail")
    }

    /// Keeps the picture of a message's media, as the Mac sent it.
    static func store(mac: String, thumbnail id: UInt64, data: Data) {
        queue.async {
            guard (try? prepare(mac)) != nil else { return }
            try? data.write(to: thumbnail(mac, id), options: [.atomic, .completeFileProtection])
        }
    }

    /// That picture, if it's kept. Read off the main thread.
    static func thumbnail(mac: String, id: UInt64) async -> Data? {
        await withCheckedContinuation { done in
            queue.async { done.resume(returning: try? Data(contentsOf: thumbnail(mac, id))) }
        }
    }

    static func load(mac: String, ref: SessionRef) -> [Entry]? {
        guard let data = try? Data(contentsOf: file(mac, ref)) else { return nil }
        return try? decodeTranscript(bytes: data)
    }

    /// The session list as last kept for this Mac.
    static func sessions(mac: String) -> [SessionSummary] {
        guard let data = try? Data(contentsOf: index(mac)) else { return [] }
        let list = (try? JSONDecoder().decode([CachedSession].self, from: data)) ?? []
        return list.map(\.summary)
    }

    private static func collapsed(_ mac: String) -> URL {
        folder(mac).appending(path: "collapsed.json")
    }

    /// Keeps which projects the list shows collapsed. Here, not in the
    /// app's preferences: their names are the Mac's, so they're erased with
    /// the rest and never in a backup.
    static func store(mac: String, collapsed projects: Set<String>) {
        queue.async {
            guard (try? prepare(mac)) != nil, let data = try? JSONEncoder().encode(projects.sorted())
            else { return }
            try? data.write(to: collapsed(mac), options: [.atomic, .completeFileProtection])
        }
    }

    static func collapsed(mac: String) -> Set<String> {
        guard let data = try? Data(contentsOf: collapsed(mac)) else { return [] }
        return (try? JSONDecoder().decode(Set<String>.self, from: data)) ?? []
    }

    /// Erases everything cached for this Mac. Idempotent.
    static func erase(mac: String) {
        queue.sync {
            try? FileManager.default.removeItem(at: folder(mac))
            VideoCache.forget(mac: mac)
        }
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
        queue.sync {
            for d in dirs where !ids.contains(d.lastPathComponent) {
                try? FileManager.default.removeItem(at: d)
                VideoCache.forget(mac: d.lastPathComponent)
            }
        }
    }
}
