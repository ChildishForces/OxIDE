// A message's video, played in the gallery from the file on the Mac: AVPlayer
// reads it through a resource loader that asks the Mac for ranges of it
// (`Connection.getMedia`, at most a chunk of 512 KiB each), so it starts
// before the whole file is here and seeks anywhere in it (D-1797746235).
// Each chunk that comes is kept in the Mac's cache (`VideoCache`), and a
// chunk kept there is read from it instead of being asked for again, so a
// video plays again, even offline, without the Mac sending it twice
// (D-1797941083). A few dozen chunks are held in memory as it plays.

import AVFoundation
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// MARK: Reading it from the Mac

/// Gives AVPlayer a video's bytes, as ranges asked of the Mac.
@MainActor
final class VideoLoader: NSObject, AVAssetResourceLoaderDelegate {
    let media: EntryMedia
    let session: SessionRef
    private weak var app: AppModel?
    /// The Mac whose cache keeps it.
    private let mac: String?
    private let chunk: UInt64
    /// The file's size, once the first range says it; 0: there's none.
    private var size: UInt64?
    /// What came, by chunk, and the order they were last used in.
    private var chunks: [UInt64: Data] = [:]
    private var used: [UInt64] = []
    /// Chunks asked for and not yet come.
    private var asked: Set<UInt64> = []
    private var requests: [AVAssetResourceLoadingRequest] = []
    /// It was stopped: chunks still being read from the cache are dropped.
    private var stopped = false
    private static let scheme = "oxide-media"
    /// Chunks kept: 24 MiB.
    private static let kept = 48
    /// Chunks asked for at once, and how far ahead of what's read.
    private static let atOnce = 3

    init(media: EntryMedia, session: SessionRef, app: AppModel) {
        self.media = media
        self.session = session
        self.app = app
        mac = app.mac?.id
        chunk = UInt64(app.mediaChunk)
        super.init()
    }

    /// The asset to play: its URL is made up, so AVPlayer asks this loader.
    func asset() -> AVURLAsset {
        var url = URLComponents()
        url.scheme = Self.scheme
        url.host = "media"
        url.path = "/\(media.id)/\(media.name)"
        let asset = AVURLAsset(url: url.url ?? URL(string: "\(Self.scheme)://media/\(media.id)")!)
        asset.resourceLoader.setDelegate(self, queue: .main)
        return asset
    }

    nonisolated func resourceLoader(
        _ resourceLoader: AVAssetResourceLoader,
        shouldWaitForLoadingOfRequestedResource request: AVAssetResourceLoadingRequest
    ) -> Bool {
        MainActor.assumeIsolated {
            requests.append(request)
            serve()
        }
        return true
    }

    nonisolated func resourceLoader(
        _ resourceLoader: AVAssetResourceLoader, didCancel request: AVAssetResourceLoadingRequest
    ) {
        MainActor.assumeIsolated {
            requests.removeAll { $0 === request }
        }
    }

    /// A range the Mac sent (`ConnectionListener.mediaRange`): kept in the
    /// cache, and played.
    func received(offset: UInt64, size: UInt64, data: Data) {
        guard !stopped else { return }
        if let mac {
            VideoCache.store(mac: mac, media: media.id, offset: offset, size: size, data: data)
        }
        arrived(offset: offset, size: size, data: data)
    }

    private func arrived(offset: UInt64, size: UInt64, data: Data) {
        let index = offset / chunk
        asked.remove(index)
        if let known = self.size, known != size {
            // The file changed on the Mac: what came of it before doesn't fit.
            chunks = [:]
            used = []
        }
        self.size = size
        if size > 0, !data.isEmpty {
            chunks[index] = Data(data)
            use(index)
        }
        serve()
    }

    /// The connection dropped: what was asked won't come.
    func lost() {
        asked = []
    }

    /// The session is live again: asks for what's still wanted.
    func resume() {
        serve()
    }

    /// Fails what AVPlayer still waits for, and forgets what came.
    func stop() {
        stopped = true
        for r in requests where !r.isFinished && !r.isCancelled {
            r.finishLoading(with: CocoaError(.userCancelled))
        }
        requests = []
        chunks = [:]
        used = []
        asked = []
    }

    /// Answers each waiting request from what's here, and asks the Mac for
    /// the chunks the first ones need next.
    private func serve() {
        guard let size else {
            if !requests.isEmpty { ask(0) }
            return
        }
        guard size > 0 else {
            let gone = NSError(
                domain: "OxideCompanion", code: 1,
                userInfo: [NSLocalizedDescriptionKey: "The video is no longer on your Mac."])
            for r in requests { r.finishLoading(with: gone) }
            requests = []
            return
        }
        var waiting: [AVAssetResourceLoadingRequest] = []
        for r in requests {
            if let info = r.contentInformationRequest {
                let ext = (media.name as NSString).pathExtension
                info.contentType = (UTType(filenameExtension: ext) ?? .movie).identifier
                info.contentLength = Int64(size)
                info.isByteRangeAccessSupported = true
            }
            guard let wanted = r.dataRequest else {
                r.finishLoading()
                continue
            }
            let end =
                wanted.requestsAllDataToEndOfResource
                ? size : min(size, UInt64(wanted.requestedOffset) + UInt64(wanted.requestedLength))
            var at = UInt64(max(0, wanted.currentOffset))
            while at < end, let data = chunks[at / chunk] {
                let base = at / chunk * chunk
                let to = min(end, base + UInt64(data.count))
                guard to > at else { break }
                wanted.respond(with: data.subdata(in: Int(at - base)..<Int(to - base)))
                use(at / chunk)
                at = to
            }
            if at >= end {
                r.finishLoading()
            } else {
                waiting.append(r)
                // What it needs next, and the chunks after it.
                for i in 0..<UInt64(Self.atOnce) where (at / chunk + i) * chunk < end {
                    ask(at / chunk + i)
                }
            }
        }
        requests = waiting
    }

    /// Reads a chunk from the cache, or asks the Mac for it when it isn't
    /// kept.
    private func ask(_ index: UInt64) {
        guard !stopped, chunks[index] == nil, !asked.contains(index), asked.count < Self.atOnce
        else { return }
        asked.insert(index)
        Task {
            if let mac, let kept = await VideoCache.chunk(mac: mac, media: media.id, chunk: index) {
                guard !stopped else { return }
                arrived(offset: index * chunk, size: kept.size, data: kept.data)
                return
            }
            // Dropped meanwhile (`lost`, `stop`): asked again when wanted.
            guard !stopped, asked.contains(index) else { return }
            guard let app,
                app.getMedia(
                    session: session, media: media.id, offset: index * chunk, len: UInt32(chunk))
            else {
                asked.remove(index)
                return
            }
        }
    }

    /// Marks a chunk as just used, and lets the least recently used go.
    private func use(_ index: UInt64) {
        used.removeAll { $0 == index }
        used.append(index)
        while used.count > Self.kept {
            chunks[used.removeFirst()] = nil
        }
    }
}

// MARK: Playing it

/// A video's player and what its controls show.
@MainActor
@Observable
final class VideoPlayback {
    let player: AVPlayer
    private(set) var time: Double = 0
    private(set) var duration: Double = 0
    private(set) var playing = false
    /// Waiting for more of it to come.
    private(set) var waiting = false
    private(set) var failed: String?
    /// A frame of it has been drawn: the poster can go.
    var shown = false
    /// The scrubber is being dragged: the time follows it, not the player.
    var scrubbing = false
    @ObservationIgnored private let loader: VideoLoader
    @ObservationIgnored private weak var app: AppModel?
    @ObservationIgnored private var observers: [NSKeyValueObservation] = []
    @ObservationIgnored private var ticks: Any?

    init(media: EntryMedia, session: SessionRef, app: AppModel) {
        self.app = app
        loader = VideoLoader(media: media, session: session, app: app)
        let item = AVPlayerItem(asset: loader.asset())
        player = AVPlayer(playerItem: item)
        app.play(loader)
        observers = [
            item.observe(\.status) { [weak self] _, _ in
                Task { @MainActor in self?.refresh() }
            },
            item.observe(\.duration) { [weak self] _, _ in
                Task { @MainActor in self?.refresh() }
            },
            player.observe(\.timeControlStatus) { [weak self] _, _ in
                Task { @MainActor in self?.refresh() }
            },
        ]
        ticks = player.addPeriodicTimeObserver(
            forInterval: CMTime(value: 1, timescale: 4), queue: .main
        ) { [weak self] time in
            MainActor.assumeIsolated {
                guard let self, !self.scrubbing else { return }
                self.time = time.seconds.isFinite ? time.seconds : 0
            }
        }
        NotificationCenter.default.addObserver(
            self, selector: #selector(ended), name: AVPlayerItem.didPlayToEndTimeNotification,
            object: item)
    }

    private func refresh() {
        guard let item = player.currentItem else { return }
        if item.status == .failed {
            failed = item.error?.localizedDescription ?? "The video can't be played."
        }
        let d = item.duration.seconds
        duration = d.isFinite ? d : 0
        playing = player.timeControlStatus != .paused
        waiting = player.timeControlStatus == .waitingToPlayAtSpecifiedRate
    }

    @objc private func ended() {
        // From the start again on the next play, as Photos does.
        player.seek(to: .zero)
        time = 0
    }

    func play() {
        // Its sound plays with the ring switch on silent, as a video's does.
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        player.play()
    }

    func pause() { player.pause() }

    func toggle() { playing ? pause() : play() }

    /// Seeks as the scrubber moves (`done`: it was let go).
    func seek(to seconds: Double, done: Bool) {
        time = seconds
        let to = CMTime(seconds: seconds, preferredTimescale: 600)
        if done {
            player.seek(to: to, toleranceBefore: .zero, toleranceAfter: .zero)
        } else {
            player.seek(to: to, toleranceBefore: .positiveInfinity, toleranceAfter: .positiveInfinity)
        }
    }

    /// Stops it and lets go of its bytes: the page is gone.
    func stop() {
        player.pause()
        if let ticks { player.removeTimeObserver(ticks) }
        ticks = nil
        observers = []
        NotificationCenter.default.removeObserver(self)
        player.replaceCurrentItem(with: nil)
        loader.stop()
        app?.stopPlaying(loader)
    }
}

/// A page of the gallery that's a video: its frame until it plays, then the
/// video, with its controls while the gallery's show.
struct GalleryVideo: View {
    let media: EntryMedia
    let session: SessionRef
    let state: GalleryState
    @Environment(AppModel.self) private var app
    @State private var playback: VideoPlayback?

    var body: some View {
        ZStack(alignment: .bottom) {
            stage
            // Above the home indicator: only the video fills the screen.
            if let playback, state.chrome, playback.failed == nil {
                VideoControls(playback: playback)
                    .padding(.horizontal, OxideShape.screenPadding)
                    .transition(.opacity)
            }
        }
        .onAppear {
            guard playback == nil else { return }
            playback = VideoPlayback(media: media, session: session, app: app)
            if state.current == media.id { playback?.play() }
        }
        .onDisappear {
            playback?.stop()
            playback = nil
        }
        // Turned to: it plays; turned away from: it stops.
        .onChange(of: state.current) { _, now in
            if now == media.id { playback?.play() } else { playback?.pause() }
        }
        .task(id: app.isLive(session)) {
            await app.loadThumbnail(media.id, of: session)
            if app.isLive(session) { app.resumePlaying(session) }
        }
    }

    private var stage: some View {
        ZStack {
            if case .image(let image) = app.thumbnails[media.id], playback?.shown != true {
                Image(uiImage: image).resizable().scaledToFit()
                    .accessibilityHidden(true)
            }
            if let playback {
                PlayerSurface(player: playback.player) { playback.shown = true }
                    .accessibilityElement()
                    .accessibilityLabel("Video \(media.name)")
                    .accessibilityAddTraits(.startsMediaSession)
                    .accessibilityAction { playback.toggle() }
            }
            if let failed = playback?.failed {
                Note(text: failed).padding(24)
            } else if playback?.waiting == true {
                ProgressView().controlSize(.large)
            } else if let playback, !playback.playing, state.chrome {
                Button { playback.play() } label: {
                    Image(systemName: "play.fill")
                        .font(.system(size: 28))
                        .foregroundStyle(Oxide.text)
                        .frame(width: OxideShape.control * 1.5, height: OxideShape.control * 1.5)
                        .contentShape(.circle)
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: .circle)
                .accessibilityLabel("Play")
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(.rect)
        .onTapGesture { state.chrome.toggle() }
        .ignoresSafeArea()
    }
}

/// Play or pause, where it is, the scrubber and what's left.
private struct VideoControls: View {
    let playback: VideoPlayback

    var body: some View {
        HStack(spacing: 12) {
            Button { playback.toggle() } label: {
                Image(systemName: playback.playing ? "pause.fill" : "play.fill")
                    .font(.system(size: 18))
                    .frame(width: OxideShape.control, height: OxideShape.control)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(playback.playing ? "Pause" : "Play")
            Text(Self.clock(playback.time))
                .font(Oxide.caption).monospacedDigit().foregroundStyle(Oxide.textSecondary)
            Slider(
                value: Binding(
                    get: { playback.time },
                    set: { playback.seek(to: $0, done: false) }),
                in: 0...max(playback.duration, 0.1)
            ) { editing in
                playback.scrubbing = editing
                if !editing { playback.seek(to: playback.time, done: true) }
            }
            .disabled(playback.duration <= 0)
            .accessibilityLabel("Position")
            .accessibilityValue(Self.clock(playback.time))
            Text("-" + Self.clock(max(0, playback.duration - playback.time)))
                .font(Oxide.caption).monospacedDigit().foregroundStyle(Oxide.textSecondary)
        }
        .foregroundStyle(Oxide.text)
        .padding(.leading, 4)
        .padding(.trailing, OxideShape.screenPadding)
        .frame(minHeight: OxideShape.control)
        .glassEffect(.regular, in: .capsule)
    }

    /// 0:07, 12:34, 1:02:03.
    static func clock(_ seconds: Double) -> String {
        let s = Int(seconds.isFinite ? seconds.rounded(.down) : 0)
        return s >= 3600
            ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
            : String(format: "%d:%02d", s / 60, s % 60)
    }
}

/// The player's picture, fitted.
private struct PlayerSurface: UIViewRepresentable {
    let player: AVPlayer
    /// Its first frame is drawn.
    let ready: () -> Void

    final class Surface: UIView {
        override class var layerClass: AnyClass { AVPlayerLayer.self }
        var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
        var observer: NSKeyValueObservation?
    }

    func makeUIView(context: Context) -> Surface {
        let view = Surface()
        view.playerLayer.videoGravity = .resizeAspect
        view.playerLayer.player = player
        view.observer = view.playerLayer.observe(\.isReadyForDisplay, options: [.initial, .new]) {
            layer, _ in
            guard layer.isReadyForDisplay else { return }
            Task { @MainActor in ready() }
        }
        return view
    }

    func updateUIView(_ view: Surface, context: Context) {
        if view.playerLayer.player !== player { view.playerLayer.player = player }
    }
}
