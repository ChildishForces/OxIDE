// The app's state: the paired Macs, the connection to the chosen one, its
// sessions and the transcripts the user opened, and acts on their way.
//
// The Rust core does the network; this keeps what the UI shows. Callbacks
// from the core arrive on its threads and are applied here on the main
// thread, in order (`onMain`). Each connection has a generation, so news
// from one that has since been replaced is dropped.

import Foundation
import Observation
import UIKit

enum LinkState: Equatable {
    case idle
    case connecting
    case connected
    /// Not connected; retrying after `retry` seconds.
    case offline(String, retry: Int?)

    var title: String {
        switch self {
        case .connected: "Connected"
        case .connecting, .idle: "Connecting…"
        case .offline: "Not connected"
        }
    }
}

struct PendingAct: Equatable {
    var session: SessionRef?
    /// The card or question it answers.
    var request: String?
    var label: String
    /// A prompt's text, given back to the composer if it isn't done.
    var prompt: String?
    /// Its pictures and videos: deleted once it's done, else given back.
    var media: [ComposerMedia] = []
    /// A new session's: the prompt to send it once it's open.
    var start: NewSession?
    /// What it does shows by itself: no note when it's done.
    var quiet = false
    /// It's about a prompt waiting in the session's queue.
    var queued = false
}

/// A session's model and mode, and what this iPhone may choose instead.
struct SessionChoices: Equatable {
    var model: Choices?
    var mode: Choices?
}

/// The prompts waiting in a session, the next first, and how many more
/// there are than those listed.
struct SessionQueue: Equatable {
    var prompts: [QueuedPrompt]
    var more: UInt32
}

/// A picture of a preview, as the Mac last sent it.
struct PreviewImage: Equatable {
    var id: UInt64
    /// What it's a picture of: not shown for another file's preview.
    var file: String
    var image: UIImage
}

/// What the Mac sent to show of a message's picture or video.
enum Thumbnail {
    case image(UIImage)
    /// It has none: the file is gone, or can't be read.
    case missing
}

/// A new session asked for from the New Session sheet.
struct NewSession: Equatable {
    var project: String
    var agent: String
    /// In a git worktree of its own, not the project's folder.
    var worktree: Bool
    var prompt: String
}

/// How current the session list is.
enum Listing: Equatable {
    /// Kept from an earlier connection.
    case cached
    /// The Mac's, kept current.
    case live
    /// The Mac has no project open, so it lists none and can open none:
    /// what it listed before.
    case noProjects
}

struct Message: Identifiable, Equatable {
    let id = UUID()
    var title: String
    var text: String
}

@MainActor @Observable
final class AppModel {
    /// Set once every marked erasure has finished and the caches have
    /// been checked: nothing is shown or connected before.
    var ready = false
    var macs: [StoredMac] = []
    var selected: String?
    var link: LinkState = .idle
    var macName: String?
    var scopes = Scopes(watch: false, answer: false, prompt: false, modes: false, always: false)
    /// Every session the Mac remembers, the last used first: from the
    /// cache until the Mac gives its list, and kept when it goes.
    private(set) var sessions: [SessionSummary] = []
    /// The projects, by name, whose sessions the list hides under their
    /// heading: the chosen Mac's, kept with its cached list.
    private(set) var collapsedProjects: Set<String> = []
    /// Where `sessions` is from.
    private(set) var listing: Listing = .cached
    /// The open projects, then the recent ones the Mac would open, and the
    /// agents a new session there may use.
    var projects: [ProjectSummary] = []
    /// What OxIDE asks before it does something for an agent, oldest first.
    var asks: [Ask] = []
    /// What the projects' Preview windows show.
    var previews: [Preview] = []
    /// The last picture of each project's preview: in memory only.
    var pictures: [String: PreviewImage] = [:]
    /// A session this iPhone started, to open once it's ready (the list
    /// takes it and clears it, so only the list may watch it).
    var started: SessionRef?
    /// The New Session sheet's choices and prompt, kept if a start fails.
    var newSession: NewSession?
    /// Why the last start didn't go, shown in the New Session sheet while
    /// it's open (an alert can't show over it).
    var startFailure: String?
    /// The New Session sheet is open.
    var startSheetOpen = false
    /// Opened sessions' transcripts.
    var transcripts: [SessionRef: [Entry]] = [:]
    /// The files agents opened on the Mac, oldest first, and the text of
    /// those looked at here: in memory only.
    var files: [OpenedFile] = []
    var fileTexts: [UInt64: FileText] = [:]
    /// The pictures of messages' media, by id, while a session is open.
    private(set) var thumbnails: [UInt64: Thumbnail] = [:]
    /// The picture the gallery opens on (`MediaGallery.swift`); nil closes
    /// it.
    var viewedMedia: EntryMedia?
    /// What opened sessions may be switched to.
    var choices: [SessionRef: SessionChoices] = [:]
    /// The prompts waiting in opened sessions, while connected.
    private(set) var queues: [SessionRef: SessionQueue] = [:]
    /// Sessions showing cached transcripts, not live ones.
    var cachedOnly: Set<SessionRef> = []
    var pending: [UInt64: PendingAct] = [:]
    /// Questions' forms being filled in, by request: kept here, as a row
    /// loses its own state when it scrolls away.
    var drafts: [String: QuestionDraft] = [:]
    var message: Message?
    /// Short messages over whatever the app shows (`AppModel+Toasts`).
    let toaster = Toaster()
    @ObservationIgnored var told = Told()
    /// Where a toast's link last led: the list goes there, and what's open
    /// over it closes (never cleared, as more than one view watches it).
    var destination = Destination()
    /// Prompts that weren't done, for the composer to show again.
    var unsent: [SessionRef: String] = [:]
    /// The pictures and videos of a prompt that wasn't done.
    var unsentMedia: [SessionRef: [ComposerMedia]] = [:]

    private var connection: Connection?
    private var generation = 0
    private var reconnect: Task<Void, Never>?
    private var failures = 0
    private var active = false
    private let hold = BackgroundHold()
    /// The connection was up when the app last left the front.
    private var wasConnected = false
    private var quiet: Task<Void, Never>?
    /// Reconnecting after the app was away: for a moment (`quietFor`) the
    /// screen keeps looking as it did, so a reconnection that goes well
    /// doesn't flash. Acts still wait for the real connection.
    private(set) var resuming = false
    static let quietFor: Duration = .milliseconds(1500)
    private var opened: Set<SessionRef> = []
    private var pages: [SessionRef: [Entry]] = [:]
    /// Preview screens open: the Mac makes pictures only meanwhile.
    private(set) var previewScreens = 0
    /// Pictures asked for, by id: whose they are.
    private var askedPictures: [UInt64: Preview] = [:]
    /// Open sessions whose transcript this connection has given: only of
    /// those does the Mac send pictures.
    private var live: Set<SessionRef> = []
    /// The videos playing, by media id (`VideoPlayback.swift`).
    @ObservationIgnored private var videos: [UInt64: VideoLoader] = [:]
    /// Messages' pictures to ask for, and those asked for, by id: a few at a
    /// time, so a transcript full of them doesn't hold up the rest.
    private var thumbnailQueue: [(id: UInt64, session: SessionRef)] = []
    private var askedThumbnails: [UInt64: SessionRef] = [:]
    private static let thumbnailsAtOnce = 4
    private var cacheWrites: [SessionRef: Task<Void, Never>] = [:]
    private var listWrite: Task<Void, Never>?
    /// The list changed since it was last written, or is being.
    private var listUnsaved = false

    var mac: StoredMac? { macs.first { $0.id == selected } }

    // MARK: Start

    /// Finishes any marked erasure, expires old caches, and only then
    /// lets the app show anything or connect (D-1797200935).
    func start() async {
        await Revocation.resumeAll()
        macs = MacStore.all()
        for m in macs { TranscriptCache.expire(m) }
        TranscriptCache.eraseOrphans(keeping: Set(macs.map(\.id)))
        selected = macs.first?.id
        showCachedList()
        ready = true
    }

    /// The app came to the front (and was unlocked).
    func activate() {
        active = true
        failures = 0
        hold.end()
        // Not checked since the app started, maybe long ago.
        if connection == nil, let mac, TranscriptCache.expire(mac) {
            sessions = []
            collapsedProjects = []
            transcripts = [:]
        }
        if let connection {
            // Kept open while the app was away. The network may have changed
            // under it, so ask the Mac now rather than at the next ping.
            connection.check()
            // Nothing is written to the cache while the phone is locked.
            for s in opened where transcripts[s] != nil && !cachedOnly.contains(s) { cache(s) }
            if listUnsaved { cacheList() }
            return
        }
        if wasConnected { resumeQuietly() }
        wasConnected = false
        connect()
    }

    /// The app left the front: the connection stays open for as long as iOS
    /// lets the app run (`BackgroundHold`), then closes, and opens again on
    /// return.
    func deactivate() {
        active = false
        reconnect?.cancel()
        reconnect = nil
        endQuiet()
        wasConnected = link == .connected
        guard connection != nil || link == .connecting, hold.begin(over: { [weak self] in self?.release() })
        else {
            release()
            return
        }
    }

    private func release() {
        dropConnection()
        link = .idle
    }

    private func resumeQuietly() {
        resuming = true
        quiet?.cancel()
        quiet = Task { [weak self] in
            try? await Task.sleep(for: Self.quietFor)
            guard !Task.isCancelled else { return }
            self?.endQuiet()
        }
    }

    private func endQuiet() {
        quiet?.cancel()
        quiet = nil
        resuming = false
    }

    // MARK: Connecting

    /// The connection as the screen shows it: still up for the moment a
    /// return from the background takes (`resuming`).
    var shownLink: LinkState { resuming ? .connected : link }

    func connect() {
        reconnect?.cancel()
        reconnect = nil
        guard active, ready, let mac, connection == nil, link != .connecting else { return }
        generation += 1
        let gen = generation
        link = .connecting
        let listener = Listener(model: self, generation: gen, mac: mac.id)
        let paired = mac.paired
        let (id, name) = (mac.id, mac.name)
        Task {
            let result = await Background.run {
                try Connection.connect(
                    mac: paired,
                    channel: Keys.enclaveKey(.channel, pairing: id, macName: name),
                    act: Keys.enclaveKey(.act, pairing: id, macName: name),
                    listener: listener)
            }
            self.connected(result, generation: gen, mac: id)
        }
    }

    private func connected(_ result: Result<Connection, Error>, generation gen: Int, mac id: String) {
        switch result {
        case .success(let c):
            guard gen == generation, active || hold.isHeld else {
                c.disconnect()
                return
            }
            connection = c
            failures = 0
            link = .connected
            if !active { wasConnected = true }
            endQuiet()
            macName = c.macName()
            scopes = c.scopes()
            if var m = macs.first(where: { $0.id == id }) {
                m.lastReached = .now
                m.name = c.macName()
                m.scopes = StoredScopes(c.scopes())
                try? MacStore.save(m)
                replace(m)
            }
            if !scopes.watch {
                // No longer allowed to see them: nor what was kept.
                sessions = []
                collapsedProjects = []
                transcripts = [:]
                forgetThumbnails()
                toaster.clear()
                TranscriptCache.erase(mac: id)
            }
            c.listSessions()
            for s in opened { c.open(session: s) }
            if previewScreens > 0 { c.watchPreviews(on: true) }
        case .failure(CompanionError.Revoked(let acknowledged)):
            revoked(mac: id, acknowledged: acknowledged)
        case .failure(let e):
            guard gen == generation else { return }
            retry(after: e.plainWords)
        }
    }

    private func retry(after why: String) {
        dropConnection()
        guard active else {
            // Nothing left to keep open; the app connects on return.
            link = .idle
            hold.end()
            return
        }
        // 1, 2, 4 … 60 seconds.
        let delay = min(60, 1 << min(failures, 6))
        failures += 1
        link = .offline(why, retry: delay)
        reconnect = Task { [weak self] in
            try? await Task.sleep(for: .seconds(delay))
            guard !Task.isCancelled else { return }
            self?.connect()
        }
    }

    private func dropConnection() {
        generation += 1
        connection?.disconnect()
        connection = nil
        listing = .cached
        // Only what the Mac is asking now can be answered.
        asks = []
        choices = [:]
        queues = [:]
        files = []
        fileTexts = [:]
        previews = []
        // The Mac counts its pictures again when it starts again.
        pictures = [:]
        askedPictures = [:]
        live = []
        for v in videos.values { v.lost() }
        thumbnailQueue = []
        askedThumbnails = [:]
        // The next connection may have them.
        thumbnails = thumbnails.filter { if case .missing = $0.value { false } else { true } }
        // Their outcomes would come from the connection just dropped.
        pending = [:]
    }

    func retryNow() {
        failures = 0
        connect()
    }

    // MARK: From the core

    fileprivate func handle(_ news: News, generation gen: Int) {
        guard gen == generation else { return }
        switch news {
        case .projects(let list):
            projects = list
        case .asks(let list):
            asks = list
            toastAsks()
        case .files(let list):
            files = list
            fileTexts = fileTexts.filter { t in list.contains { $0.id == t.key } }
        case .file(let id, let text):
            if files.contains(where: { $0.id == id }) { fileTexts[id] = text }
        case .mediaRange(let id, let offset, let size, let data):
            videos[id]?.received(offset: offset, size: size, data: data)
        case .thumbnail(let id, let data):
            // Not one of a session closed meanwhile.
            guard askedThumbnails.removeValue(forKey: id) != nil else { return }
            askThumbnails()
            guard !data.isEmpty else {
                thumbnails[id] = .missing
                return
            }
            if let mac { TranscriptCache.store(mac: mac.id, thumbnail: id, data: data) }
            Task { await show(thumbnail: id, data) }
        case .choices(let ref, let offered):
            choices[ref] = offered
        case .queue(let ref, let queue):
            // Not of one closed meanwhile: it's told again when opened.
            if opened.contains(ref) { queues[ref] = queue }
        case .previews(let list):
            previews = list
            pictures = pictures.filter { p in
                list.contains { $0.project == p.key && $0.file == p.value.file }
            }
            askPictures()
        case .picture(let id, let data):
            guard let of = askedPictures.removeValue(forKey: id), let image = UIImage(data: data),
                previews.contains(where: { $0.project == of.project && $0.file == of.file })
            else { return }
            // Not over a newer one that came first.
            if let held = pictures[of.project], held.id > id { return }
            pictures[of.project] = PreviewImage(id: id, file: of.file, image: image)
        case .sessions(let list):
            took(list)
        case .changed(let s):
            var list = sessions
            if let i = list.firstIndex(where: { $0.id == s.id }) {
                list[i] = s
            } else {
                list.append(s)
            }
            took(list)
        case .transcript(let ref, let entries, let first, let last):
            // It can't open sessions now: the empty one it answers with
            // isn't the session's.
            if listing == .noProjects { return }
            if first { pages[ref] = [] }
            pages[ref, default: []].append(contentsOf: entries)
            if last {
                if opened.contains(ref) {
                    live.insert(ref)
                    resumePlaying(ref)
                }
                transcripts[ref] = pages.removeValue(forKey: ref) ?? []
                cachedOnly.remove(ref)
                cache(ref)
            }
        case .entry(let ref, let entry):
            if case .question(let request, _, _, _?) = entry.body { drafts[request] = nil }
            var list = transcripts[ref] ?? []
            if let i = list.firstIndex(where: { $0.id == entry.id }) {
                list[i] = entry
            } else {
                list.append(entry)
            }
            transcripts[ref] = list
            cache(ref)
        case .act(let id, let outcome):
            let act = pending.removeValue(forKey: id)
            // Answered: gone now, not only once the Mac's list comes.
            if outcome.isDone, let request = act?.request { asks.removeAll { $0.id == request } }
            if !outcome.isDone, let act, let prompt = act.prompt, let session = act.session {
                unsent[session] = prompt
                if !act.media.isEmpty { unsentMedia[session] = act.media }
            } else {
                act?.media.forEach { $0.discard() }
            }
            if let start = act?.start {
                finishStart(start, outcome)
                return
            }
            switch outcome {
            case .done:
                if act?.quiet == true { return }
                toastSent(act)
            case .refused(.unknownRequest) where act?.queued == true:
                message = Message(
                    title: "Not done",
                    text: "That message is no longer in the queue as it was: it was sent, changed or removed.")
            case .refused(let reason):
                message = Message(title: "Not done", text: reason.plainWords)
            case .notSent(let why):
                if why != "Canceled." {
                    message = Message(title: "Not sent", text: why)
                }
            case .unanswered:
                message = Message(
                    title: "No answer",
                    text: "The connection closed before your Mac answered. Check the session to see whether it was done.")
            }
        case .closed(let reason):
            connection = nil
            listing = .cached
            switch reason {
            case .revoked(let acknowledged):
                revoked(mac: mac?.id ?? "", acknowledged: acknowledged)
            case .disconnected:
                link = .idle
            case .bye(let why):
                retry(after: why.plainWords)
            case .lost(let why):
                retry(after: why)
            }
        }
    }

    /// A new session's outcome: open it, and send it its first prompt;
    /// or say why not, keeping the sheet's choices and prompt.
    private func finishStart(_ start: NewSession, _ outcome: ActOutcome) {
        let why: String
        switch outcome {
        case .done(let session?):
            newSession = nil
            startFailure = nil
            started = session
            let text = start.prompt.trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty {
                act(.prompt(text: text, media: []), session: session, label: "Prompt")
            } else {
                toastStarted(start)
            }
            return
        case .done(nil):
            why = "Your Mac didn't say which session it started."
        case .refused(let reason):
            why = reason.plainWords
        case .notSent(let message):
            if message == "Canceled." { return }
            why = message
        case .unanswered:
            why = "The connection closed before your Mac answered. Check the session list to see whether it started."
        }
        if startSheetOpen {
            startFailure = why
        } else {
            message = Message(title: "Session not started", text: why)
        }
    }

    /// The Mac revoked this device: the cache is already gone (the core
    /// asked before acknowledging); now the keys and the pin.
    private func revoked(mac id: String, acknowledged: Bool) {
        dropConnection()
        let name = macs.first { $0.id == id }?.name ?? "Your Mac"
        Revocation.finish(mac: id, acknowledged: acknowledged)
        forgetLocally(id)
        message = Message(
            title: "Access revoked",
            text: "\(name) revoked this \(Device.name)'s access. Its keys and cached transcripts have been erased from this \(Device.name). To use it again, pair again.")
    }

    /// The core is about to acknowledge a revocation: drop what's shown.
    fileprivate func revoking(generation gen: Int) {
        guard gen == generation else { return }
        sessions = []
        collapsedProjects = []
        toaster.clear()
        listWrite?.cancel()
        projects = []
        asks = []
        files = []
        fileTexts = [:]
        previews = []
        pictures = [:]
        transcripts = [:]
        queues = [:]
        forgetThumbnails()
        drafts = [:]
        opened = []
    }

    // MARK: Pairing and forgetting

    func paired(_ stored: StoredMac) {
        // Pairing the same Mac again replaces the old pairing here.
        for old in macs where old.fingerprint == stored.fingerprint && old.id != stored.id {
            erase(old.id)
        }
        macs = MacStore.all()
        select(stored.id)
    }

    func select(_ id: String) {
        guard id != selected else { return }
        dropConnection()
        selected = id
        resetShown()
        showCachedList()
        link = .idle
        connect()
    }

    /// Forgets a Mac on this iPhone: its cache, keys and pin. (The Mac
    /// still lists this iPhone until it's forgotten there too.)
    func forget(_ id: String) {
        if id == selected { dropConnection() }
        erase(id)
    }

    private func erase(_ id: String) {
        TranscriptCache.erase(mac: id)
        Keys.delete(pairing: id)
        MacStore.delete(id)
        forgetLocally(id)
    }

    private func forgetLocally(_ id: String) {
        macs.removeAll { $0.id == id }
        if selected == id {
            selected = macs.first?.id
            resetShown()
            showCachedList()
            link = .idle
            connect()
        }
    }

    private func resetShown() {
        endQuiet()
        wasConnected = false
        listWrite?.cancel()
        listUnsaved = false
        toaster.clear()
        told = Told()
        sessions = []
        collapsedProjects = []
        projects = []
        asks = []
        files = []
        fileTexts = [:]
        previews = []
        pictures = [:]
        started = nil
        newSession = nil
        transcripts = [:]
        forgetThumbnails()
        cachedOnly = []
        drafts = [:]
        opened = []
        pending = [:]
        macName = nil
    }

    private func replace(_ m: StoredMac) {
        if let i = macs.firstIndex(where: { $0.id == m.id }) { macs[i] = m }
    }

    // MARK: Sessions

    /// The sessions to list: as the Mac last gave them, while connecting
    /// too. Once it can't be reached, or has no project open, what they
    /// were doing is no longer known, so it isn't said.
    var listed: [SessionSummary] {
        if case .offline = link { return sessions.map(Self.atRest) }
        return listing == .noProjects ? sessions.map(Self.atRest) : sessions
    }

    func summary(_ ref: SessionRef) -> SessionSummary? {
        sessions.first { $0.id == ref }
    }

    private static func atRest(_ s: SessionSummary) -> SessionSummary {
        var s = s
        s.state = .idle
        s.waiting = 0
        return s
    }

    /// The chosen Mac's list as last kept, if it hasn't expired.
    private func showCachedList() {
        listing = .cached
        guard let mac, !TranscriptCache.expire(mac) else { return }
        sessions = TranscriptCache.sessions(mac: mac.id)
        collapsedProjects = TranscriptCache.collapsed(mac: mac.id)
    }

    /// Collapses a project in the session list, or shows its sessions again.
    func toggleCollapsed(_ project: String) {
        if collapsedProjects.remove(project) == nil { collapsedProjects.insert(project) }
        if let mac { TranscriptCache.store(mac: mac.id, collapsed: collapsedProjects) }
    }

    /// The Mac's list, as it now is.
    private func took(_ list: [SessionSummary]) {
        if list.isEmpty, projects.isEmpty, scopes.watch {
            // Its last window closed (it may be quitting): the sessions are
            // still there, to be listed again when one opens.
            listing = .noProjects
            return
        }
        let back = listing == .noProjects
        listing = .live
        let old = sessions
        sessions = list.sorted { $0.updated > $1.updated }
        toastChanges(from: old)
        cacheList()
        if back {
            for s in opened { connection?.open(session: s) }
        }
    }

    /// Writes the session list to the cache, a moment after its last
    /// change. Not while the phone may be locked (its files can't be
    /// written then): on return.
    private func cacheList() {
        listUnsaved = true
        listWrite?.cancel()
        guard active, let id = mac?.id else { return }
        listWrite = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled, let self, self.active, self.selected == id else { return }
            self.listUnsaved = false
            let list = self.sessions
            TranscriptCache.store(mac: id, sessions: list)
        }
    }

    /// `ref`'s chat is on the screen.
    func isOpen(_ ref: SessionRef) -> Bool { opened.contains(ref) }
    var hasOpenSession: Bool { !opened.isEmpty }

    func open(_ ref: SessionRef) {
        opened.insert(ref)
        toastsRead(ref)
        if transcripts[ref] == nil, let mac, !TranscriptCache.expire(mac),
            let cached = TranscriptCache.load(mac: mac.id, ref: ref)
        {
            transcripts[ref] = cached
            cachedOnly.insert(ref)
        }
        connection?.open(session: ref)
    }

    func close(_ ref: SessionRef) {
        opened.remove(ref)
        live.remove(ref)
        queues[ref] = nil
        thumbnailQueue.removeAll { $0.session == ref }
        askedThumbnails = askedThumbnails.filter { $0.value != ref }
        // Kept in the cache, not in memory.
        if opened.isEmpty { thumbnails = [:] }
        connection?.close(session: ref)
    }

    /// Writes an opened session's transcript to the cache, a moment after
    /// its last change.
    private func cache(_ ref: SessionRef) {
        guard opened.contains(ref), let mac else { return }
        cacheWrites[ref]?.cancel()
        let id = mac.id
        cacheWrites[ref] = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled, let self, let entries = self.transcripts[ref] else { return }
            TranscriptCache.store(mac: id, ref: ref, entries: entries)
        }
    }

    // MARK: Acts

    var canAct: Bool { connection != nil && link == .connected }

    /// Sends an act: the core asks the Mac for a nonce, the act key signs
    /// (Face ID), and the outcome comes back as news.
    func act(
        _ kind: ActKind, session: SessionRef?, request: String? = nil, label: String,
        media: [ComposerMedia] = [], quiet: Bool = false
    ) {
        guard let connection else {
            message = Message(title: "Not connected", text: "Your Mac can't be reached right now.")
            return
        }
        let id = connection.act(session: session, kind: kind)
        var prompt: String?
        var queued = false
        switch kind {
        case .prompt(let text, _): prompt = text
        case .editQueued(_, let text): (prompt, queued) = (text, true)
        case .sendQueued, .removeQueued: queued = true
        default: break
        }
        pending[id] = PendingAct(
            session: session, request: request, label: label, prompt: prompt, media: media,
            quiet: quiet, queued: queued)
    }

    // MARK: Queued prompts

    /// Whether `ref`'s agent has a turn under way, its waiting for an answer
    /// included.
    func isWorking(_ ref: SessionRef) -> Bool {
        let state = summary(ref)?.state
        return state == .working || state == .waiting
    }

    func editQueued(_ id: UInt64, text: String, session: SessionRef) {
        act(
            .editQueued(prompt: id, text: text), session: session,
            request: Self.queuedRequest(id), label: "Edit", quiet: true)
    }

    func sendQueued(_ q: QueuedPrompt, session: SessionRef) {
        act(
            .sendQueued(prompt: q.id), session: session, request: Self.queuedRequest(q.id),
            label: "Send Now", quiet: true)
    }

    func removeQueued(_ q: QueuedPrompt, session: SessionRef) {
        act(
            .removeQueued(prompt: q.id), session: session, request: Self.queuedRequest(q.id),
            label: "Remove", quiet: true)
    }

    func isChanging(queued id: UInt64) -> Bool { isPending(request: Self.queuedRequest(id)) }

    private static func queuedRequest(_ id: UInt64) -> String { "queued:\(id)" }

    /// What's asked for session `ref`'s agent.
    func asks(of ref: SessionRef) -> [Ask] { asks.filter { $0.session == ref } }

    /// What's asked by no session listed: an MCP client of its own.
    var otherAsks: [Ask] {
        asks.filter { a in !sessions.contains { $0.id == a.session } }
    }

    func answer(_ ask: Ask, allow: Bool) {
        act(
            .answerAsk(project: ask.project, ask: ask.id, allow: allow), session: nil,
            request: ask.id, label: (allow ? ask.allow : ask.refuse) ?? "Answer")
    }

    // MARK: Files agents opened

    /// Those session `ref`'s agent opened, the last one first.
    func files(of ref: SessionRef) -> [OpenedFile] {
        files.filter { $0.session == ref }.reversed()
    }

    /// Those of no session listed (an MCP client of its own), likewise.
    var otherFiles: [OpenedFile] {
        files.filter { f in !sessions.contains { $0.id == f.session } }.reversed()
    }

    func readFile(_ id: UInt64) {
        if fileTexts[id] == nil { connection?.getFile(id: id) }
    }

    // MARK: Messages' pictures

    /// Whether the Mac can be asked for the pictures in `ref`'s messages.
    func isLive(_ ref: SessionRef) -> Bool { live.contains(ref) }

    /// The picture of a message's media that came into view: from the
    /// cache, else asked of the Mac.
    func loadThumbnail(_ id: UInt64, of ref: SessionRef) async {
        guard thumbnails[id] == nil, let mac else { return }
        if let data = await TranscriptCache.thumbnail(mac: mac.id, id: id) {
            if await show(thumbnail: id, data) { return }
        }
        guard live.contains(ref), thumbnails[id] == nil, askedThumbnails[id] == nil,
            !thumbnailQueue.contains(where: { $0.id == id })
        else { return }
        thumbnailQueue.append((id, ref))
        askThumbnails()
    }

    private func forgetThumbnails() {
        thumbnails = [:]
        viewedMedia = nil
    }

    private func askThumbnails() {
        guard let connection else { return }
        while askedThumbnails.count < Self.thumbnailsAtOnce, !thumbnailQueue.isEmpty {
            let next = thumbnailQueue.removeFirst()
            askedThumbnails[next.id] = next.session
            connection.getThumbnail(session: next.session, media: next.id)
        }
    }

    /// Decodes a picture off the main thread, and shows it if the same Mac's
    /// sessions are still open; false if it isn't a picture.
    @discardableResult
    private func show(thumbnail id: UInt64, _ data: Data) async -> Bool {
        let of = selected
        let image = await Task.detached { UIImage(data: data)?.preparingForDisplay() }.value
        guard selected == of, !opened.isEmpty else { return true }
        thumbnails[id] = image.map(Thumbnail.image) ?? .missing
        return image != nil
    }

    // MARK: Messages' videos

    /// The most a range of a video is, in bytes.
    var mediaChunk: UInt32 { connection?.mediaChunk() ?? 512 << 10 }

    /// Asks the Mac for a range of a video; false when it can't be asked now
    /// (asked again once the session is live: `resumePlaying`).
    func getMedia(session: SessionRef, media: UInt64, offset: UInt64, len: UInt32) -> Bool {
        guard live.contains(session), let connection else { return false }
        connection.getMedia(session: session, media: media, offset: offset, len: len)
        return true
    }

    func play(_ loader: VideoLoader) { videos[loader.media.id] = loader }

    func stopPlaying(_ loader: VideoLoader) {
        if videos[loader.media.id] === loader { videos[loader.media.id] = nil }
    }

    /// The session's videos ask again for what they still need.
    func resumePlaying(_ ref: SessionRef) {
        for v in videos.values where v.session == ref { v.resume() }
    }

    // MARK: Models and modes

    func setModel(_ id: String, session: SessionRef) {
        act(
            .setModel(value: id), session: session, request: Self.choiceRequest(session),
            label: "Model", quiet: true)
    }

    func setMode(_ id: String, session: SessionRef) {
        act(
            .setMode(mode: id), session: session, request: Self.choiceRequest(session),
            label: "Mode", quiet: true)
    }

    func isChoosing(in session: SessionRef) -> Bool {
        isPending(request: Self.choiceRequest(session))
    }

    private static func choiceRequest(_ s: SessionRef) -> String {
        "choice:\(s.project):\(s.session)"
    }

    // MARK: Previews

    func preview(of project: String) -> Preview? { previews.first { $0.project == project } }

    /// A preview's screen opened or closed.
    func watchPreviews(_ on: Bool) {
        previewScreens = max(0, previewScreens + (on ? 1 : -1))
        if previewScreens == (on ? 1 : 0) { connection?.watchPreviews(on: on) }
        askPictures()
    }

    /// Asks for the pictures not here yet, while a preview's screen is open.
    private func askPictures() {
        guard previewScreens > 0, let connection else { return }
        for p in previews {
            guard let id = p.picture?.id, pictures[p.project]?.id != id, askedPictures[id] == nil
            else { continue }
            // Only its newest is wanted.
            askedPictures = askedPictures.filter { $0.value.project != p.project }
            askedPictures[id] = p
            connection.getPicture(id: id)
        }
    }

    /// Changes what the Mac's Preview window shows.
    func change(_ preview: Preview, _ change: PreviewChange) {
        act(
            .changePreview(project: preview.project, file: preview.file, change: change),
            session: nil, request: Self.previewRequest(preview.project), label: "Preview",
            quiet: true)
    }

    func isChangingPreview(of project: String) -> Bool {
        isPending(request: Self.previewRequest(project))
    }

    private static func previewRequest(_ project: String) -> String { "preview:\(project)" }

    /// The projects a session may be started in: those with an agent
    /// that can start.
    var startable: [ProjectSummary] {
        projects.filter { !$0.agents.isEmpty }
    }

    /// Whether this iPhone may start a session now.
    var canStart: Bool { canAct && offersStart }

    /// Whether to show New Session: kept in place while `resuming`.
    var offersStart: Bool {
        (link == .connected || resuming) && scopes.prompt && !startable.isEmpty
    }

    /// Asks the Mac for a new session; it's opened once the agent has
    /// started it, and sent `start.prompt` if there is one.
    func start(_ start: NewSession) {
        guard let connection else {
            message = Message(title: "Not connected", text: "Your Mac can't be reached right now.")
            return
        }
        newSession = start
        startFailure = nil
        let id = connection.act(
            session: nil,
            kind: .newSession(project: start.project, agent: start.agent, worktree: start.worktree))
        pending[id] = PendingAct(session: nil, request: nil, label: "New session", start: start)
    }

    /// A new session is on its way.
    var isStarting: Bool { pending.values.contains { $0.start != nil } }

    func isPending(request: String) -> Bool {
        pending.values.contains { $0.request == request }
    }

    func isPending(session: SessionRef) -> Bool {
        pending.values.contains { $0.session == session && $0.request == nil }
    }
}

extension ActOutcome {
    var isDone: Bool {
        if case .done = self { return true }
        return false
    }
}

fileprivate enum News {
    case projects([ProjectSummary])
    case asks([Ask])
    case files([OpenedFile])
    case file(UInt64, FileText)
    case thumbnail(UInt64, Data)
    case mediaRange(UInt64, UInt64, UInt64, Data)
    case choices(SessionRef, SessionChoices)
    case queue(SessionRef, SessionQueue)
    case previews([Preview])
    case picture(UInt64, Data)
    case sessions([SessionSummary])
    case changed(SessionSummary)
    case transcript(SessionRef, [Entry], first: Bool, last: Bool)
    case entry(SessionRef, Entry)
    case act(UInt64, ActOutcome)
    case closed(CloseReason)
}

/// The core's listener for one connection: hands everything to the model
/// on the main thread, except the revocation's first steps, which happen
/// here before the core acknowledges.
private final class Listener: ConnectionListener, @unchecked Sendable {
    weak var model: AppModel?
    let generation: Int
    let mac: String

    init(model: AppModel, generation: Int, mac: String) {
        self.model = model
        self.generation = generation
        self.mac = mac
    }

    private func tell(_ news: News) {
        let gen = generation
        onMain { [weak model] in model?.handle(news, generation: gen) }
    }

    func projects(projects: [ProjectSummary]) { tell(.projects(projects)) }
    func asks(asks: [Ask]) { tell(.asks(asks)) }
    func files(files: [OpenedFile]) { tell(.files(files)) }
    func file(id: UInt64, text: FileText) { tell(.file(id, text)) }
    func thumbnail(session: SessionRef, media: UInt64, data: Data) { tell(.thumbnail(media, data)) }
    func mediaRange(session: SessionRef, media: UInt64, offset: UInt64, size: UInt64, data: Data) {
        tell(.mediaRange(media, offset, size, data))
    }
    func choices(session: SessionRef, model: Choices?, mode: Choices?) {
        tell(.choices(session, SessionChoices(model: model, mode: mode)))
    }
    func queue(session: SessionRef, prompts: [QueuedPrompt], more: UInt32) {
        tell(.queue(session, SessionQueue(prompts: prompts, more: more)))
    }
    func previews(previews: [Preview]) { tell(.previews(previews)) }
    func picture(id: UInt64, data: Data) { tell(.picture(id, data)) }
    func sessions(sessions: [SessionSummary]) { tell(.sessions(sessions)) }
    func sessionChanged(summary: SessionSummary) { tell(.changed(summary)) }
    func transcript(session: SessionRef, entries: [Entry], first: Bool, last: Bool) {
        tell(.transcript(session, entries, first: first, last: last))
    }
    func entry(session: SessionRef, entry: Entry) { tell(.entry(session, entry)) }
    func actResult(id: UInt64, outcome: ActOutcome) { tell(.act(id, outcome)) }
    func closed(reason: CloseReason) { tell(.closed(reason)) }

    func revoked() -> Bool {
        let gen = generation
        onMain { [weak model] in model?.revoking(generation: gen) }
        return Revocation.begin(mac: mac)
    }
}
