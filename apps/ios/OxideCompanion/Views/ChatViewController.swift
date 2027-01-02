// The transcript's list in UIKit: a collection view whose rows are SwiftUI
// (`EntryView`, through `UIHostingConfiguration`), with the floating glass
// composer over its bottom edge (D-1797272482). Scrolling, the keyboard and
// the bottom edge are UIKit's, which a chat needs to be reliable: the list
// keeps its bottom while you're there and the transcript grows; it moves
// in one animation with the keyboard; and a tap that no control takes
// dismisses the keyboard.

import SwiftUI
import UIKit

/// A row of the transcript.
enum ChatRow: Hashable {
    /// What's shown is a saved copy, and why.
    case cached(String)
    /// "Loading…" or "Nothing saved", when there are no entries.
    case placeholder(String)
    case entry(UInt64)
    /// What OxIDE asks for the session's agent, after its entries.
    case ask(String)
    /// Steps in a row as one line, by the first one's id.
    case run(UInt64)
    /// What the agent is doing, last while it works.
    case working
}

/// The transcript's list and composer, for SwiftUI.
struct ChatView: UIViewControllerRepresentable {
    let session: SessionRef
    let notices: [ChatRow]
    let entries: [Entry]
    let asks: [Ask]
    /// What the agent is doing ("Running a command…"), while it works.
    let working: String?
    let app: AppModel
    /// What a tapped link does (`LinkGuard`'s confirmation).
    let openURL: OpenURLAction
    /// The picture the gallery opens on (`AppModel.viewedMedia`).
    let viewed: EntryMedia?

    func makeUIViewController(context: Context) -> ChatViewController {
        ChatViewController(session: session, app: app, openURL: openURL)
    }

    func updateUIViewController(_ controller: ChatViewController, context: Context) {
        controller.show(notices: notices, entries: entries, asks: asks, working: working)
        controller.showGallery(viewed)
    }

    /// The chat is gone (the app locked, a toast's link led elsewhere): so
    /// is its gallery, which UIKit would otherwise leave over what's next.
    static func dismantleUIViewController(_ controller: ChatViewController, coordinator: ()) {
        controller.closeGallery()
    }
}

final class ChatViewController: UIViewController, UICollectionViewDelegate, UIGestureRecognizerDelegate {
    private let session: SessionRef
    private let app: AppModel
    private let openURL: OpenURLAction
    private let list = ChatCollectionView(frame: .zero, collectionViewLayout: UICollectionViewFlowLayout())
    private lazy var listRef = TranscriptListRef(list)
    private var source: UICollectionViewDiffableDataSource<Int, ChatRow>!
    private var composer: UIHostingController<AnyView>!
    /// The entries shown, by id, as the rows were last configured.
    private var entries: [UInt64: Entry] = [:]
    /// And in order, for the gallery's pictures.
    private var ordered: [Entry] = []
    private weak var gallery: GalleryController?
    private var asks: [String: Ask] = [:]
    private var working: String?
    /// The entries that start someone's part of a turn, with who: "You",
    /// or the agent's name (the desktop's actor labels).
    private var actors: [UInt64: String] = [:]
    /// The runs of steps shown as one line, by their first entry's id.
    private var runs: [UInt64: StepsRun] = [:]
    private let openRuns = OpenRuns()
    /// When each part of each reply arrived, for revealing what streams in.
    private let arrivals = StreamArrivals()
    private let folds = Folding()
    /// How many lines are opening or closing now.
    private var foldsMoving = 0
    /// The list is at its bottom, and stays there as it grows. Only the
    /// user changes it: by scrolling, or by opening a line (`folding`).
    private var pinned = true
    /// How far the keyboard lifts the composer above the bottom safe area.
    private var lift: CGFloat = 0
    private var composerHeight: CGFloat = 0
    /// The composer's height, as its content measures it.
    private lazy var composerFit = composer.view.heightAnchor.constraint(equalToConstant: 60)
    private var shown = false
    /// Jump to Latest: floats above the composer at the right once the
    /// list is a screen or more above its bottom.
    private let jump = UIButton(configuration: .glass())
    private var jumpShown = false

    init(session: SessionRef, app: AppModel, openURL: OpenURLAction) {
        self.session = session
        self.app = app
        self.openURL = openURL
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a storyboard") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(named: "background")

        list.collectionViewLayout = layout()
        list.backgroundColor = .clear
        list.alwaysBounceVertical = true
        list.keyboardDismissMode = .interactive
        list.selfSizingInvalidation = .enabledIncludingConstraints
        list.bottomEdgeEffect.style = .soft
        list.delegate = self
        list.translatesAutoresizingMaskIntoConstraints = false
        list.contentSizeChanged = { [weak self] in
            self?.alignBottom()
            self?.keepBottom()
            self?.showJump()
        }
        folds.changed = { [weak self] on in self?.folding(on) }
        view.addSubview(list)

        let cell = UICollectionView.CellRegistration<UICollectionViewCell, ChatRow> {
            [unowned self] cell, _, row in
            cell.contentConfiguration = UIHostingConfiguration { self.content(for: row) }
                .margins(.all, 0)
            cell.backgroundConfiguration = .clear()
        }
        source = UICollectionViewDiffableDataSource(collectionView: list) { list, path, row in
            list.dequeueConfiguredReusableCell(using: cell, for: path, item: row)
        }

        // The composer floats over the list's bottom edge, on the keyboard.
        // Its own height whatever it's offered (the hosting view proposes
        // the height it has, which would hold a growing prompt to its first
        // line), given to its view's height constraint as it changes: the
        // hosting view's intrinsic size doesn't reach Auto Layout as the
        // prompt grows, so its last lines went under the keyboard.
        composer = UIHostingController(
            rootView: AnyView(
                ComposerView(ref: session).environment(app).oxideStyle()
                    .fixedSize(horizontal: false, vertical: true)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: {
                        [weak self] height in self?.composerGrew(to: height)
                    }))
        composer.view.backgroundColor = .clear
        composer.sizingOptions = []
        composer.safeAreaRegions = []
        addChild(composer)
        composer.view.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(composer.view)
        composer.didMove(toParent: self)
        // The list's soft bottom edge sits under the composer.
        let edge = UIScrollEdgeElementContainerInteraction()
        edge.scrollView = list
        edge.edge = .bottom
        composer.view.addInteraction(edge)

        // As wide as the chat, up to the rows' column.
        let widest = composer.view.widthAnchor.constraint(equalToConstant: Self.column)
        widest.priority = .defaultHigh
        NSLayoutConstraint.activate([
            list.topAnchor.constraint(equalTo: view.topAnchor),
            list.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            list.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            list.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            composer.view.centerXAnchor.constraint(equalTo: view.safeAreaLayoutGuide.centerXAnchor),
            composer.view.widthAnchor.constraint(
                lessThanOrEqualTo: view.safeAreaLayoutGuide.widthAnchor),
            composer.view.widthAnchor.constraint(lessThanOrEqualToConstant: Self.column),
            widest,
            composer.view.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
            composerFit,
        ])

        var look = UIButton.Configuration.glass()
        look.image = UIImage(named: "chevronDown").map { icon in
            UIGraphicsImageRenderer(size: CGSize(width: 18, height: 18)).image { _ in
                icon.draw(in: CGRect(x: 0, y: 0, width: 18, height: 18))
            }.withRenderingMode(.alwaysTemplate)
        }
        look.baseForegroundColor = UIColor(named: "text")
        look.cornerStyle = .capsule
        look.contentInsets = NSDirectionalEdgeInsets(top: 13, leading: 13, bottom: 13, trailing: 13)
        jump.configuration = look
        jump.accessibilityLabel = "Jump to latest"
        jump.alpha = 0
        jump.transform = CGAffineTransform(scaleX: 0.8, y: 0.8)
        jump.isHidden = true
        jump.translatesAutoresizingMaskIntoConstraints = false
        jump.addTarget(self, action: #selector(jumpToLatest), for: .primaryActionTriggered)
        view.addSubview(jump)
        NSLayoutConstraint.activate([
            jump.trailingAnchor.constraint(equalTo: composer.view.trailingAnchor, constant: -16),
            jump.bottomAnchor.constraint(equalTo: composer.view.topAnchor, constant: -8),
            jump.widthAnchor.constraint(equalToConstant: 44),
            jump.heightAnchor.constraint(equalToConstant: 44),
        ])

        // A tap between rows dismisses the keyboard; a row's own taps are
        // its SwiftUI content's (`content(for:)`).
        let tap = UITapGestureRecognizer(target: self, action: #selector(dismissKeyboard))
        tap.cancelsTouchesInView = false
        tap.delegate = self
        list.addGestureRecognizer(tap)

        NotificationCenter.default.addObserver(
            self, selector: #selector(keyboardWillChange(_:)),
            name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
    }

    /// The rows' column moves with the safe area (the iPad's list, shown or
    /// hidden over the chat's side), which alone doesn't lay them out again.
    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        list.collectionViewLayout.invalidateLayout()
    }

    /// The composer's content changed height (a line typed or removed):
    /// its view follows, and the list's inset with it, keeping the bottom
    /// in view if it was.
    private func composerGrew(to height: CGFloat) {
        guard height > 0, abs(composerFit.constant - height) > 0.5 else { return }
        composerFit.constant = height
        view.setNeedsLayout()
        view.layoutIfNeeded()
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let height = composer.view.frame.height
        if height != composerHeight {
            composerHeight = height
            setInsets()
        }
        alignBottom()
        keepBottom()
    }

    #if DEBUG && targetEnvironment(simulator)
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        let opening = DebugLaunch.openRuns()
        if opening > 0 {
            DispatchQueue.main.asyncAfter(deadline: .now() + opening) { [weak self] in
                guard let self else { return }
                self.openRuns.ids.formUnion(self.runs.keys)
            }
        }
        let after = DebugLaunch.tapJump()
        if after > 0 {
            DispatchQueue.main.asyncAfter(deadline: .now() + after) { [weak self] in
                self?.jump.sendActions(for: .primaryActionTriggered)
            }
        }
    }
    #endif

    // MARK: Rows

    /// Shows the transcript's rows; entries that changed are configured again
    /// in place.
    func show(notices: [ChatRow], entries all: [Entry], asks waiting: [Ask], working now: String?) {
        var (nextRuns, folded) = Self.fold(all)
        let previous = entries
        var next: [UInt64: Entry] = [:]
        var rows = notices
        var changed: [ChatRow] = []
        var nextActors: [UInt64: String] = [:]
        let agent = app.summary(session)?.agent ?? "Agent"
        var speaking: String? = nil
        for entry in all where next[entry.id] == nil {
            next[entry.id] = entry
            if nextRuns[entry.id] != nil {
                rows.append(.run(entry.id))
            } else if !folded.contains(entry.id) {
                rows.append(.entry(entry.id))
            }
            switch entry.body {
            case .notice, .usage:
                break
            case .user:
                nextActors[entry.id] = "You"
                speaking = "You"
            default:
                if speaking != agent { nextActors[entry.id] = agent }
                speaking = agent
            }
            let moved = nextActors[entry.id] != actors[entry.id]
            if let old = entries[entry.id], old != entry || moved { changed.append(.entry(entry.id)) }
        }
        for (id, run) in nextRuns {
            var run = run
            run.actor = nextActors[id]
            if let old = runs[id], old != run { changed.append(.run(id)) }
            nextRuns[id] = run
        }
        entries = next
        ordered = all
        actors = nextActors
        runs = nextRuns
        // What an id asks never changes, so these are never configured again.
        asks = Dictionary(waiting.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        rows += waiting.map { .ask($0.id) }
        if now != nil { rows.append(.working) }
        if now != nil, working != nil, now != working { changed.append(.working) }
        working = now
        // Only a live row or two animates in. The whole transcript (a saved
        // copy replaced by the Mac's, pages, a session that moved on while
        // it wasn't open) appears in place, at the bottom: animated, it
        // would slide the list down to it as the screen opens.
        let shownRows = source.snapshot().itemIdentifiers
        let before = Set(shownRows).subtracting([.working])
        let after = Set(rows).subtracting([.working])
        let moved = before.subtracting(after).count + after.subtracting(before).count
        // Text that arrives while the transcript is on screen is revealed as
        // it streams in; a transcript that loads appears as it is.
        let live = shown && moved <= 2 && view.window != nil && transitionCoordinator == nil
        for entry in all {
            guard case .agent(let markdown, _) = entry.body else { continue }
            if previous[entry.id] == nil, live {
                arrivals.arrived(entry.id, markdown: markdown)
            } else {
                arrivals.update(entry.id, markdown: markdown, live: live)
            }
        }
        arrivals.keep(Set(next.keys))
        // Rows only configured again (a reply streaming in) take their new
        // height at once, in the pass that keeps the bottom in view: animated,
        // the rows below the reply would slide down after the list had moved.
        let animate = live && shownRows != rows
        var snapshot = NSDiffableDataSourceSnapshot<Int, ChatRow>()
        snapshot.appendSections([0])
        snapshot.appendItems(rows)
        // Only rows still shown: an entry may have joined a run.
        snapshot.reconfigureItems(changed.filter(rows.contains))
        source.apply(snapshot, animatingDifferences: animate)
        if !all.isEmpty { shown = true }
        if animate { keepBottom() } else { settle() }
    }

    /// The transcript's runs of two or more steps, by their first entry's
    /// id, and the ids of every entry in one (the Rust core's `foldSteps`,
    /// which folds as the desktop does).
    private static func fold(_ all: [Entry]) -> (runs: [UInt64: StepsRun], folded: Set<UInt64>) {
        // The usage line is always last, and isn't part of the work.
        let end = all.lastIndex { if case .usage = $0.body { false } else { true } }
        var runs: [UInt64: StepsRun] = [:]
        var folded: Set<UInt64> = []
        let marks: [FoldEntry] = all.map {
            switch $0.body {
            case .thought: .thought
            case .tool(let title, let tool, _, _): .tool(tool: tool, title: title)
            case .diff: .diff
            default: .other
            }
        }
        for run in foldSteps(entries: marks) {
            let steps = Array(all[Int(run.first)...Int(run.last)])
            runs[steps[0].id] = StepsRun(
                entries: steps, summary: run.summary, actor: nil, last: Int(run.last) == end)
            folded.formUnion(steps.map(\.id))
        }
        return (runs, folded)
    }

    // MARK: The gallery

    func closeGallery() {
        if let gallery, presentedViewController === gallery { gallery.dismiss(animated: false) }
    }

    /// Opens the gallery on `media`, or closes it when that's nil.
    func showGallery(_ media: EntryMedia?) {
        guard let media else {
            if let gallery, presentedViewController === gallery, !gallery.isBeingDismissed {
                gallery.dismiss(animated: true)
            }
            return
        }
        guard gallery == nil else { return }
        guard isViewLoaded, view.window != nil, presentedViewController == nil else {
            // Something else is over the chat: the ask is dropped.
            DispatchQueue.main.async { [app] in app.viewedMedia = nil }
            return
        }
        let items = galleryItems(opening: media)
        let opened = GalleryController(
            items: items, current: media.id, session: session, app: app
        ) { [weak self] id in self?.tile(of: id) }
        opened.state.moved = { [weak self] id in self?.reveal(id) }
        opened.closed = { [weak self] in
            self?.gallery = nil
            self?.app.viewedMedia = nil
        }
        gallery = opened
        present(opened, animated: true)
    }

    /// The pictures and videos in the session's messages, oldest first,
    /// each once.
    private func galleryItems(opening media: EntryMedia) -> [EntryMedia] {
        var seen = Set<UInt64>()
        var items: [EntryMedia] = []
        for entry in ordered {
            let listed: [EntryMedia]
            switch entry.body {
            case .user(_, let m, _), .agent(_, let m): listed = m
            default: continue
            }
            for m in listed where seen.insert(m.id).inserted {
                items.append(m)
            }
        }
        return items.contains(media) ? items : [media]
    }

    /// The latest entry whose message lists `media`.
    private func entry(showing media: UInt64) -> UInt64? {
        ordered.last { entry in
            switch entry.body {
            case .user(_, let m, _), .agent(_, let m): m.contains { $0.id == media }
            default: false
            }
        }?.id
    }

    /// The tile of `media` while it's in sight, for the zoom transition: the
    /// one tapped, else the latest message's.
    private func tile(of media: UInt64) -> UIView? {
        let seen = list.bounds.inset(by: list.adjustedContentInset)
        let tiles = MediaSources.shared.views(for: media)
            .filter { $0.isDescendant(of: list) }
            .map { (view: $0, frame: $0.convert($0.bounds, to: list)) }
            .filter { seen.intersects($0.frame) }
        let tapped = tiles.first { $0.view === MediaSources.shared.tapped }
        return (tapped ?? tiles.max { $0.frame.minY < $1.frame.minY })?.view
    }

    /// Scrolls the chat, under the gallery, to the message of the picture
    /// it shows, as Photos does, so closing it shrinks it into its tile.
    private func reveal(_ media: UInt64) {
        guard tile(of: media) == nil, let id = entry(showing: media),
            let path = source.indexPath(for: .entry(id))
        else { return }
        list.scrollToItem(at: path, at: .centeredVertically, animated: false)
        list.layoutIfNeeded()
        pinned = bottom - list.contentOffset.y < 8
        list.pinned = pinned
        showJump()
    }

    @ViewBuilder
    private func content(for row: ChatRow) -> some View {
        Group {
            switch row {
            case .cached(let text):
                HStack(spacing: 8) {
                    OxideIcon("queued")
                    Note(text: text)
                }
            case .placeholder(let text):
                Note(text: text)
            case .entry(let id):
                if let entry = entries[id] { EntryView(entry: entry, session: session, actor: actors[id]) }
            case .ask(let id):
                if let ask = asks[id] { AskCard(ask: ask) }
            case .working:
                if let working { WorkingLine(label: working) }
            case .run(let id):
                if let run = runs[id] { StepsView(run: run, session: session, open: openRuns) }
            }
        }
        // UIKit-hosted rows don't inherit SwiftUI's environment.
        .oxideStyle()
        .frame(maxWidth: .infinity, alignment: .leading)
        // A row is as tall as its content wants: a cell's first proposal is
        // the layout's estimate, which would cut text short.
        .fixedSize(horizontal: false, vertical: true)
        // A tap no control in the row takes (buttons, links and cards take
        // theirs first) dismisses the keyboard.
        .contentShape(.rect)
        .onTapGesture { [weak self] in self?.dismissKeyboard() }
        .environment(app)
        .environment(\.openURL, openURL)
        .environment(\.folding, folds)
        .environment(\.transcriptList, listRef)
        .environment(\.streamArrivals, arrivals)
    }

    /// The most the chat's rows and composer take of a wide screen, the
    /// room at their sides included, in the middle of it: longer lines are
    /// hard to read.
    private static let column: CGFloat = 752
    /// The room at the rows' sides.
    private static let side: CGFloat = 16

    private func layout() -> UICollectionViewCompositionalLayout {
        UICollectionViewCompositionalLayout { [weak list] _, environment in
            let safe = list?.safeAreaInsets ?? .zero
            let room = environment.container.contentSize.width - safe.left - safe.right
            let side = Self.side + max(0, (room - Self.column) / 2)
            return Self.section(left: safe.left + side, right: safe.right + side)
        }
    }

    private static func section(left: CGFloat, right: CGFloat) -> NSCollectionLayoutSection {
        let size = NSCollectionLayoutSize(widthDimension: .fractionalWidth(1), heightDimension: .estimated(80))
        let group = NSCollectionLayoutGroup.vertical(layoutSize: size, subitems: [NSCollectionLayoutItem(layoutSize: size)])
        let section = NSCollectionLayoutSection(group: group)
        section.interGroupSpacing = 12
        // The safe area is in the sides given.
        section.contentInsetsReference = .none
        section.contentInsets = NSDirectionalEdgeInsets(top: 16, leading: left, bottom: 16, trailing: right)
        return section
    }

    // MARK: The bottom

    /// The offset that shows the list's bottom.
    private var bottom: CGFloat {
        max(-list.adjustedContentInset.top, list.contentSize.height + list.adjustedContentInset.bottom - list.bounds.height)
    }

    /// Lays the list out at its bottom now, before the next frame: the rows
    /// there size themselves as they're laid out, which moves the bottom,
    /// so this goes again until it stays put.
    private func settle() {
        guard pinned, list.bounds.height > 0 else { return }
        for _ in 0..<8 {
            list.layoutIfNeeded()
            let target = bottom
            if abs(list.contentOffset.y - target) <= 0.5 { break }
            list.contentOffset.y = target
        }
    }

    override func viewIsAppearing(_ animated: Bool) {
        super.viewIsAppearing(animated)
        // At its bottom from the push's first frame, not scrolled there.
        view.layoutIfNeeded()
        settle()
    }

    /// Keeps a transcript shorter than the screen at its bottom, above the
    /// composer, as a chat's is: the space above it is the list's top
    /// inset. A row that grows then grows upward, as it does once the
    /// transcript fills the screen.
    private func alignBottom() {
        let bars = list.adjustedContentInset.top - list.contentInset.top
        let room = list.bounds.height - bars - list.adjustedContentInset.bottom
        let space = room > 0 ? max(0, room - list.contentSize.height) : 0
        guard abs(list.contentInset.top - space) > 0.5 else { return }
        list.contentInset.top = space
    }

    /// Keeps the list at its bottom while it's pinned there.
    private func keepBottom() {
        list.pinned = pinned
        #if DEBUG && targetEnvironment(simulator)
        if DebugLaunch.chatTop() {
            list.contentOffset.y = -list.adjustedContentInset.top
            return
        }
        #endif
        guard pinned, list.bounds.height > 0, abs(list.contentOffset.y - bottom) > 0.5 else { return }
        list.contentOffset.y = bottom
    }

    /// A line the user opens or closes stays where it is: the list doesn't
    /// follow its bottom meanwhile, nor after if what opened pushed the
    /// bottom away.
    private func folding(_ on: Bool) {
        foldsMoving = max(0, foldsMoving + (on ? 1 : -1))
        if foldsMoving > 0 {
            list.folding = true
            pinned = false
            list.pinned = false
            return
        }
        list.layoutIfNeeded()
        list.folding = false
        pinned = bottom - list.contentOffset.y < 8
        list.pinned = pinned
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        showJump()
        // Only the user's scrolling pins or unpins the list.
        guard scrollView.isTracking || scrollView.isDecelerating else { return }
        pinned = bottom - scrollView.contentOffset.y < 8
        list.pinned = pinned
    }

    /// Jump to Latest shows while the list is at least a screen (the part
    /// of it not under the bars and composer) above its bottom.
    private func showJump() {
        let screen = list.bounds.height - list.adjustedContentInset.top - list.adjustedContentInset.bottom
        let show = screen > 0 && bottom - list.contentOffset.y >= screen
        guard show != jumpShown else { return }
        jumpShown = show
        if show { jump.isHidden = false }
        let duration = UIAccessibility.isReduceMotionEnabled ? 0 : 0.2
        UIView.animate(withDuration: duration, delay: 0, options: [.beginFromCurrentState, .allowUserInteraction]) {
            self.jump.alpha = show ? 1 : 0
            self.jump.transform = show ? .identity : CGAffineTransform(scaleX: 0.8, y: 0.8)
        } completion: { _ in
            if !self.jumpShown { self.jump.isHidden = true }
        }
    }

    /// Back to the bottom, following the transcript again.
    @objc private func jumpToLatest() {
        #if DEBUG && targetEnvironment(simulator)
        DebugLaunch.chatTopUntilJump = false
        #endif
        pinned = true
        list.pinned = true
        list.setContentOffset(CGPoint(x: list.contentOffset.x, y: bottom), animated: true)
    }

    func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
        // Rows that sized themselves on the way down moved the bottom.
        keepBottom()
    }

    /// The composer and the keyboard above the bottom safe area, which the
    /// list adds itself.
    private func setInsets() {
        let inset = composerHeight + lift
        list.contentInset.bottom = inset
        list.verticalScrollIndicatorInsets.bottom = inset
        alignBottom()
    }

    // MARK: The keyboard

    /// As the keyboard comes or goes, the list keeps its distance from its
    /// bottom: its inset and offset change in one animation with the
    /// keyboard's duration and curve, begun from its notification, so Core
    /// Animation runs it with the keyboard and the composer (on the keyboard
    /// layout guide), in lockstep.
    @objc private func keyboardWillChange(_ note: Notification) {
        // While the navigation stack moves (a swipe back, which may still be
        // canceled), the keyboard moves sideways with this screen rather
        // than down, though UIKit reports where it would end if the screen
        // left. Following that would shift the transcript under a composer
        // the keyboard still holds up; if the screen does leave, it's gone.
        guard transitionCoordinator == nil else { return }
        guard let info = note.userInfo,
            let end = info[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect,
            let screen = (note.object as? UIScreen) ?? view.window?.screen
        else { return }
        let frame = view.convert(end, from: screen.coordinateSpace)
        // The iPad's floating keyboard covers what it's over, and moves
        // nothing: only one across the screen's bottom does.
        let docked = end.width >= screen.bounds.width && end.maxY >= screen.bounds.maxY
        let covered = docked ? max(0, view.bounds.maxY - frame.minY) : 0
        let lift = max(0, covered - view.safeAreaInsets.bottom)
        let change = lift - self.lift
        guard change != 0 else { return }
        self.lift = lift
        let fromBottom = bottom - list.contentOffset.y
        let duration = info[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0.25
        let curve = info[UIResponder.keyboardAnimationCurveUserInfoKey] as? UInt ?? 7
        UIView.animate(
            withDuration: duration, delay: 0,
            options: [UIView.AnimationOptions(rawValue: curve << 16), .beginFromCurrentState]
        ) {
            self.setInsets()
            self.list.contentOffset.y = max(-self.list.adjustedContentInset.top, self.bottom - fromBottom)
            self.view.layoutIfNeeded()
        }
    }

    @objc private func dismissKeyboard() {
        view.window?.endEditing(true)
    }

    /// The list's tap takes only taps between rows.
    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        var view = touch.view
        while let current = view, current !== list {
            if current is UICollectionViewCell { return false }
            view = current.superview
        }
        return true
    }
}

/// The list a row is in, for a row that animates its own height
/// (`ChatCollectionView.followRows`). Weak, as the list holds its rows.
final class TranscriptListRef {
    weak var list: ChatCollectionView?
    init(_ list: ChatCollectionView) { self.list = list }
}

extension EnvironmentValues {
    @Entry var transcriptList: TranscriptListRef? = nil
}

/// A collection view that says when its content size changes, so the list
/// can keep its bottom as rows arrive and size themselves.
final class ChatCollectionView: UICollectionView {
    var contentSizeChanged: (() -> Void)?
    /// A row is opening or closing a line, and gives its new height every
    /// frame: it's laid out at that height at once. UIKit would animate to
    /// each on a curve of its own, which the row's content, centered in the
    /// cell, would show by jumping.
    var folding = false
    /// The list follows its bottom: a row growing as the agent streams is
    /// laid out at its new height at once, in the same pass that keeps the
    /// bottom in view. UIKit would animate the row to it, so the text grew
    /// down under the composer and the list caught up after.
    var pinned = true

    /// Until when rows' new heights are taken as they come.
    private var followingUntil: CFTimeInterval = 0

    /// A row is about to animate its own height (a question sliding in): for
    /// as long as that takes, the list lays out without animating. UIKit
    /// would animate to each frame's height as well, and the row's frame
    /// would trail its content.
    func followRows() {
        followingUntil = CACurrentMediaTime() + 1
    }

    override func layoutSubviews() {
        if folding || pinned || CACurrentMediaTime() < followingUntil {
            UIView.performWithoutAnimation { super.layoutSubviews() }
        } else {
            super.layoutSubviews()
        }
    }

    override var contentSize: CGSize {
        didSet { if contentSize != oldValue { contentSizeChanged?() } }
    }
}
