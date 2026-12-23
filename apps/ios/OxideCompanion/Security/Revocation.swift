// A revocation's erasure (D-1797200935), resumable: the Mac's notice
// arrives over a connection that has just proved the Mac's pinned key, and
// the app then
//
//   1. stores a revocation marker for that Mac,
//   2. erases its cached transcripts,
//   3. acknowledges (`RevocationReceived`, sent by the core when step 2 is
//      done, if still connected),
//   4. erases its keys for that Mac and the Mac's pin,
//   5. clears the marker.
//
// On every start, before connecting anywhere or showing anything cached,
// it finishes any marked erasure; if it stopped before acknowledging and
// still has its keys, it reconnects once to acknowledge first.

import Foundation

enum Revocation {
    struct Marker: Codable {
        var acknowledged: Bool
        var at: Date
    }

    private static var root: URL {
        URL.applicationSupportDirectory.appending(path: "Revocations", directoryHint: .isDirectory)
    }

    private static func file(_ mac: String) -> URL {
        root.appending(path: "\(mac).json")
    }

    private static func write(_ mac: String, _ marker: Marker) throws {
        // Readable after the first unlock, so a start can always finish.
        try FileManager.default.createDirectory(
            at: root, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        try JSONEncoder().encode(marker).write(
            to: file(mac), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    /// Steps 1 and 2, on the connection's thread before the core
    /// acknowledges. `true` when both are done, so it may.
    static func begin(mac: String) -> Bool {
        let marked = (try? write(mac, Marker(acknowledged: false, at: .now))) != nil
        TranscriptCache.erase(mac: mac)
        return marked
    }

    /// Steps 4 and 5, once the connection has ended.
    static func finish(mac: String, acknowledged: Bool) {
        if acknowledged, var m = marker(mac) {
            m.acknowledged = true
            try? write(mac, m)
        }
        TranscriptCache.erase(mac: mac)
        Keys.delete(pairing: mac)
        MacStore.delete(mac)
        try? FileManager.default.removeItem(at: file(mac))
    }

    static func marker(_ mac: String) -> Marker? {
        guard let data = try? Data(contentsOf: file(mac)) else { return nil }
        return try? JSONDecoder().decode(Marker.self, from: data)
    }

    /// The Macs with an erasure to finish.
    static func pending() -> [String] {
        let files =
            (try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil))
            ?? []
        return files.filter { $0.pathExtension == "json" }
            .map { $0.deletingPathExtension().lastPathComponent }
    }

    /// Finishes every marked erasure. Runs before anything else on start.
    static func resumeAll() async {
        for mac in pending() {
            TranscriptCache.erase(mac: mac)
            var acknowledged = marker(mac)?.acknowledged ?? false
            if !acknowledged, let stored = MacStore.get(mac), Keys.exists(pairing: mac) {
                acknowledged = await acknowledgeOnce(stored)
            }
            finish(mac: mac, acknowledged: acknowledged)
        }
    }

    /// Reconnects once so the Mac hears the acknowledgment it missed.
    private static func acknowledgeOnce(_ mac: StoredMac) async -> Bool {
        let listener = AcknowledgingListener(mac: mac.id)
        let result: Result<Connection, Error> = await Background.run {
            try Connection.connect(
                mac: mac.paired,
                channel: Keys.enclaveKey(.channel, pairing: mac.id, macName: mac.name),
                act: Keys.enclaveKey(.act, pairing: mac.id, macName: mac.name),
                listener: listener)
        }
        switch result {
        case .failure(CompanionError.Revoked(let acknowledged)):
            return acknowledged
        case .success(let connection):
            // Not revoked after all? The marker came from an authenticated
            // notice, so erase anyway; just don't stay connected.
            connection.disconnect()
            return false
        case .failure:
            return false
        }
    }
}

/// The listener of the one reconnection that acknowledges a revocation.
private final class AcknowledgingListener: ConnectionListener, @unchecked Sendable {
    let mac: String
    init(mac: String) { self.mac = mac }
    func projects(projects: [ProjectSummary]) {}
    func asks(asks: [Ask]) {}
    func files(files: [OpenedFile]) {}
    func file(id: UInt64, text: FileText) {}
    func thumbnail(session: SessionRef, media: UInt64, data: Data) {}
    func mediaRange(session: SessionRef, media: UInt64, offset: UInt64, size: UInt64, data: Data) {}
    func choices(session: SessionRef, model: Choices?, mode: Choices?) {}
    func queue(session: SessionRef, prompts: [QueuedPrompt], more: UInt32) {}
    func previews(previews: [Preview]) {}
    func picture(id: UInt64, data: Data) {}
    func sessions(sessions: [SessionSummary]) {}
    func sessionChanged(summary: SessionSummary) {}
    func transcript(session: SessionRef, entries: [Entry], first: Bool, last: Bool) {}
    func entry(session: SessionRef, entry: Entry) {}
    func actResult(id: UInt64, outcome: ActOutcome) {}
    func revoked() -> Bool { Revocation.begin(mac: mac) }
    func closed(reason: CloseReason) {}
}
