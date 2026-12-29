// A session's pictures and videos over the whole screen, as Photos shows them: opened
// from a message's tile with UIKit's zoom transition, which grows the
// picture out of its tile and, when the gallery closes (Close, or swiping
// it down), shrinks the one shown back into its own. Swiping sideways goes
// through every picture and video in the session's messages, oldest first;
// a pinch or a double tap zooms a picture, a video plays
// (`VideoPlayback.swift`), a tap hides the controls. The chat's rows are
// SwiftUI in UIKit cells, out of reach of SwiftUI's own zoom transition,
// so the tiles' pictures are UIKit views (`TileImage`) the transition can
// start from and end in (D-1797745005).

import SwiftUI
import UIKit

// MARK: The tiles' pictures

/// A message tile's picture, as a UIKit view the zoom transition can grow
/// out of and shrink back into.
final class TileImageView: UIImageView {
    var mediaID: UInt64 = 0
}

/// A tile's picture view, for the tile's button to say which was tapped.
@MainActor
final class TileRef {
    weak var view: TileImageView?
}

struct TileImage: UIViewRepresentable {
    let image: UIImage
    let id: UInt64
    let size: CGSize
    let tile: TileRef

    func makeUIView(context: Context) -> TileImageView {
        let view = TileImageView()
        view.contentMode = .scaleAspectFill
        view.clipsToBounds = true
        view.layer.cornerRadius = OxideShape.bubble
        view.layer.cornerCurve = .continuous
        // The tile's button takes the tap.
        view.isUserInteractionEnabled = false
        return view
    }

    func updateUIView(_ view: TileImageView, context: Context) {
        view.image = image
        view.mediaID = id
        MediaSources.shared.register(view)
        tile.view = view
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: TileImageView, context: Context) -> CGSize? {
        size
    }
}

/// The tiles on screen, for the zoom transition. A picture may be in
/// several messages, a tile in each; and a cell that's reused shows another
/// picture, so a view counts for the one it shows now.
@MainActor
final class MediaSources {
    static let shared = MediaSources()
    private let tiles = NSHashTable<TileImageView>.weakObjects()
    /// The tile last tapped: the gallery grows out of it, and shrinks back
    /// into it rather than another message's tile of the same picture.
    weak var tapped: TileImageView?

    func register(_ view: TileImageView) {
        tiles.add(view)
    }

    func views(for id: UInt64) -> [TileImageView] {
        tiles.allObjects.filter { $0.mediaID == id }
    }
}

// MARK: The gallery

@MainActor
@Observable
final class GalleryState {
    let items: [EntryMedia]
    /// The picture shown.
    var current: UInt64 {
        didSet {
            if current != oldValue {
                zoomed = false
                moved?(current)
            }
        }
    }
    /// The close button and the name show; a tap hides them.
    var chrome = true {
        didSet { if chrome != oldValue { chromeChanged?() } }
    }
    /// The picture shown is zoomed in: swiping down pans it instead of
    /// closing the gallery.
    var zoomed = false
    /// The app isn't in front (the app switcher, a system prompt): the
    /// privacy cover shows. From the window's scene, as a presented hosting
    /// controller is outside SwiftUI's scene and its `scenePhase`.
    var covered = false
    @ObservationIgnored var moved: ((UInt64) -> Void)?
    /// Turns to the next page (1) or the previous one (-1), as a swipe
    /// would.
    @ObservationIgnored var turn: ((Int) -> Void)?
    @ObservationIgnored var chromeChanged: (() -> Void)?

    init(items: [EntryMedia], current: UInt64) {
        self.items = items
        self.current = current
    }

    var index: Int? { items.firstIndex { $0.id == current } }
}

final class GalleryController: UIHostingController<AnyView> {
    let state: GalleryState
    /// Called once it has closed, however it was closed.
    var closed: (() -> Void)?

    /// `source` gives the tile on screen of a picture, to zoom from and
    /// back into; nil when it isn't in sight, and the gallery fades instead.
    init(
        items: [EntryMedia], current: UInt64, session: SessionRef, app: AppModel,
        source: @escaping @MainActor (UInt64) -> UIView?
    ) {
        let state = GalleryState(items: items, current: current)
        self.state = state
        var close: () -> Void = {}
        super.init(
            rootView: AnyView(
                GalleryView(state: state, session: session) { close() }
                    .environment(app)
                    .oxideStyle()))
        close = { [weak self] in self?.dismiss(animated: true) }
        view.backgroundColor = .clear
        overrideUserInterfaceStyle = .dark
        state.chromeChanged = { [weak self] in
            UIView.animate(withDuration: 0.2) {
                self?.setNeedsStatusBarAppearanceUpdate()
            }
            self?.setNeedsUpdateOfHomeIndicatorAutoHidden()
        }

        let options = UIViewController.Transition.ZoomOptions()
        // Zoomed in, a drag pans the picture.
        options.interactiveDismissShouldBegin = { [weak state] _ in !(state?.zoomed ?? false) }
        // The transition lines the tile up with the picture as it's fitted,
        // not with the whole screen.
        options.alignmentRectProvider = { [weak state, weak app] context in
            let bounds = context.zoomedViewController.view.bounds
            guard let state, let app, case .image(let image) = app.thumbnails[state.current] else {
                return bounds
            }
            return Self.fitted(image.size, in: bounds)
        }
        // Over the chat, which stays on screen: taken off, it would close
        // its session (`TranscriptView.onDisappear`), and the pictures with
        // it; and it shows through as the gallery is swiped down.
        modalPresentationStyle = .overFullScreen
        preferredTransition = .zoom(options: options) { [weak state] _ in
            guard let state else { return nil }
            return MainActor.assumeIsolated { source(state.current) }
        }
    }

    @MainActor @preconcurrency required dynamic init?(coder: NSCoder) { fatalError("not from a storyboard") }

    override func viewIsAppearing(_ animated: Bool) {
        super.viewIsAppearing(animated)
        guard let scene = view.window?.windowScene else { return }
        state.covered = scene.activationState != .foregroundActive
        let center = NotificationCenter.default
        center.addObserver(
            self, selector: #selector(sceneActive), name: UIScene.didActivateNotification, object: scene)
        center.addObserver(
            self, selector: #selector(sceneInactive), name: UIScene.willDeactivateNotification, object: scene)
    }

    @objc private func sceneActive() { state.covered = false }
    @objc private func sceneInactive() { state.covered = true }

    override var prefersStatusBarHidden: Bool { !state.chrome }
    override var prefersHomeIndicatorAutoHidden: Bool { !state.chrome }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        #if DEBUG && targetEnvironment(simulator)
        DebugLaunch.driveGallery(state) { [weak self] in self?.dismiss(animated: true) }
        #endif
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isBeingDismissed { closed?() }
    }

    /// A picture of `size` fitted in `bounds`, centered.
    static func fitted(_ size: CGSize, in bounds: CGRect) -> CGRect {
        guard size.width > 0, size.height > 0 else { return bounds }
        let k = min(bounds.width / size.width, bounds.height / size.height)
        let fit = CGSize(width: size.width * k, height: size.height * k)
        return CGRect(
            x: bounds.midX - fit.width / 2, y: bounds.midY - fit.height / 2,
            width: fit.width, height: fit.height)
    }
}

struct GalleryView: View {
    let state: GalleryState
    let session: SessionRef
    let close: () -> Void

    var body: some View {
        ZStack(alignment: .top) {
            Color.black.ignoresSafeArea()
            GalleryPages(state: state, session: session)
                .ignoresSafeArea()
            if state.chrome {
                chrome.transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.2), value: state.chrome)
        // The app's own cover is under the gallery.
        .overlay {
            if state.covered { PrivacyCover() }
        }
        .accessibilityAction(.escape, close)
    }

    private var chrome: some View {
        let item = state.items.first { $0.id == state.current }
        return HStack(alignment: .center, spacing: 12) {
            Button(action: close) {
                OxideIcon("closeSmall", size: 16)
                    .frame(width: OxideShape.control, height: OxideShape.control)
                    .contentShape(.circle)
            }
            .buttonStyle(.plain)
            .glassEffect(.regular.interactive(), in: .circle)
            .accessibilityLabel("Close")
            Spacer(minLength: 0)
            if let item {
                VStack(spacing: 1) {
                    Text(item.name)
                        .font(Oxide.smallMedium).foregroundStyle(Oxide.text)
                        .lineLimit(1).truncationMode(.middle)
                    if state.items.count > 1, let i = state.index {
                        Text("\(i + 1) of \(state.items.count)")
                            .font(Oxide.caption).foregroundStyle(Oxide.textSecondary)
                            .monospacedDigit()
                    }
                }
                .padding(.horizontal, OxideShape.screenPadding)
                .frame(minHeight: OxideShape.control)
                .glassEffect(.regular, in: .capsule)
                .accessibilityElement(children: .combine)
            }
            Spacer(minLength: 0)
            // Balances the close button, so the name is centered.
            Color.clear.frame(width: OxideShape.control, height: OxideShape.control)
        }
        .padding(.horizontal, OxideShape.screenPadding)
    }
}

/// The pictures side by side, a page each, as Photos': UIKit's page view,
/// whose pages hand a pan to the next one once a zoomed picture reaches
/// its edge.
private struct GalleryPages: UIViewControllerRepresentable {
    let state: GalleryState
    let session: SessionRef
    @Environment(AppModel.self) private var app

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIViewController(context: Context) -> UIPageViewController {
        let pages = UIPageViewController(
            transitionStyle: .scroll, navigationOrientation: .horizontal,
            options: [.interPageSpacing: OxideShape.pageGap])
        pages.dataSource = context.coordinator
        pages.delegate = context.coordinator
        pages.view.backgroundColor = .clear
        if let first = context.coordinator.page(state.current) {
            pages.setViewControllers([first], direction: .forward, animated: false)
        }
        state.turn = { [weak pages, weak coordinator = context.coordinator] step in
            guard let pages, let coordinator, let shown = pages.viewControllers?.first,
                let next = coordinator.page(after: shown, by: step) as? GalleryPage
            else { return }
            pages.setViewControllers([next], direction: step > 0 ? .forward : .reverse, animated: true)
            coordinator.parent.state.current = next.mediaID
        }
        return pages
    }

    func updateUIViewController(_ pages: UIPageViewController, context: Context) {
        context.coordinator.parent = self
    }

    final class GalleryPage: UIHostingController<AnyView> {
        let mediaID: UInt64

        init(_ media: EntryMedia, parent: GalleryPages) {
            mediaID = media.id
            let page =
                media.video
                ? AnyView(GalleryVideo(media: media, session: parent.session, state: parent.state))
                : AnyView(GalleryPicture(media: media, session: parent.session, state: parent.state))
            super.init(rootView: AnyView(page.environment(parent.app).oxideStyle()))
            view.backgroundColor = .clear
        }

        @MainActor @preconcurrency required dynamic init?(coder: NSCoder) { fatalError("not from a storyboard") }
    }

    @MainActor
    final class Coordinator: NSObject, UIPageViewControllerDataSource, UIPageViewControllerDelegate {
        var parent: GalleryPages

        init(_ parent: GalleryPages) { self.parent = parent }

        func page(_ id: UInt64) -> GalleryPage? {
            parent.state.items.first { $0.id == id }.map { GalleryPage($0, parent: parent) }
        }

        func page(after page: UIViewController, by step: Int) -> UIViewController? {
            let items = parent.state.items
            guard let page = page as? GalleryPage,
                let i = items.firstIndex(where: { $0.id == page.mediaID }),
                items.indices.contains(i + step)
            else { return nil }
            return GalleryPage(items[i + step], parent: parent)
        }

        func pageViewController(
            _ pages: UIPageViewController, viewControllerBefore page: UIViewController
        ) -> UIViewController? { self.page(after: page, by: -1) }

        func pageViewController(
            _ pages: UIPageViewController, viewControllerAfter page: UIViewController
        ) -> UIViewController? { self.page(after: page, by: 1) }

        func pageViewController(
            _ pages: UIPageViewController, didFinishAnimating finished: Bool,
            previousViewControllers: [UIViewController], transitionCompleted completed: Bool
        ) {
            guard completed, let page = pages.viewControllers?.first as? GalleryPage else { return }
            parent.state.current = page.mediaID
        }
    }
}

/// One page: the picture, zoomable, or why it isn't there.
private struct GalleryPicture: View {
    let media: EntryMedia
    let session: SessionRef
    let state: GalleryState
    @Environment(AppModel.self) private var app

    var body: some View {
        Group {
            if case .image(let image) = app.thumbnails[media.id] {
                ZoomableImage(
                    image: image, margin: 0,
                    tapped: { state.chrome.toggle() },
                    zoomed: { zoomed in
                        if state.current == media.id { state.zoomed = zoomed }
                    }
                )
                .accessibilityElement()
                .accessibilityLabel("Picture \(media.name)")
                .accessibilityAddTraits(.isImage)
            } else {
                Group {
                    if app.thumbnails[media.id] == nil && app.isLive(session) {
                        ProgressView()
                    } else {
                        Note(text: "The picture is no longer here.").padding(24)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(.rect)
                .onTapGesture { state.chrome.toggle() }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .ignoresSafeArea()
        .task(id: app.isLive(session)) { await app.loadThumbnail(media.id, of: session) }
    }
}
