// OxIDE's SwiftUI preview host (D-334). Built once per toolchain by the
// Swift profile; one process per preview build.
//
// It loads a preview library (a thunk: see oxide-lang-swift's
// previews.rs), shows the chosen preview in an NSHostingView inside a
// borderless window placed far off screen (real AppKit layout, focus and
// animation, never seen). Then either:
// - (`"layers":true`, D-347) it moves the view's layer into a Core
//   Animation context of its own (private `CAContext`, as Xcode's previews
//   do) and says its id: OxIDE shows it with a `CALayerHost`, so every
//   frame the view draws is on screen, by the compositor, and nothing is
//   copied. Input still goes to the window: hit testing is by views.
// - or it renders it into a bitmap whenever something may have changed,
//   sending a frame only when its pixels did (headless snapshots).
//
// stdin, one JSON object a line:
//   {"cmd":"load","lib":"/x.dylib","index":0,"dark":true,"layers":true}
//   {"cmd":"show","index":1}   {"cmd":"dark","on":false}
//   {"cmd":"mouse","kind":"down|up|drag|move","x":1,"y":2,"button":0,"clicks":1}
//   {"cmd":"scroll","x":1,"y":2,"dx":0,"dy":-3}
//   {"cmd":"key","key":"Enter","text":"\r","mods":0}   {"cmd":"text","text":"é"}
//   {"cmd":"focus","on":true}   (OxIDE's canvas has the keyboard focus)
//   {"cmd":"picture"}   (its layer shown: draw a picture of it, for a phone)
// stdout: a JSON line, and for a frame its RGBA bytes right after:
//   {"event":"frame","w":264,"h":252,"scale":2,"staged":false,"bytes":266112}
//   (`staged`: the frame is the pane's room with the window in it, D-1067)
//   {"event":"picture",…}   (as a frame, for `picture`)
//   {"event":"layer","context":123456,"w":264,"h":252}   (points; again when it resizes)
// With its layer shown, the window is the pane's room (`"canvas":{"w","h"}`
// in `load`, then `{"cmd":"canvas","w":…,"h":…}`, D-348) and SwiftUI
// centres the view in it: a change of the view's size (a label, typed
// text) is laid out here, in the same commit as the change, with nothing
// for OxIDE to move.
//   {"event":"error","message":"…"}
// Points are the view's, origin at the top left.

import AppKit
import Foundation
import SwiftUI

final class Canvas: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
    /// The host is never the active app (its window is off screen, OxIDE
    /// has the user's focus), so AppKit wouldn't treat this window as key:
    /// text fields would take typing but show no caret. It says it is, so
    /// focus looks as in a real window (the canvas losing OxIDE's focus
    /// ends editing instead: `focus`).
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    // AppKit's own focus ring (D-350) also asks whether the window looks
    // key and active (private), and whether it's visible (it's off screen).
    @objc(hasKeyAppearance) var oxideHasKeyAppearance: Bool { true }
    @objc(_hasKeyAppearance) var oxideHasKeyAppearance2: Bool { true }
    @objc(_hasActiveAppearance) var oxideHasActiveAppearance: Bool { true }
    @objc(_hasActiveAppearanceIgnoringKeyFocus) var oxideHasActiveAppearance2: Bool { true }
    override var occlusionState: NSWindow.OcclusionState { .visible }
}

/// Likewise the app: AppKit draws focus rings only in an active one, and
/// only round controls in its key window (`keyWindow`, not the window's
/// own `isKeyWindow`: D-350). So it says it's active and the canvas is its
/// key and main window, and AppKit draws its own rings, off screen too.
final class HostApp: NSApplication {
    override var isActive: Bool { true }
    weak var canvas: NSWindow?
    override var keyWindow: NSWindow? { canvas ?? super.keyWindow }
    override var mainWindow: NSWindow? { canvas ?? super.mainWindow }
}

/// `NSHostingView`'s `sizingOptions` (generic over its root view, which
/// the host can't name), cleared through a protocol.
protocol NSHostingSizing { func sizing(intrinsic: Bool) }
extension NSHostingView: NSHostingSizing {
    func sizing(intrinsic: Bool) { sizingOptions = intrinsic ? [.intrinsicContentSize] : [] }
}

// MARK: The window round a macOS preview (D-353)

/// What's shown when the layer is (D-353): the pane's room, with a window
/// in the middle as Xcode's canvas has, made of AppKit's own parts (its
/// traffic lights, its title bar's font and height, a window's corner
/// radius and shadow), the preview inside it. The window is the view's
/// own size (its intrinsic size) within the room, or the size it was
/// dragged to by its corner. All laid out by constraints, so any change
/// lands in the same pass.
final class Stage: NSView {
    let chrome = WindowChrome()
    var width: NSLayoutConstraint!
    var height: NSLayoutConstraint!
    /// The size dragged to (`nil`: the view's own); told to the host.
    var onResize: ((CGSize?) -> Void)?

    static let titleBar: CGFloat = 32
    static let margin: CGFloat = 28

    init(content: NSView, title: String) {
        super.init(frame: .zero)
        wantsLayer = true
        chrome.translatesAutoresizingMaskIntoConstraints = false
        addSubview(chrome)
        chrome.setUp(content: content, title: title)
        // The resize corner, just outside the window's (D-355): it's the
        // canvas's, not part of what's built.
        let grip = chrome.grip
        grip.translatesAutoresizingMaskIntoConstraints = false
        addSubview(grip)
        grip.stage = self
        NSLayoutConstraint.activate([
            grip.trailingAnchor.constraint(equalTo: chrome.trailingAnchor, constant: ResizeGrip.out),
            grip.bottomAnchor.constraint(equalTo: chrome.bottomAnchor, constant: ResizeGrip.out),
            grip.widthAnchor.constraint(equalToConstant: ResizeGrip.side),
            grip.heightAnchor.constraint(equalToConstant: ResizeGrip.side),
        ])
        let m = Stage.margin
        width = chrome.widthAnchor.constraint(equalToConstant: 480)
        height = chrome.heightAnchor.constraint(equalToConstant: 360)
        width.priority = .init(950)
        height.priority = .init(950)
        // Without a size of its own (a view that fills what it gets):
        // a window's usual size.
        let fallbackW = chrome.widthAnchor.constraint(equalToConstant: 480)
        let fallbackH = chrome.heightAnchor.constraint(equalToConstant: 360)
        fallbackW.priority = .init(200)
        fallbackH.priority = .init(200)
        NSLayoutConstraint.activate([
            chrome.centerXAnchor.constraint(equalTo: centerXAnchor),
            chrome.centerYAnchor.constraint(equalTo: centerYAnchor),
            chrome.widthAnchor.constraint(lessThanOrEqualTo: widthAnchor, constant: -2 * m),
            chrome.heightAnchor.constraint(lessThanOrEqualTo: heightAnchor, constant: -2 * m),
            chrome.widthAnchor.constraint(greaterThanOrEqualToConstant: 160),
            chrome.heightAnchor.constraint(greaterThanOrEqualToConstant: Stage.titleBar + 40),
            fallbackW, fallbackH,
        ])
    }

    required init?(coder: NSCoder) { fatalError() }

    /// The window `size` (dragged to), or the view's own (`nil`).
    func setSize(_ size: CGSize?) {
        if let s = size {
            width.constant = s.width
            height.constant = s.height
        }
        width.isActive = size != nil
        height.isActive = size != nil
        needsLayout = true
    }
}

/// The window: its shadow outside, its rounded body inside.
final class WindowChrome: NSView {
    let body = NSView()
    let titleBar = NSView()
    let title = NSTextField(labelWithString: "")
    let grip = ResizeGrip()

    func setUp(content: NSView, title text: String) {
        wantsLayer = true
        layer?.shadowColor = NSColor.black.cgColor
        layer?.shadowOpacity = 0.45
        layer?.shadowRadius = 18
        layer?.shadowOffset = CGSize(width: 0, height: -10)
        body.wantsLayer = true
        body.layer?.cornerRadius = 16
        body.layer?.cornerCurve = .continuous
        body.layer?.masksToBounds = true
        body.layer?.borderWidth = 1
        for v in [body, titleBar, content] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
        }
        addSubview(body)
        body.addSubview(content)
        body.addSubview(titleBar)
        // The traffic lights: AppKit's own buttons, doing nothing here.
        var x: CGFloat = 9
        for kind in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
            guard let b = NSWindow.standardWindowButton(
                kind, for: [.titled, .closable, .miniaturizable, .resizable]) else { continue }
            b.target = nil
            b.action = nil
            b.frame.origin = NSPoint(x: x, y: (Stage.titleBar - b.frame.height) / 2)
            titleBar.addSubview(b)
            x += 20
        }
        title.stringValue = text
        title.font = NSFont.titleBarFont(ofSize: 0)
        title.textColor = .windowFrameTextColor
        title.alignment = .center
        title.lineBreakMode = .byTruncatingTail
        title.translatesAutoresizingMaskIntoConstraints = false
        titleBar.addSubview(title)
        let hug: (NSLayoutConstraint.Priority, NSLayoutConstraint.Priority) = (.init(600), .init(700))
        content.setContentHuggingPriority(hug.0, for: .horizontal)
        content.setContentHuggingPriority(hug.0, for: .vertical)
        content.setContentCompressionResistancePriority(hug.1, for: .horizontal)
        content.setContentCompressionResistancePriority(hug.1, for: .vertical)
        NSLayoutConstraint.activate([
            body.leadingAnchor.constraint(equalTo: leadingAnchor),
            body.trailingAnchor.constraint(equalTo: trailingAnchor),
            body.topAnchor.constraint(equalTo: topAnchor),
            body.bottomAnchor.constraint(equalTo: bottomAnchor),
            titleBar.leadingAnchor.constraint(equalTo: body.leadingAnchor),
            titleBar.trailingAnchor.constraint(equalTo: body.trailingAnchor),
            titleBar.topAnchor.constraint(equalTo: body.topAnchor),
            titleBar.heightAnchor.constraint(equalToConstant: Stage.titleBar),
            title.centerXAnchor.constraint(equalTo: titleBar.centerXAnchor),
            title.centerYAnchor.constraint(equalTo: titleBar.centerYAnchor),
            title.leadingAnchor.constraint(greaterThanOrEqualTo: titleBar.leadingAnchor, constant: 72),
            content.leadingAnchor.constraint(equalTo: body.leadingAnchor),
            content.trailingAnchor.constraint(equalTo: body.trailingAnchor),
            content.topAnchor.constraint(equalTo: titleBar.bottomAnchor),
            content.bottomAnchor.constraint(equalTo: body.bottomAnchor),
        ])
    }

    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        layer?.shadowPath = CGPath(
            roundedRect: bounds, cornerWidth: 16, cornerHeight: 16, transform: nil)
    }

    override func updateLayer() {
        super.updateLayer()
        body.layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
        body.layer?.borderColor = NSColor.separatorColor.cgColor
    }
    override var wantsUpdateLayer: Bool { true }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
        grip.needsDisplay = true
    }
}

/// The window's resize corner (D-353): a curve along its bottom right,
/// just outside it (D-355), dragged to size the window (the view lays
/// out in it), double-clicked to give it back the view's own size.
final class ResizeGrip: NSView {
    /// How far it reaches past the window's corner, and its side.
    static let out: CGFloat = 12
    static let side: CGFloat = 40
    /// The curve's distance outside the window's edge.
    static let gap: CGFloat = 6
    weak var stage: Stage?
    var start: (point: NSPoint, size: CGSize)? {
        didSet { if (start == nil) != (oldValue == nil) { ease() } }
    }
    /// The pointer over it (D-358).
    var hovered = false

    func setHovered(_ on: Bool) {
        if on != hovered {
            hovered = on
            ease()
        }
    }

    /// How lit it is, eased between states (D-365): 0 at rest, ½ hovered,
    /// 1 while dragged.
    var level: CGFloat = 0
    var easing: (from: CGFloat, at: Date)?
    var easeTimer: Timer?
    static let easeSecs = 0.15
    var target: CGFloat { start != nil ? 1 : hovered ? 0.5 : 0 }

    func ease() {
        easing = (level, Date())
        if easeTimer != nil { return }
        let t = Timer(timeInterval: 1.0 / 120.0, repeats: true) { [weak self] t in
            MainActor.assumeIsolated {
                guard let self, let (from, at) = self.easing else { t.invalidate(); return }
                let f = min(Date().timeIntervalSince(at) / ResizeGrip.easeSecs, 1)
                let e = 1 - pow(1 - f, 3)  // ease out
                self.level = from + (self.target - from) * e
                self.needsDisplay = true
                if f >= 1 {
                    self.easing = nil
                    self.easeTimer = nil
                    t.invalidate()
                }
            }
        }
        RunLoop.main.add(t, forMode: .common)
        easeTimer = t
    }

    override var isFlipped: Bool { true }
    // The host's window is never really active: every click is a "first"
    // one, which a view must accept (SwiftUI's do).
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// The window corner's centre, in this view (flipped).
    var corner: NSPoint {
        NSPoint(x: bounds.maxX - ResizeGrip.out - 16, y: bounds.maxY - ResizeGrip.out - 16)
    }

    /// Only near the curve, outside the window: a click inside the
    /// window's corner is the preview's.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let p = superview.map({ convert(point, from: $0) }) else { return nil }
        let c = corner
        let d = hypot(p.x - c.x, p.y - c.y)
        let outside = d > 16 && (p.x > c.x || p.y > c.y)
        return outside && d < 16 + ResizeGrip.gap + 10 && p.x > c.x - 4 && p.y > c.y - 4 ? self : nil
    }

    override func draw(_ dirtyRect: NSRect) {
        // Concentric with the window's corner (16 pt), `gap` outside it.
        let r: CGFloat = 16
        let c = corner
        let arc = NSBezierPath()
        arc.appendArc(
            withCenter: c, radius: r + ResizeGrip.gap, startAngle: 0, endAngle: 90, clockwise: false)
        // At rest, hovered, and while dragged (D-358, D-365): from
        // tertiary to secondary label grey (hovered halfway), a little
        // thicker as it's taken; no accent colour.
        arc.lineWidth = 3 + level
        arc.lineCapStyle = .round
        let rest = NSColor.tertiaryLabelColor.usingColorSpace(.sRGB) ?? .gray
        let lit = NSColor.secondaryLabelColor.usingColorSpace(.sRGB) ?? .gray
        (rest.blended(withFraction: level, of: lit) ?? lit).setStroke()
        arc.stroke()
    }

    override func mouseDown(with e: NSEvent) {
        guard let stage else { return }
        if e.clickCount == 2 {
            stage.setSize(nil)
            stage.onResize?(nil)
            start = nil
            return
        }
        start = (e.locationInWindow, stage.chrome.frame.size)
    }

    override func mouseDragged(with e: NSEvent) {
        guard let stage, let s = start else { return }
        // Centred: the corner follows the pointer when the size changes by
        // twice its move. (Window points: y grows upwards.)
        let dx = e.locationInWindow.x - s.point.x
        let dy = s.point.y - e.locationInWindow.y
        let m = Stage.margin
        let size = CGSize(
            width: min(max(s.size.width + 2 * dx, 160), stage.bounds.width - 2 * m),
            height: min(max(s.size.height + 2 * dy, Stage.titleBar + 40), stage.bounds.height - 2 * m))
        stage.setSize(size)
    }

    override func mouseUp(with e: NSEvent) {
        guard let stage, start != nil else { return }
        start = nil
        stage.onResize?(stage.chrome.frame.size)
    }
}

/// The preview view's parent when its layer is shown through the context
/// (D-349). AppKit puts a view's layer back in its parent's whenever it
/// rebuilds the window's layers (a text field starting to edit, each
/// keystroke in it): the context would be empty, a blank in the pane,
/// until taken back. This parent's backing layer refuses it instead, so
/// it stays in the context.
final class Holder: NSView {
    let refusing = Refusing()
    override func makeBackingLayer() -> CALayer { refusing }
}

/// A layer that won't take `kept` as a sublayer, however it's offered.
final class Refusing: CALayer {
    weak var kept: CALayer?
    override func addSublayer(_ l: CALayer) {
        if l !== kept { super.addSublayer(l) }
    }
    override func insertSublayer(_ l: CALayer, at i: UInt32) {
        if l !== kept { super.insertSublayer(l, at: i) }
    }
    override func insertSublayer(_ l: CALayer, below s: CALayer?) {
        if l !== kept { super.insertSublayer(l, below: s) }
    }
    override func insertSublayer(_ l: CALayer, above s: CALayer?) {
        if l !== kept { super.insertSublayer(l, above: s) }
    }
    override func replaceSublayer(_ old: CALayer, with new: CALayer) {
        if new === kept { old.removeFromSuperlayer() } else { super.replaceSublayer(old, with: new) }
    }
    override var sublayers: [CALayer]? {
        get { super.sublayers }
        set { super.sublayers = newValue?.filter { $0 !== kept } }
    }
}

typealias Entry = @convention(c) () -> UnsafeMutableRawPointer
typealias Count = @convention(c) () -> Int

@MainActor
final class Host {
    let window: Canvas
    var library: UnsafeMutableRawPointer?
    var view: NSView?
    var last: [UInt8] = []
    var burstUntil = Date.distantPast
    /// Quick renders after input (animations), until `burstUntil`.
    var burstTimer: Timer?
    /// A slow check while idle (a timer or a task in the view changing it).
    var idleTimer: Timer?
    let out = FileHandle.standardOutput
    /// The view's layer's context, when showing it that way, and the size
    /// last said.
    var context: NSObject?
    var said = (layer: nil as CALayer?, size: CGSize.zero)
    /// The pane's room, for the window when showing the layer.
    var canvas: CGSize?
    /// Showing the layer: the room with the window in it (D-353), the
    /// previews' titles, and the window's size if it was dragged to one.
    var stage: Stage?
    var titles: [String] = []
    var windowSize: CGSize?
    /// The preview shown (its index among the file's).
    var index = 0

    init() {
        window = Canvas(
            contentRect: NSRect(x: -30000, y: -30000, width: 400, height: 300),
            styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.orderFrontRegardless()
        idleTimer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { _ in
            MainActor.assumeIsolated { self.render() }
        }
    }

    func send(_ json: [String: Any], _ bytes: Data? = nil) {
        guard var line = try? JSONSerialization.data(withJSONObject: json) else { return }
        line.append(0x0a)
        out.write(line)
        if let b = bytes { out.write(b) }
    }

    func fail(_ message: String) {
        send(["event": "error", "message": message])
    }

    func setCanvas(_ c: Any?) {
        guard let c = c as? [String: Any], let w = c["w"] as? Double, let h = c["h"] as? Double,
              w >= 1, h >= 1 else { return }
        canvas = CGSize(width: min(w.rounded(), 4000), height: min(h.rounded(), 4000))
        guard let v = view else { return }
        guard let ctx = context else {
            // Frames: the window in its room from now on (D-1067), or the
            // room's new size.
            if stage == nil { show(index); return }
            fit()
            stage?.layoutSubtreeIfNeeded()
            last = []
            burst()
            render()
            return
        }
        fit()
        v.layoutSubtreeIfNeeded()
        share(v, ctx)
    }

    func load(_ lib: String, _ index: Int, _ dark: Bool, layers: Bool) {
        // Loaded again (a new build, D-357): the same context and window.
        if context == nil, layers, let c = NSClassFromString("CAContext") as? NSObject.Type {
            let make = NSSelectorFromString("remoteContextWithOptions:")
            if c.responds(to: make) {
                context = c.perform(make, with: [:] as NSDictionary)?.takeUnretainedValue() as? NSObject
                if context != nil { keepLayer() }
            }
        }
        guard let h = dlopen(lib, RTLD_NOW | RTLD_LOCAL) else {
            fail("Can't load the preview: " + String(cString: dlerror()))
            return
        }
        library = h
        setDark(dark)
        show(index)
    }

    func show(_ index: Int) {
        guard let h = library, let sym = dlsym(h, "oxide_preview_\(index)") else {
            fail("No preview \(index + 1) in this file")
            return
        }
        self.index = index
        let entry = unsafeBitCast(sym, to: Entry.self)
        let v = Unmanaged<NSView>.fromOpaque(entry()).takeRetainedValue()
        v.wantsLayer = true
        // A Mac's preview is in a window in the pane's room (D-353): shown
        // as its layer, or in frames of the whole room once the room is
        // known (D-1067), so a headless snapshot shows it as you do.
        let staged = context != nil || canvas != nil
        // In the window round it, the view says its own size; the host's
        // window mustn't follow it (`NSHostingView` makes it by default).
        if staged, let hosting = v as? NSHostingSizing { hosting.sizing(intrinsic: true) }
        view = v
        stage = nil
        if staged {
            // Showing the layer, a parent that keeps it in the context;
            // in frames, any view (they're drawn from the views).
            let holder: NSView = context != nil ? Holder() : NSView()
            holder.wantsLayer = true
            let title = index < titles.count ? titles[index] : "Preview"
            let stage = Stage(content: v, title: title)
            stage.setSize(windowSize)
            stage.onResize = { [weak self] size in
                self?.windowSize = size
                var event: [String: Any] = ["event": "window"]
                if let s = size { event["w"] = Double(s.width); event["h"] = Double(s.height) }
                self?.send(event)
            }
            stage.frame = holder.bounds
            stage.autoresizingMask = [.width, .height]
            holder.addSubview(stage)
            window.contentView = holder
            (holder as? Holder)?.refusing.kept = stage.layer
            self.stage = stage
        } else {
            window.contentView = v
        }
        fit()
        last = []
        burst()
        render()
    }

    /// The window as big as the view wants (within reason); showing the
    /// layer, as the pane's room (the view centred in it).
    func fit() {
        guard let v = view else { return }
        if stage != nil, let room = canvas {
            if window.frame.size != room { window.setContentSize(room) }
            stage?.layoutSubtreeIfNeeded()
            return
        }
        var size = v.fittingSize
        if !(size.width.isFinite && size.height.isFinite) || size.width < 1 || size.height < 1 {
            size = NSSize(width: 400, height: 300)
        }
        size.width = min(max(size.width.rounded(.up), 20), 2400)
        size.height = min(max(size.height.rounded(.up), 20), 2400)
        if window.frame.size != size {
            window.setContentSize(size)
        }
        v.layoutSubtreeIfNeeded()
    }

    func setDark(_ dark: Bool) {
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        last = []
        burst()
    }

    func burst() {
        if context != nil { return }  // The compositor shows every frame.
        burstUntil = Date().addingTimeInterval(0.6)
        if burstTimer != nil { return }
        burstTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 60.0, repeats: true) { t in
            MainActor.assumeIsolated {
                self.render()
                if Date() >= self.burstUntil {
                    t.invalidate()
                    self.burstTimer = nil
                }
            }
        }
    }

    func render() {
        guard let v = view else { return }
        if let c = context {
            // Nothing to draw: the layer is shown as it changes. Just
            // make sure it's still the context's (cheap).
            if canvas == nil { fit() }
            share(v, c)
            return
        }
        fit()
        // In its window (D-1067): the whole room, the window's shadow and
        // resize corner with it.
        let shown = stage != nil ? (window.contentView ?? v) : v
        guard let (w, h, bytes) = draw(shown), bytes != last else { return }
        last = bytes
        let scale = Double(w) / Double(shown.bounds.width)
        send(["event": "frame", "w": w, "h": h, "scale": scale, "staged": stage != nil,
              "bytes": bytes.count], Data(bytes))
    }

    /// A picture of what shows as a layer (for a phone), once a change just
    /// made has been drawn. The layer stays the system's.
    func picture() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
            MainActor.assumeIsolated {
                guard let v = self.stage ?? self.view, let (w, h, bytes) = self.draw(v) else { return }
                self.send(["event": "picture", "w": w, "h": h, "bytes": bytes.count], Data(bytes))
            }
        }
    }

    /// `shown` drawn into a bitmap: its size in pixels and RGBA bytes.
    func draw(_ shown: NSView) -> (Int, Int, [UInt8])? {
        let bounds = shown.bounds
        guard bounds.width >= 1, bounds.height >= 1,
              let rep = shown.bitmapImageRepForCachingDisplay(in: bounds) else { return nil }
        shown.cacheDisplay(in: bounds, to: rep)
        drawFocusRing(in: shown, rep: rep)
        guard let cg = rep.cgImage else { return nil }
        let w = cg.width, h = cg.height
        var bytes = [UInt8](repeating: 0, count: w * h * 4)
        let drawn = bytes.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(
                data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8,
                bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        }
        return drawn ? (w, h, bytes) : nil
    }

    /// Should the layer leave the context anyway (the view's layer replaced),
    /// it's checked on every pass of the run loop, before Core Animation
    /// commits (order 2000000), and after each event, and put back.
    /// The layer taken back at once (after an event, which may have made
    /// AppKit rebuild the window's layers), before anything commits.
    func reclaim() {
        if let v = view, let c = context {
            share(v, c)
            adoptFocusRing(v)
        }
    }

    func keepLayer() {
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 1_999_999
        ) { _, _ in
            MainActor.assumeIsolated {
                guard let v = self.view, let c = self.context else { return }
                self.share(v, c)
                self.adoptFocusRing(v)
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    /// AppKit's focus ring (D-350): it draws it as a layer of its own,
    /// `NSAutomaticFocusRing`, in the window's root layer, which isn't in
    /// the context. So that layer is moved into ours, in a layer that
    /// flips as the root does (AppKit keeps placing it in the root's
    /// coordinates, which match the view's: the view fills the window).
    /// Moved, not copied: AppKit still draws, animates and removes it.
    var ringHost: CALayer?
    func adoptFocusRing(_ v: NSView) {
        guard let root = window.contentView?.superview?.layer, let shown = (stage ?? v).layer
        else { return }
        let rings = (root.sublayers ?? []).filter { $0.name == "NSAutomaticFocusRing" }
        let host: CALayer
        if let h = ringHost {
            host = h
        } else {
            if rings.isEmpty { return }
            host = CALayer()
            host.name = "OxIDEFocusRingHost"
            host.actions = ["position": NSNull(), "bounds": NSNull(), "sublayers": NSNull()]
            host.zPosition = 10_000
            ringHost = host
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if host.superlayer !== shown { shown.addSublayer(host) }
        host.frame = shown.bounds
        host.isGeometryFlipped = false
        host.isGeometryFlipped = host.contentsAreFlipped() != root.contentsAreFlipped()
        CATransaction.commit()
        for r in rings { host.addSublayer(r) }
    }

    /// The view's layer in the context (again if AppKit took it back), and
    /// its size said when it changes.
    func share(_ v: NSView, _ c: NSObject) {
        guard let layer = (stage ?? v).layer else { return }
        if let h = window.contentView as? Holder { h.refusing.kept = layer }
        if (c.value(forKey: "layer") as? CALayer) !== layer || layer.superlayer != nil {
            c.setValue(layer, forKey: "layer")
        }
        let size = (stage ?? v).bounds.size
        guard said.layer !== layer || said.size != size,
              let id = c.value(forKey: "contextId") as? NSNumber else { return }
        said = (layer, size)
        send(["event": "layer", "context": id.uint32Value, "w": Double(size.width),
              "h": Double(size.height)])
    }

    /// In frames (headless), the focused control's ring drawn in: AppKit's
    /// own is in the control's SwiftUI-drawn layers, which `cacheDisplay`
    /// leaves out. (Showing the layer, AppKit's own shows: D-350.)
    func drawFocusRing(in v: NSView, rep: NSBitmapImageRep) {
        guard var (r, radius) = focusRing(in: v), let ctx = NSGraphicsContext(bitmapImageRep: rep)
        else { return }
        // The bitmap's origin is at the bottom.
        if v.isFlipped { r.origin.y = v.bounds.height - r.maxY }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = ctx
        let ring = NSBezierPath(roundedRect: r, xRadius: radius, yRadius: radius)
        ring.lineWidth = 3.5
        NSColor.keyboardFocusIndicatorColor.setStroke()
        ring.stroke()
        NSGraphicsContext.restoreGraphicsState()
    }

    /// Where the focused control's ring goes (the middle of its 3.5 pt
    /// stroke, in `v`'s coordinates) and its corner radius; `nil` if none
    /// wants one.
    func focusRing(in v: NSView) -> (NSRect, CGFloat)? {
        var focused = window.firstResponder as? NSView
        if let editor = focused as? NSTextView, editor.isFieldEditor {
            focused = editor.delegate as? NSView ?? focused
        }
        guard let control = focused, control !== v, control.window === window,
              control.focusRingType != .none, !(control is NSTextView), !control.isHiddenOrHasHiddenAncestor
        else { return nil }
        let r = control.convert(control.focusRingMaskBounds, to: v)
        guard r.width > 0, r.height > 0 else { return nil }
        let radius = max(control.layer?.cornerRadius ?? 0, 5)
        return (r.insetBy(dx: -1.75, dy: -1.75), radius + 1.75)
    }


    /// A point in the view (top-left origin) in the window (bottom-left).
    func point(_ c: [String: Any]) -> NSPoint {
        let x = (c["x"] as? Double) ?? 0, y = (c["y"] as? Double) ?? 0
        return NSPoint(x: x, y: Double(window.contentView?.bounds.height ?? 0) - y)
    }

    func flags(_ mods: Int) -> NSEvent.ModifierFlags {
        var f: NSEvent.ModifierFlags = []
        if mods & 1 != 0 { f.insert(.shift) }
        if mods & 2 != 0 { f.insert(.control) }
        if mods & 4 != 0 { f.insert(.option) }
        if mods & 8 != 0 { f.insert(.command) }
        return f
    }

    func mouse(_ c: [String: Any]) {
        let kind = c["kind"] as? String ?? ""
        // The resize corner's hover (D-358): our moves are synthetic, which
        // tracking areas don't see.
        if let grip = stage?.chrome.grip, let stage {
            let over = kind != "exit"
                && grip.hitTest(stage.convert(point(c), from: nil)) != nil
            grip.setHovered(over)
        }
        if kind == "exit" { return }
        let right = (c["button"] as? Int ?? 0) == 1
        let type: NSEvent.EventType
        switch kind {
        case "down": type = right ? .rightMouseDown : .leftMouseDown
        case "up": type = right ? .rightMouseUp : .leftMouseUp
        case "drag": type = .leftMouseDragged
        default: type = .mouseMoved
        }
        if let e = NSEvent.mouseEvent(
            with: type, location: point(c), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0,
            clickCount: (c["clicks"] as? Int) ?? 1, pressure: kind == "up" ? 0 : 1)
        {
            if kind == "down" { window.makeKey() }
            window.sendEvent(e)
            reclaim()
        }
        burst()
        render()
    }

    func scroll(_ c: [String: Any]) {
        let dx = (c["dx"] as? Double) ?? 0, dy = (c["dy"] as? Double) ?? 0
        guard let cg = CGEvent(
            scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2,
            wheel1: Int32(-dy.rounded()), wheel2: Int32(-dx.rounded()), wheel3: 0) else { return }
        let p = window.convertPoint(toScreen: point(c))
        let top = NSScreen.screens.first?.frame.maxY ?? 0
        cg.location = CGPoint(x: p.x, y: top - p.y)
        if let e = NSEvent(cgEvent: cg) { window.sendEvent(e) }
        reclaim()
        burst()
        render()
    }

    static let codes: [String: UInt16] = [
        "Enter": 36, "Tab": 48, "Space": 49, "Backspace": 51, "Escape": 53,
        "Delete": 117, "Home": 115, "End": 119, "PageUp": 116, "PageDown": 121,
        "ArrowLeft": 123, "ArrowRight": 124, "ArrowDown": 125, "ArrowUp": 126,
    ]
    static let specials: [String: Int] = [
        "Enter": 0x0d, "Tab": 0x09, "Space": 0x20, "Backspace": 0x7f, "Escape": 0x1b,
        "Delete": NSDeleteFunctionKey, "Home": NSHomeFunctionKey, "End": NSEndFunctionKey,
        "PageUp": NSPageUpFunctionKey, "PageDown": NSPageDownFunctionKey,
        "ArrowLeft": NSLeftArrowFunctionKey, "ArrowRight": NSRightArrowFunctionKey,
        "ArrowDown": NSDownArrowFunctionKey, "ArrowUp": NSUpArrowFunctionKey,
    ]

    func key(_ c: [String: Any]) {
        let name = c["key"] as? String ?? ""
        let chars = (c["text"] as? String)
            ?? Host.specials[name].flatMap { UnicodeScalar($0).map { String(Character($0)) } }
            ?? name
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            if let e = NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: flags(c["mods"] as? Int ?? 0),
                timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: chars,
                charactersIgnoringModifiers: chars, isARepeat: false,
                keyCode: Host.codes[name] ?? 0)
            {
                window.sendEvent(e)
                reclaim()
            }
        }
        burst()
        render()
    }

    func text(_ c: [String: Any]) {
        if let t = c["text"] as? String, let r = window.firstResponder as? NSTextInputClient {
            r.insertText(t, replacementRange: NSRange(location: NSNotFound, length: 0))
        }
        reclaim()
        burst()
        render()
    }

    func handle(_ c: [String: Any]) {
        switch c["cmd"] as? String {
        case "load":
            setCanvas(c["canvas"])
            titles = c["titles"] as? [String] ?? []
            if let w = c["window"] as? [String: Any], let ww = w["w"] as? Double, let hh = w["h"] as? Double {
                windowSize = CGSize(width: ww, height: hh)
            }
            load(c["lib"] as? String ?? "", c["index"] as? Int ?? 0, c["dark"] as? Bool ?? true,
                 layers: c["layers"] as? Bool ?? false)
        case "show": show(c["index"] as? Int ?? 0)
        case "canvas": setCanvas(c)
        case "dark": setDark(c["on"] as? Bool ?? true); render()
        case "focus":
            // Out of OxIDE's focus: nothing in the preview has it either.
            if !(c["on"] as? Bool ?? true) {
                window.makeFirstResponder(nil)
                burst()
                render()
            }
        case "picture": picture()
        case "mouse": mouse(c)
        case "scroll": scroll(c)
        case "key": key(c)
        case "text": text(c)
        default: break
        }
    }
}

@main
struct Main {
    static func main() {
        MainActor.assumeIsolated {
            let app = HostApp.shared
            // No Dock icon, no menu bar, never active.
            app.setActivationPolicy(.prohibited)
            let host = Host()
            (app as? HostApp)?.canvas = host.window
            // Commands come on a thread of their own, run on the main one.
            Thread.detachNewThread {
                while let line = readLine() {
                    guard let data = line.data(using: .utf8),
                          let c = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
                    else { continue }
                    DispatchQueue.main.async { MainActor.assumeIsolated { host.handle(c) } }
                }
                // OxIDE went away.
                exit(0)
            }
            app.run()
        }
    }
}
