// OxIDE's bridge to a preview on the iOS Simulator (D-343). The Swift
// profile starts it in place of the macOS preview host, and talks to it
// the same way (host.swift's protocol on standard input and output).
//
//   oxide-sim-bridge <udid> <host.app> <bundle id>
//
// It boots the device (headless: Simulator.app isn't opened), installs and
// launches the iOS host app (host_ios.swift) with the port it listens on,
// then:
// - passes `load`, `show` and `dark` to the app, and the app's frames and
//   errors back out unchanged;
// - or, asked for layers (`"layers":true`, D-347), shows the device's own
//   screen: its framebuffer (an IOSurface SimulatorKit hands out once the
//   screen is powered on, updated in place) as the contents of a layer in
//   a Core Animation context of its own, whose id it says
//   (`{"event":"layer",…}`) for OxIDE to show with a `CALayerHost`. Every
//   frame the device draws then shows, and the app sends no frames;
// - asked for a `picture` while it shows the device's screen, copies the
//   framebuffer as it is (`{"event":"picture",…}`, then its RGBA bytes);
// - sends `mouse` and `scroll` to the device's screen as touches, and
//   `key`/`text` as keyboard events, through SimulatorKit's HID client.
//   These are Apple's private frameworks, found at run time: if they
//   can't be, the preview shows but doesn't take input, and says so once.

import AppKit
import CoreImage
import Foundation
import IOSurface

let args = CommandLine.arguments
guard args.count == 4 else {
    FileHandle.standardError.write("usage: oxide-sim-bridge <udid> <app> <bundle id>\n".data(using: .utf8)!)
    exit(2)
}
let (udid, appPath, bundleID) = (args[1], args[2], args[3])
let out = FileHandle.standardOutput
let lock = NSLock()

func emit(_ json: [String: Any], _ bytes: Data? = nil) {
    guard var line = try? JSONSerialization.data(withJSONObject: json) else { return }
    line.append(0x0a)
    lock.lock()
    out.write(line)
    if let b = bytes { out.write(b) }
    lock.unlock()
}

func fail(_ message: String) -> Never {
    emit(["event": "error", "message": message])
    // Wait for OxIDE to stop it, so the message stays the last word.
    while readLine() != nil {}
    exit(1)
}

/// Run `xcrun simctl …`; its status and what it said.
@discardableResult
func simctl(_ a: [String], env: [String: String] = [:]) -> (Int32, String) {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/xcrun")
    p.arguments = ["simctl"] + a
    var e = ProcessInfo.processInfo.environment
    for (k, v) in env { e[k] = v }
    p.environment = e
    let pipe = Pipe()
    p.standardOutput = pipe
    p.standardError = pipe
    do { try p.run() } catch { return (-1, "\(error)") }
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    p.waitUntilExit()
    return (p.terminationStatus, String(decoding: data, as: UTF8.self))
}

// MARK: The device's HID (private SimulatorKit)

typealias MouseMessage = @convention(c) (
    UnsafePointer<CGPoint>, UnsafePointer<CGPoint>?, UInt32, UInt, CGSize, UInt
) -> UnsafeMutableRawPointer?
typealias KeyMessage = @convention(c) (NSEvent) -> UnsafeMutableRawPointer?

/// The touch screen's HID target.
let touchTarget: UInt32 = 0x32

final class HID {
    let client: NSObject
    let mouse: MouseMessage
    let key: KeyMessage?
    let send: Selector = NSSelectorFromString("sendWithMessage:freeWhenDone:completionQueue:completion:")

    init?(udid: String) {
        guard let developer = developerDir(),
              dlopen("/Library/Developer/PrivateFrameworks/CoreSimulator.framework/CoreSimulator", RTLD_NOW) != nil,
              let kit = dlopen(developer + "/../SharedFrameworks/SimulatorKit.framework/SimulatorKit", RTLD_NOW),
              let mouseSym = dlsym(kit, "IndigoHIDMessageForMouseNSEvent"),
              let contextClass = NSClassFromString("SimServiceContext") as? NSObject.Type,
              let clientClass = NSClassFromString("SimulatorKit.SimDeviceLegacyHIDClient") as? NSObject.Type
        else { return nil }
        mouse = unsafeBitCast(mouseSym, to: MouseMessage.self)
        key = dlsym(kit, "IndigoHIDMessageForKeyboardNSEvent").map { unsafeBitCast($0, to: KeyMessage.self) }
        _ = contextClass
        guard let device = simDevice(udid) else { return nil }
        // -initWithDevice:error:
        let initSel = NSSelectorFromString("initWithDevice:error:")
        typealias Init = @convention(c) (AnyObject, Selector, AnyObject, UnsafeMutablePointer<NSError?>?) -> AnyObject?
        guard let imp = class_getMethodImplementation(clientClass, initSel) else { return nil }
        let make = unsafeBitCast(imp, to: Init.self)
        var error: NSError?
        guard let client = make(clientClass.perform(NSSelectorFromString("alloc")).takeUnretainedValue(),
                                initSel, device, &error) as? NSObject
        else { return nil }
        self.client = client
    }

    func post(_ message: UnsafeMutableRawPointer?) {
        guard let message else { return }
        typealias Send = @convention(c) (AnyObject, Selector, UnsafeMutableRawPointer, Bool, AnyObject?, AnyObject?) -> Void
        guard let imp = class_getMethodImplementation(type(of: client), send) else { return }
        unsafeBitCast(imp, to: Send.self)(client, send, message, true, nil, nil)
    }

    /// A touch at `p`, as a fraction of the screen (0…1 each way).
    func touch(_ type: NSEvent.EventType, _ p: CGPoint) {
        var point = p
        post(mouse(&point, nil, touchTarget, type.rawValue, CGSize(width: 1, height: 1), 0))
    }

    func keys(_ chars: String, code: UInt16, flags: NSEvent.ModifierFlags) {
        guard let key else { return }
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            if let e = NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0,
                context: nil, characters: chars, charactersIgnoringModifiers: chars,
                isARepeat: false, keyCode: code)
            {
                post(key(e))
            }
        }
    }
}

/// The device's `SimDevice` (CoreSimulator, loaded by `HID`): its service
/// context → its default device set → the device.
func simDevice(_ udid: String) -> NSObject? {
    guard let developer = developerDir(),
          let contextClass = NSClassFromString("SimServiceContext") as? NSObject.Type
    else { return nil }
    let shared = NSSelectorFromString("sharedServiceContextForDeveloperDir:error:")
    guard contextClass.responds(to: shared),
          let context = contextClass.perform(shared, with: developer, with: nil)?
            .takeUnretainedValue() as? NSObject,
          let set = context.perform(NSSelectorFromString("defaultDeviceSetWithError:"), with: nil)?
            .takeUnretainedValue() as? NSObject,
          let byID = set.value(forKey: "devicesByUDID") as? [AnyHashable: NSObject],
          let uuid = UUID(uuidString: udid)
    else { return nil }
    return byID[uuid as NSUUID] ?? byID[uuid]
}

// MARK: The device's screen (private SimulatorKit, D-347)

/// The device's main screen shown in a layer of a Core Animation context
/// of our own. SimulatorKit's `SimScreen`s (one per display the device
/// has: its own, CarPlay, external ones) give their framebuffer once
/// powered on (`setPowerState:`; a headless device's are off), and call
/// back for each frame drawn into it. The main one is the one the
/// device's type says its screen is.
final class Screen {
    let context: NSObject
    let layer = CALayer()
    let id: UInt32
    /// Its size in points, once its framebuffer came.
    var size: CGSize?
    var screens: [NSObject] = []
    var main: Int?
    let queue = DispatchQueue(label: "oxide.screen")
    let ready = DispatchSemaphore(value: 0)
    let pixels: CGSize
    let scale: CGFloat

    init?(device: NSObject) {
        guard let contextClass = NSClassFromString("CAContext") as? NSObject.Type,
              contextClass.responds(to: NSSelectorFromString("remoteContextWithOptions:")),
              let c = contextClass.perform(
                NSSelectorFromString("remoteContextWithOptions:"), with: [:] as NSDictionary)?
                .takeUnretainedValue() as? NSObject,
              let id = (c.value(forKey: "contextId") as? NSNumber)?.uint32Value,
              let io = device.value(forKey: "io") as? NSObject,
              let ports = io.value(forKey: "ioPorts") as? [NSObject]
        else { return nil }
        let type = device.value(forKey: "deviceType") as? NSObject
        scale = CGFloat((type?.value(forKey: "mainScreenScale") as? NSNumber)?.doubleValue ?? 3)
        pixels = (type?.value(forKey: "mainScreenSize") as? NSValue)?.sizeValue ?? .zero
        context = c
        self.id = id
        layer.actions = ["contents": NSNull(), "bounds": NSNull(), "position": NSNull()]
        layer.anchorPoint = .zero
        layer.contentsScale = scale
        c.setValue(layer, forKey: "layer")
        screens = ports.compactMap {
            $0.perform(NSSelectorFromString("descriptor"))?.takeUnretainedValue() as? NSObject
        }.filter {
            $0.responds(to: NSSelectorFromString("registerScreenCallbacksWithUUID:callbackQueue:frameCallback:surfacesChangedCallback:propertiesChangedCallback:"))
                && $0.responds(to: NSSelectorFromString("setPowerState:completionQueue:completionHandler:"))
        }
        if screens.isEmpty { return nil }
        typealias Register = @convention(c) (
            AnyObject, Selector, NSUUID, DispatchQueue, AnyObject, AnyObject, AnyObject) -> Void
        typealias Power = @convention(c) (AnyObject, Selector, Int32, DispatchQueue, AnyObject) -> Void
        let register = NSSelectorFromString(
            "registerScreenCallbacksWithUUID:callbackQueue:frameCallback:surfacesChangedCallback:propertiesChangedCallback:")
        let power = NSSelectorFromString("setPowerState:completionQueue:completionHandler:")
        for (i, screen) in screens.enumerated() {
            let frame: @convention(block) () -> Void = { [weak self] in self?.drew(i) }
            let surfaces: @convention(block) (AnyObject?, AnyObject?) -> Void = { [weak self] s, _ in
                self?.surface(i, s as? IOSurface)
            }
            let properties: @convention(block) (AnyObject?) -> Void = { _ in }
            guard let r = class_getMethodImplementation(object_getClass(screen), register),
                  let p = class_getMethodImplementation(object_getClass(screen), power)
            else { continue }
            unsafeBitCast(r, to: Register.self)(
                screen, register, NSUUID(), queue, frame as AnyObject, surfaces as AnyObject,
                properties as AnyObject)
            _ = p
            setPower(screen, on: true)
        }
    }

    /// A display on or off (D-358: only the main one stays on, and none
    /// once the preview's gone; the device stays booted).
    func setPower(_ screen: NSObject, on: Bool) {
        typealias Power = @convention(c) (AnyObject, Selector, Int32, DispatchQueue, AnyObject) -> Void
        let power = NSSelectorFromString("setPowerState:completionQueue:completionHandler:")
        guard let p = class_getMethodImplementation(object_getClass(screen), power) else { return }
        let done: @convention(block) (AnyObject?) -> Void = { _ in }
        unsafeBitCast(p, to: Power.self)(screen, power, on ? 1 : 0, queue, done as AnyObject)
    }

    func powerOff() {
        for s in screens { setPower(s, on: false) }
    }

    /// Wait (up to `seconds`) for the main screen's framebuffer.
    func wait(_ seconds: Double) -> Bool {
        ready.wait(timeout: .now() + seconds) == .success
    }

    func surface(_ i: Int, _ s: IOSurface?) {
        guard let s else { return }
        let size = CGSize(width: s.width, height: s.height)
        // The device's own screen: its type's size (else the first portrait one).
        let mine = pixels == .zero ? size.height > size.width : size == pixels
        guard mine, main == nil || main == i else { return }
        let first = main == nil
        main = i
        // The others (CarPlay, external displays) needn't render.
        if first {
            for (j, other) in screens.enumerated() where j != i { setPower(other, on: false) }
        }
        CATransaction.begin()
        layer.contents = s
        layer.bounds = CGRect(x: 0, y: 0, width: size.width / scale, height: size.height / scale)
        CATransaction.commit()
        CATransaction.flush()
        self.size = layer.bounds.size
        if first { ready.signal() }
    }

    /// The framebuffer as it is now: its size in pixels and RGBA bytes.
    func picture() -> (Int, Int, Data)? {
        guard let s = layer.contents as? IOSurface, let srgb = CGColorSpace(name: CGColorSpace.sRGB)
        else { return nil }
        let image = CIImage(ioSurface: unsafeBitCast(s, to: IOSurfaceRef.self))
        var bytes = Data(count: s.width * s.height * 4)
        bytes.withUnsafeMutableBytes { buf in
            guard let base = buf.baseAddress else { return }
            CIContext().render(
                image, toBitmap: base, rowBytes: s.width * 4, bounds: image.extent,
                format: .RGBA8, colorSpace: srgb)
        }
        return (s.width, s.height, bytes)
    }

    func drew(_ i: Int) {
        guard i == main else { return }
        // The framebuffer changed in place: the layer shows it again.
        CATransaction.begin()
        layer.perform(NSSelectorFromString("setContentsChanged"))
        CATransaction.commit()
        CATransaction.flush()
    }
}

func developerDir() -> String? {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/xcode-select")
    p.arguments = ["-p"]
    let pipe = Pipe()
    p.standardOutput = pipe
    guard (try? p.run()) != nil else { return nil }
    let s = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    p.waitUntilExit()
    let dir = s.trimmingCharacters(in: .whitespacesAndNewlines)
    return dir.isEmpty ? nil : dir
}

// MARK: Starting the app

// A port of our own for the app to call.
let listener = socket(AF_INET, SOCK_STREAM, 0)
var addr = sockaddr_in()
addr.sin_family = sa_family_t(AF_INET)
addr.sin_addr.s_addr = inet_addr("127.0.0.1")
addr.sin_port = 0
var len = socklen_t(MemoryLayout<sockaddr_in>.size)
_ = withUnsafeMutablePointer(to: &addr) {
    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { p -> Int32 in
        bind(listener, p, len)
        listen(listener, 1)
        return getsockname(listener, p, &len)
    }
}
let port = UInt16(bigEndian: addr.sin_port)

/// A stage of starting (D-355), for the pane's progress line.
func stage(_ message: String) { emit(["event": "progress", "message": message]) }

// Booted headless (already booted is fine), the app installed and started.
stage("Starting the simulator")
let boot = simctl(["boot", udid])
if boot.0 != 0 && !boot.1.contains("current state: Booted") {
    fail("Can't start the simulator: " + (boot.1.split(separator: "\n").last.map(String.init) ?? ""))
}
// Installed already (this very app: its executable the same), it isn't
// again (D-357).
func installed() -> Bool {
    let (status, out) = simctl(["get_app_container", udid, bundleID, "app"])
    let path = out.trimmingCharacters(in: .whitespacesAndNewlines)
    guard status == 0, !path.isEmpty else { return false }
    let exe = "OxidePreviewHost"
    return FileManager.default.contentsEqual(
        atPath: path + "/" + exe, andPath: appPath + "/" + exe)
}
stage("Installing the preview app")
let install = installed() ? (0, "") : simctl(["install", udid, appPath])
if install.0 != 0 {
    fail("Can't install the preview app: " + (install.1.split(separator: "\n").last.map(String.init) ?? ""))
}
stage("Launching the preview app")
let started = simctl(
    ["launch", "--terminate-running-process", udid, bundleID],
    env: ["SIMCTL_CHILD_OXIDE_PORT": String(port)])
if started.0 != 0 {
    fail("Can't start the preview app: " + (started.1.split(separator: "\n").last.map(String.init) ?? ""))
}
// The app calls back within 30 s.
var waitFor = pollfd(fd: listener, events: Int16(POLLIN), revents: 0)
if poll(&waitFor, 1, 30_000) <= 0 { fail("The preview app didn't start") }
let app = accept(listener, nil, nil)
if app < 0 { fail("The preview app didn't start") }

func toApp(_ json: [String: Any]) {
    guard var line = try? JSONSerialization.data(withJSONObject: json) else { return }
    line.append(0x0a)
    line.withUnsafeBytes { buf in
        var at = 0
        while at < buf.count {
            let n = write(app, buf.baseAddress! + at, buf.count - at)
            if n <= 0 { exit(0) }
            at += n
        }
    }
}

// The last frame's size in points (touches are fractions of it).
let sizeLock = NSLock()
var screen = CGSize(width: 1, height: 1)

// The app's frames and errors, out unchanged.
Thread.detachNewThread {
    let input = FileHandle(fileDescriptor: app, closeOnDealloc: false)
    var pending = Data()
    func fill(_ n: Int) -> Bool {
        while pending.count < n {
            let chunk = input.availableData
            if chunk.isEmpty { return false }
            pending.append(chunk)
        }
        return true
    }
    while true {
        while pending.firstIndex(of: 0x0a) == nil {
            let chunk = input.availableData
            if chunk.isEmpty { fail("The preview app stopped") }
            pending.append(chunk)
        }
        let nl = pending.firstIndex(of: 0x0a)!
        let line = Data(pending[pending.startIndex..<nl])
        pending = Data(pending[(nl + 1)...])
        guard let v = try? JSONSerialization.jsonObject(with: line) as? [String: Any] else { continue }
        var bytes: Data?
        if v["event"] as? String == "frame" {
            let n = v["bytes"] as? Int ?? 0
            if !fill(n) { fail("The preview app stopped") }
            bytes = Data(pending.prefix(n))
            pending = Data(pending.dropFirst(n))
            let s = v["scale"] as? Double ?? 2
            sizeLock.lock()
            screen = CGSize(width: Double(v["w"] as? Int ?? 1) / s, height: Double(v["h"] as? Int ?? 1) / s)
            sizeLock.unlock()
        }
        emit(v, bytes)
    }
}

// MARK: Commands

let hid = HID(udid: udid)
var warned = false

/// The device's screen, set up the first time it's asked for (after the
/// HID client loaded SimulatorKit); `nil` if it can't be.
var screenTried = false
/// The device's screen corner radius in points (D-393), from its type's
/// capabilities (`DeviceCornerRadius`: 62 for an iPhone 17 Pro, 0 for an
/// iPhone SE), so the pane rounds the preview as the device does.
func screenCornerRadius() -> Double {
    guard let d = simDevice(udid),
          d.responds(to: NSSelectorFromString("deviceType")),
          let type = d.value(forKey: "deviceType") as? NSObject,
          type.responds(to: NSSelectorFromString("capabilities")),
          let caps = type.value(forKey: "capabilities") as? NSDictionary
    else { return 0 }
    // The type's capabilities.plist sits under "capabilities" (Xcode 27).
    let inner = caps["capabilities"] as? NSDictionary
    let r = (inner?["DeviceCornerRadius"] ?? caps["DeviceCornerRadius"]) as? NSNumber
    return r?.doubleValue ?? 0
}

var deviceScreenShown: Screen?
func deviceScreen() -> Screen? {
    if !screenTried {
        screenTried = true
        if hid != nil, let d = simDevice(udid), let s = Screen(device: d), s.wait(5) {
            deviceScreenShown = s
        }
    }
    return deviceScreenShown
}

func fraction(_ c: [String: Any]) -> CGPoint {
    sizeLock.lock()
    let s = screen
    sizeLock.unlock()
    let x = (c["x"] as? Double) ?? 0, y = (c["y"] as? Double) ?? 0
    return CGPoint(x: min(max(x / s.width, 0), 1), y: min(max(y / s.height, 0), 1))
}

let codes: [String: UInt16] = [
    "Enter": 36, "Tab": 48, "Space": 49, "Backspace": 51, "Escape": 53,
    "Delete": 117, "Home": 115, "End": 119, "PageUp": 116, "PageDown": 121,
    "ArrowLeft": 123, "ArrowRight": 124, "ArrowDown": 125, "ArrowUp": 126,
]
/// Key codes for letters, digits and punctuation (ANSI layout).
let charCodes: [Character: UInt16] = {
    let pairs: [(String, UInt16)] = [
        ("a", 0), ("s", 1), ("d", 2), ("f", 3), ("h", 4), ("g", 5), ("z", 6), ("x", 7),
        ("c", 8), ("v", 9), ("b", 11), ("q", 12), ("w", 13), ("e", 14), ("r", 15),
        ("y", 16), ("t", 17), ("1", 18), ("2", 19), ("3", 20), ("4", 21), ("6", 22),
        ("5", 23), ("=", 24), ("9", 25), ("7", 26), ("-", 27), ("8", 28), ("0", 29),
        ("]", 30), ("o", 31), ("u", 32), ("[", 33), ("i", 34), ("p", 35), ("l", 37),
        ("j", 38), ("'", 39), ("k", 40), (";", 41), ("\\", 42), (",", 43), ("/", 44),
        ("n", 45), ("m", 46), (".", 47), ("`", 50), (" ", 49),
    ]
    var m: [Character: UInt16] = [:]
    for (s, c) in pairs { m[Character(s)] = c }
    return m
}()

func type(_ text: String) {
    for ch in text {
        let lower = Character(ch.lowercased())
        guard let code = charCodes[lower] else { continue }
        hid?.keys(String(ch), code: code, flags: ch.isUppercase ? .shift : [])
    }
}

func handle(_ c: [String: Any]) {
    let cmd = c["cmd"] as? String ?? ""
    switch cmd {
    case "load":
        emit(["event": "screen", "corner": screenCornerRadius()])
        var c = c
        // Its own screen if asked and it can be, else the app's frames.
        if c["layers"] as? Bool == true, let s = deviceScreen(), let size = s.size {
            sizeLock.lock()
            screen = size
            sizeLock.unlock()
            c["layers"] = true
            toApp(c)
            emit(["event": "layer", "context": s.id, "w": Double(size.width), "h": Double(size.height)])
        } else {
            c["layers"] = false
            toApp(c)
        }
        return
    case "show", "dark":
        toApp(c)
        return
    case "picture":
        // Once a change just made has been drawn.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
            guard let (w, h, bytes) = deviceScreenShown?.picture() else { return }
            emit(["event": "picture", "w": w, "h": h, "bytes": bytes.count], bytes)
        }
        return
    case "canvas":
        return  // The device's screen is its own size.
    default: break
    }
    guard let hid else {
        if !warned {
            warned = true
            emit(["event": "error", "message": "The simulator's input isn't available"])
        }
        return
    }
    switch cmd {
    case "mouse":
        // Left button only: a touch.
        guard (c["button"] as? Int ?? 0) == 0 else { break }
        let p = fraction(c)
        switch c["kind"] as? String {
        case "down": hid.touch(.leftMouseDown, p)
        case "drag": hid.touch(.leftMouseDragged, p)
        case "up": hid.touch(.leftMouseUp, p)
        default: return  // Hovering means nothing to a touch screen.
        }
    case "scroll":
        // A short swipe from the pointer by the scroll's distance.
        let dx = (c["dx"] as? Double) ?? 0, dy = (c["dy"] as? Double) ?? 0
        let p = fraction(c)
        sizeLock.lock()
        let s = screen
        sizeLock.unlock()
        let to = CGPoint(x: min(max(p.x + dx / s.width, 0), 1), y: min(max(p.y + dy / s.height, 0), 1))
        hid.touch(.leftMouseDown, p)
        hid.touch(.leftMouseDragged, to)
        hid.touch(.leftMouseUp, to)
    case "key":
        let name = c["key"] as? String ?? ""
        let mods = c["mods"] as? Int ?? 0
        var flags: NSEvent.ModifierFlags = []
        if mods & 1 != 0 { flags.insert(.shift) }
        if mods & 2 != 0 { flags.insert(.control) }
        if mods & 4 != 0 { flags.insert(.option) }
        if let code = codes[name] {
            hid.keys(name == "Space" ? " " : "", code: code, flags: flags)
        } else if let t = c["text"] as? String {
            type(t)
        }
    case "text":
        type(c["text"] as? String ?? "")
    default:
        return
    }
    toApp(["cmd": "poke"])
}

// Commands on a thread of their own, run on the main one (whose run loop
// Core Animation needs).
Thread.detachNewThread {
    while let line = readLine() {
        guard let data = line.data(using: .utf8),
              let c = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { continue }
        DispatchQueue.main.async { handle(c) }
    }
    // OxIDE went away: the app goes too, and the displays go dark.
    simctl(["terminate", udid, bundleID])
    deviceScreenShown?.powerOff()
    exit(0)
}
_ = NSApplication.shared
NSApplication.shared.setActivationPolicy(.prohibited)
RunLoop.main.run()
