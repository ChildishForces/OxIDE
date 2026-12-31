// What the Mac's Preview window shows: a picture of the preview, or what
// its build said, with the window's own controls (which preview, the
// device, Light or Dark, Refresh). The controls change the Mac's window
// and so need the `prompt` scope. A picture is taken when a preview has
// been built or changed from here; it isn't live, and is never stored.

import SwiftUI
import UIKit

/// The project whose preview is open, for a sheet.
struct PreviewedProject: Identifiable {
    let id: String
}

/// A project's preview in the session list.
struct PreviewRow: View {
    let preview: Preview

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            OxideIcon("preview", size: 18).padding(.top, 2)
            VStack(alignment: .leading, spacing: 3) {
                Text(preview.name).font(Oxide.body).foregroundStyle(Oxide.text).lineLimit(2)
                HStack(spacing: 6) {
                    Text(preview.projectName).foregroundStyle(Oxide.textSecondary).lineLimit(1)
                    switch preview.state {
                    case .working: Text("· Building").foregroundStyle(Oxide.textSecondary)
                    case .failed: Text("· Failed").foregroundStyle(Oxide.error)
                    case .idle, .ready: EmptyView()
                    }
                }
                .font(Oxide.small)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 4)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

extension Preview {
    /// The name of the one shown, else its file's.
    var name: String {
        let i = Int(selected)
        return previews.indices.contains(i) ? previews[i] : fileName
    }

    var fileName: String { file.split(separator: "/").last.map(String.init) ?? file }
}

struct PreviewView: View {
    let project: String
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase

    var body: some View {
        let preview = app.preview(of: project)
        NavigationStack {
            Group {
                if let preview {
                    VStack(spacing: 0) {
                        stage(preview)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                        controls(preview)
                    }
                } else {
                    Note(text: app.canAct
                        ? "Your Mac's Preview window isn't showing anything."
                        : "Your Mac can't be reached right now.")
                        .padding(24)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .background(Oxide.shell.ignoresSafeArea())
            .navigationTitle(preview?.name ?? "Preview")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
                if let preview, app.scopes.prompt {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            app.change(preview, .refresh)
                        } label: {
                            OxideIcon("refresh", size: 20)
                        }
                        .accessibilityLabel("Refresh")
                        .disabled(!canChange)
                    }
                }
            }
        }
        .oxideStyle()
        // Room to read on an iPad, where a sheet is a small form.
        .presentationSizing(.page)
        // The app's own cover is under this sheet.
        .overlay {
            if phase != .active { PrivacyCover() }
        }
        .onAppear { app.watchPreviews(true) }
        .onDisappear { app.watchPreviews(false) }
        // An act that fails says why over this sheet, not under it.
        .alert(
            app.message?.title ?? "",
            isPresented: Binding(get: { app.message != nil }, set: { if !$0 { app.message = nil } }),
            presenting: app.message
        ) { _ in
            Button("OK") {}
        } message: {
            Text($0.text)
        }
    }

    private var canChange: Bool { app.canAct && !app.isChangingPreview(of: project) }

    // MARK: What it shows

    @ViewBuilder
    private func stage(_ preview: Preview) -> some View {
        if case .failed(let why) = preview.state {
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    Label {
                        Text("The preview failed").font(Oxide.bodyBold)
                    } icon: {
                        OxideIcon("statusError", size: 18)
                    }
                    // The build's own words, all that were sent.
                    Text(why).font(Oxide.mono()).textSelection(.enabled)
                        .padding(.horizontal, 14).padding(.vertical, 12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Oxide.codeBlock, in: OxideShape.rect(OxideShape.block))
                }
                .padding(16)
            }
        } else {
            let picture = app.pictures[project].flatMap { $0.file == preview.file ? $0 : nil }
            // An older one stays, faded, until the one of this state is here.
            let current = picture != nil && picture?.id == preview.picture?.id && preview.state == .ready
            ZStack {
                if let picture {
                    ZoomableImage(image: picture.image)
                        .opacity(current ? 1 : 0.4)
                        .accessibilityElement()
                        .accessibilityLabel("Picture of the preview \(preview.name)")
                        .accessibilityAddTraits(.isImage)
                }
                if let step = waiting(preview, hasPicture: current) {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text(step).font(Oxide.small).foregroundStyle(Oxide.text)
                    }
                    .padding(.horizontal, 14).padding(.vertical, 8)
                    .background(.thinMaterial, in: Capsule())
                } else if preview.state == .idle {
                    Note(text: "The preview isn't running. Refresh starts it.").padding(24)
                }
            }
        }
    }

    private func waiting(_ preview: Preview, hasPicture: Bool) -> String? {
        switch preview.state {
        case .working(let step): step.isEmpty ? "Building…" : step
        case .ready: hasPicture ? nil : "Waiting for a picture…"
        case .idle, .failed: nil
        }
    }

    // MARK: Controls

    private func controls(_ preview: Preview) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(preview.file).font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                .lineLimit(1).truncationMode(.head)
            if app.scopes.prompt {
                HStack(spacing: 8) {
                    if preview.previews.count > 1 {
                        menu(preview.name, label: "Preview") {
                            ForEach(Array(preview.previews.enumerated()), id: \.offset) { i, name in
                                choice(name, on: i == Int(preview.selected)) {
                                    app.change(preview, .select(preview: UInt32(i)))
                                }
                            }
                        }
                    }
                    if !preview.devices.isEmpty {
                        let device = preview.devices.first { $0.id == preview.device }
                        menu(device?.name ?? "Device", label: "Device") {
                            ForEach(preview.devices, id: \.id) { d in
                                choice(d.name, on: d.id == preview.device) {
                                    app.change(preview, .device(device: d.id))
                                }
                            }
                        }
                    }
                    Spacer(minLength: 0)
                    Picker("Appearance", selection: Binding(
                        get: { preview.dark },
                        set: { if $0 != preview.dark { app.change(preview, .appearance(dark: $0)) } }
                    )) {
                        Text("Light").tag(false)
                        Text("Dark").tag(true)
                    }
                    .pickerStyle(.segmented)
                    .fixedSize()
                }
                .disabled(!canChange)
            } else {
                Note(text: "This \(Device.name) isn't allowed to change the preview.")
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Oxide.background.ignoresSafeArea(edges: .bottom))
        .overlay(alignment: .top) { Rectangle().fill(Oxide.border).frame(height: 1) }
    }

    private func menu<Items: View>(
        _ title: String, label: String, @ViewBuilder items: () -> Items
    ) -> some View {
        Menu(content: items) {
            HStack(spacing: 4) {
                Text(title).lineLimit(1)
                OxideIcon("chevronDown", size: 14)
            }
        }
        .buttonStyle(OxideButtonStyle())
        .accessibilityLabel(label)
        .accessibilityValue(title)
    }

    @ViewBuilder
    private func choice(_ name: String, on: Bool, pick: @escaping () -> Void) -> some View {
        Toggle(name, isOn: Binding(get: { on }, set: { if $0 { pick() } }))
    }
}

/// A picture that fits its room, and zooms with a pinch or a double tap.
struct ZoomableImage: UIViewRepresentable {
    let image: UIImage
    /// The room kept round the picture, on each side, when it fits.
    var margin: CGFloat = 16
    /// A single tap (the gallery's, to hide its controls).
    var tapped: (() -> Void)? = nil
    /// Whether it's zoomed in, as that changes.
    var zoomed: ((Bool) -> Void)? = nil

    func makeUIView(context: Context) -> ZoomView { ZoomView() }

    func updateUIView(_ view: ZoomView, context: Context) {
        view.margin = margin
        view.tapped = tapped
        view.zoomed = zoomed
        view.show(image)
    }
}

final class ZoomView: UIScrollView, UIScrollViewDelegate {
    private let picture = UIImageView()
    private var room = CGSize.zero
    private var wasZoomed = false
    var margin: CGFloat = 16 {
        didSet { if margin != oldValue { fit() } }
    }
    var tapped: (() -> Void)?
    var zoomed: ((Bool) -> Void)?

    init() {
        super.init(frame: .zero)
        delegate = self
        showsHorizontalScrollIndicator = false
        showsVerticalScrollIndicator = false
        bouncesZoom = true
        picture.contentMode = .scaleAspectFit
        addSubview(picture)
        let twice = UITapGestureRecognizer(target: self, action: #selector(zoomHere))
        twice.numberOfTapsRequired = 2
        addGestureRecognizer(twice)
        let once = UITapGestureRecognizer(target: self, action: #selector(tappedOnce))
        once.require(toFail: twice)
        addGestureRecognizer(once)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// Keeps the zoom when the next picture has the same size.
    func show(_ image: UIImage) {
        guard picture.image !== image else { return }
        let same = picture.image?.size == image.size
        picture.image = image
        if !same { fit() }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if room != bounds.size {
            room = bounds.size
            fit()
        }
        center()
    }

    private func fit() {
        let edges = margin * 2
        guard let size = picture.image?.size, size.width > 0, size.height > 0, room.width > edges,
            room.height > edges
        else { return }
        zoomScale = 1
        let k = min((room.width - edges) / size.width, (room.height - edges) / size.height)
        picture.frame = CGRect(x: 0, y: 0, width: size.width * k, height: size.height * k)
        contentSize = picture.frame.size
        minimumZoomScale = 1
        // To at least a point for each of its pixels.
        maximumZoomScale = max(4, 1 / k)
        center()
    }

    /// In the middle while it's smaller than its room.
    private func center() {
        let x = max(0, (bounds.width - contentSize.width) / 2)
        let y = max(0, (bounds.height - contentSize.height) / 2)
        if contentInset.left != x || contentInset.top != y {
            contentInset = UIEdgeInsets(top: y, left: x, bottom: y, right: x)
        }
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { picture }
    func scrollViewDidZoom(_ scrollView: UIScrollView) {
        center()
        let now = zoomScale > minimumZoomScale + 0.01
        if now != wasZoomed {
            wasZoomed = now
            zoomed?(now)
        }
    }

    @objc private func tappedOnce() { tapped?() }

    @objc private func zoomHere(_ tap: UITapGestureRecognizer) {
        if zoomScale > 1 {
            setZoomScale(1, animated: true)
        } else {
            let at = tap.location(in: picture)
            let side = CGSize(width: bounds.width / 2.5, height: bounds.height / 2.5)
            zoom(
                to: CGRect(
                    x: at.x - side.width / 2, y: at.y - side.height / 2, width: side.width,
                    height: side.height), animated: true)
        }
    }
}
