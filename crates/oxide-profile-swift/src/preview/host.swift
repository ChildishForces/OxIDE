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
// stdout: a JSON line, and for a frame its RGBA bytes right after:
//   {"event":"frame","w":264,"h":252,"scale":2,"bytes":266112}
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
protocol NSHostingSizing { func noSizing() }
extension NSHostingView: NSHostingSizing {
    func noSizing() { sizingOptions = [] }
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
        guard let v = view, let ctx = context else { return }
        fit()
        v.layoutSubtreeIfNeeded()
        share(v, ctx)
    }

    func load(_ lib: String, _ index: Int, _ dark: Bool, layers: Bool) {
        if layers, let c = NSClassFromString("CAContext") as? NSObject.Type {
            let make = NSSelectorFromString("remoteContextWithOptions:")
            if c.responds(to: make) {
                context = c.perform(make, with: [:] as NSDictionary)?.takeUnretainedValue() as? NSObject
            }
        }
        if context != nil { keepLayer() }
        guard let h = dlopen(lib, RTLD_NOW) else {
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
        let entry = unsafeBitCast(sym, to: Entry.self)
        let v = Unmanaged<NSView>.fromOpaque(entry()).takeRetainedValue()
        v.wantsLayer = true
        // Laid out in the pane's room, the window mustn't follow the
        // view's size (`NSHostingView` makes it by default).
        if context != nil, let hosting = v as? NSHostingSizing { hosting.noSizing() }
        view = v
        if context != nil {
            let holder = Holder()
            holder.wantsLayer = true
            v.frame = holder.bounds
            v.autoresizingMask = [.width, .height]
            holder.addSubview(v)
            window.contentView = holder
            holder.refusing.kept = v.layer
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
        if context != nil, let room = canvas {
            if window.frame.size != room { window.setContentSize(room) }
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
        let bounds = v.bounds
        guard bounds.width >= 1, bounds.height >= 1,
              let rep = v.bitmapImageRepForCachingDisplay(in: bounds) else { return }
        v.cacheDisplay(in: bounds, to: rep)
        drawFocusRing(in: v, rep: rep)
        guard let cg = rep.cgImage else { return }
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
        guard drawn, bytes != last else { return }
        last = bytes
        let scale = Double(w) / Double(bounds.width)
        send(["event": "frame", "w": w, "h": h, "scale": scale, "bytes": bytes.count], Data(bytes))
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
        guard let root = window.contentView?.superview?.layer, let shown = v.layer else { return }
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
        guard let layer = v.layer else { return }
        if let h = window.contentView as? Holder { h.refusing.kept = layer }
        if (c.value(forKey: "layer") as? CALayer) !== layer || layer.superlayer != nil {
            c.setValue(layer, forKey: "layer")
        }
        let size = v.bounds.size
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
