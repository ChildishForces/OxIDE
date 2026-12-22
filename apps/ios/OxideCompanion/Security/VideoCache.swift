// Messages' videos as they were played (D-1797941083): each range that came
// from the Mac (a chunk of 512 KiB) is kept as a file, so playing a video
// again, or after the transcript is opened again, reads it from here and
// asks the Mac for nothing it already sent. Part of the Mac's cache
// (`TranscriptCache`): in its folder, with Data Protection Complete and out
// of backups, written on its queue, and erased with it (revocation,
// forgetting the Mac, the 30-day expiry). A video not played for 30 days
// goes too, and at most 512 MiB is kept for each Mac, the videos played
// longest ago going first, whole. Which chunks are kept, and what goes, is
// the Rust core's `VideoCacheIndex`; the files are here.
//
//     <mac>/videos.json            the index (`VideoCacheIndex.encode`)
//     <mac>/Videos/<media>/<n>     chunk n of a video, the Mac's bytes

import Foundation

enum VideoCache {
    /// Each Mac's index, once read. Only touched on `TranscriptCache.queue`.
    nonisolated(unsafe) private static var indexes: [String: VideoCacheIndex] = [:]

    private static var queue: DispatchQueue { TranscriptCache.queue }

    private static func indexFile(_ mac: String) -> URL {
        TranscriptCache.folder(mac).appending(path: "videos.json")
    }

    private static func videos(_ mac: String) -> URL {
        TranscriptCache.folder(mac).appending(path: "Videos", directoryHint: .isDirectory)
    }

    private static func folder(_ mac: String, _ media: UInt64) -> URL {
        videos(mac).appending(path: String(media), directoryHint: .isDirectory)
    }

    private static func file(_ mac: String, _ media: UInt64, _ chunk: UInt64) -> URL {
        folder(mac, media).appending(path: String(chunk))
    }

    private static var now: UInt64 { UInt64(max(0, Date.now.timeIntervalSince1970)) }

    /// The Mac's index, read the first time it's wanted. Files it doesn't
    /// list (a write the app was stopped in, a video evicted then) go.
    private static func index(_ mac: String) -> VideoCacheIndex {
        dispatchPrecondition(condition: .onQueue(queue))
        if let index = indexes[mac] { return index }
        let bytes = (try? Data(contentsOf: indexFile(mac))) ?? Data()
        let index = VideoCacheIndex(bytes: bytes, cap: videoCacheCap())
        indexes[mac] = index
        let kept = Dictionary(
            index.videos().map { (String($0.media), Set($0.chunks.map(String.init))) },
            uniquingKeysWith: { a, _ in a })
        let fm = FileManager.default
        for dir in (try? fm.contentsOfDirectory(at: videos(mac), includingPropertiesForKeys: nil)) ?? [] {
            guard let chunks = kept[dir.lastPathComponent] else {
                try? fm.removeItem(at: dir)
                continue
            }
            for f in (try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
            where !chunks.contains(f.lastPathComponent) {
                try? fm.removeItem(at: f)
            }
        }
        return index
    }

    private static func save(_ mac: String, _ index: VideoCacheIndex) {
        guard (try? TranscriptCache.prepare(mac)) != nil else { return }
        try? index.encode().write(to: indexFile(mac), options: [.atomic, .completeFileProtection])
    }

    private static func delete(_ mac: String, _ media: [UInt64]) {
        for m in media { try? FileManager.default.removeItem(at: folder(mac, m)) }
    }

    /// Chunk `chunk` of a video and the video's size, if it's kept. Read
    /// off the main thread.
    static func chunk(mac: String, media: UInt64, chunk: UInt64) async -> (size: UInt64, data: Data)? {
        await withCheckedContinuation { done in
            queue.async {
                let index = index(mac)
                guard let size = index.lookup(media: media, chunk: chunk, now: now) else {
                    done.resume(returning: nil)
                    return
                }
                let data = try? Data(contentsOf: file(mac, media, chunk))
                if data == nil { index.missing(media: media, chunk: chunk) }
                // When it was played, for which goes first.
                save(mac, index)
                done.resume(returning: data.map { (size, $0) })
            }
        }
    }

    /// Keeps a range the Mac sent (`ConnectionListener.mediaRange`), and
    /// lets go of what the cap or a change to the file says to.
    static func store(mac: String, media: UInt64, offset: UInt64, size: UInt64, data: Data) {
        queue.async {
            let index = index(mac)
            guard
                let plan = try? index.store(
                    media: media, offset: offset, size: size, len: UInt64(data.count), now: now)
            else { return }
            delete(mac, plan.delete)
            if plan.keep {
                let n = offset / chunkSize
                let fm = FileManager.default
                let protected: [FileAttributeKey: Any] = [.protectionKey: FileProtectionType.complete]
                do {
                    try TranscriptCache.prepare(mac)
                    try fm.createDirectory(
                        at: videos(mac), withIntermediateDirectories: true, attributes: protected)
                    try fm.createDirectory(
                        at: folder(mac, media), withIntermediateDirectories: true,
                        attributes: protected)
                    try data.write(
                        to: file(mac, media, n),
                        options: [.atomic, .completeFileProtection])
                } catch {
                    // A cache that can't be written is only a cache.
                    index.missing(media: media, chunk: n)
                }
            }
            if plan.keep || !plan.delete.isEmpty { save(mac, index) }
        }
    }

    /// Videos not played for `TranscriptCache.expiry` go. On the queue.
    static func expire(mac: String) {
        let index = index(mac)
        let old = index.expire(now: now, maxAge: UInt64(TranscriptCache.expiry))
        guard !old.isEmpty else { return }
        delete(mac, old)
        save(mac, index)
    }

    /// The Mac's cache was erased: its index goes too. On the queue.
    static func forget(mac: String) {
        indexes[mac] = nil
    }

    /// The chunk a range is kept as: the protocol's (`MAX_CHUNK`).
    private static let chunkSize = videoCacheChunk()
}
