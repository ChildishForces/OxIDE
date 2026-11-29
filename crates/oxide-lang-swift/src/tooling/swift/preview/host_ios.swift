// OxIDE's SwiftUI preview host for the iOS Simulator (D-343): the macOS
// host's UIKit sibling. Built once per toolchain as a small app, installed
// on the preview's simulator and launched by the bridge (bridge.swift),
// which it connects to over localhost (OXIDE_PORT).
//
// It loads a preview library built for the simulator (the same thunk as
// on macOS: its entries make a UIHostingController), shows the chosen
// preview full screen, and renders its window into a bitmap whenever
// something may have changed, sending a frame only when its pixels did.
// Touches don't come through here: the bridge sends them to the device's
// screen (SimulatorKit's HID client), and pokes the host so it renders
// quickly for a while. When the bridge shows the device's own screen
// (`"layers":true`, D-347) it renders nothing at all.
//
// From the bridge, one JSON object a line:
//   {"cmd":"load","lib":"/x.dylib","index":0,"dark":true}
//   {"cmd":"show","index":1}   {"cmd":"dark","on":false}   {"cmd":"poke"}
// To it, the macOS host's frames: a JSON line, then the RGBA bytes:
//   {"event":"frame","w":780,"h":1688,"scale":2,"bytes":5265760}
//   {"event":"error","message":"…"}

import SwiftUI
import UIKit

typealias Entry = @convention(c) () -> UnsafeMutableRawPointer

/// Frames are made at 2× (at most), whatever the device's scale: half the
/// bytes of a 3× screen, and as sharp as the pane shows them.
let frameScale: CGFloat = 2

@MainActor
final class Host {
    static var shared: Host?
    let window: UIWindow
    let fd: Int32
    var library: UnsafeMutableRawPointer?
    var last: [UInt8] = []
    var burstUntil = Date.distantPast
    var burstTimer: Timer?
    /// A slow check while idle (a timer or a task in the view changing it),
    /// backing off from 1 s to 8 s while nothing changes: a capture of the
    /// whole screen costs more here than on the Mac.
    var idleTimer: Timer?
    var idleDelay: TimeInterval = 1
    /// The bridge shows the device's screen itself: no frames.
    var quiet = false

    init(window: UIWindow, fd: Int32) {
        self.window = window
        self.fd = fd
        scheduleIdle()
    }

    func scheduleIdle() {
        idleTimer?.invalidate()
        idleTimer = Timer.scheduledTimer(withTimeInterval: idleDelay, repeats: false) { _ in
            MainActor.assumeIsolated {
                guard let host = Host.shared else { return }
                let changed = host.render()
                host.idleDelay = changed ? 1 : min(host.idleDelay * 2, 8)
                host.scheduleIdle()
            }
        }
    }

    func write(_ data: Data) {
        data.withUnsafeBytes { buf in
            var at = 0
            while at < buf.count {
                let n = Darwin.write(fd, buf.baseAddress! + at, buf.count - at)
                if n <= 0 { exit(0) }
                at += n
            }
        }
    }

    func send(_ json: [String: Any], _ bytes: Data? = nil) {
        guard var line = try? JSONSerialization.data(withJSONObject: json) else { return }
        line.append(0x0a)
        write(line)
        if let b = bytes { write(b) }
    }

    func fail(_ message: String) {
        send(["event": "error", "message": message])
    }

    func load(_ lib: String, _ index: Int, _ dark: Bool, quiet: Bool) {
        self.quiet = quiet
        if quiet {
            idleTimer?.invalidate()
            idleTimer = nil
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
        let entry = unsafeBitCast(sym, to: Entry.self)
        let controller = Unmanaged<UIViewController>.fromOpaque(entry()).takeRetainedValue()
        window.rootViewController = controller
        window.makeKeyAndVisible()
        last = []
        burst()
    }

    func setDark(_ dark: Bool) {
        window.overrideUserInterfaceStyle = dark ? .dark : .light
        last = []
        burst()
    }

    func burst() {
        if quiet { return }
        if idleDelay > 1 {
            idleDelay = 1
            scheduleIdle()
        }
        burstUntil = Date().addingTimeInterval(0.6)
        if burstTimer != nil { return }
        burstTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 60.0, repeats: true) { t in
            MainActor.assumeIsolated {
                guard let host = Host.shared else { return }
                host.render()
                if Date() >= host.burstUntil {
                    t.invalidate()
                    host.burstTimer = nil
                }
            }
        }
    }

    /// A frame sent if the pixels changed; whether they did.
    @discardableResult
    func render() -> Bool {
        guard !quiet, window.rootViewController != nil else { return false }
        let bounds = window.bounds
        let scale = min(frameScale, window.screen.scale)
        let w = Int((bounds.width * scale).rounded()), h = Int((bounds.height * scale).rounded())
        guard w > 0, h > 0 else { return false }
        var bytes = [UInt8](repeating: 0, count: w * h * 4)
        let drawn = bytes.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(
                data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8,
                bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            // UIKit's top-left origin, at the frame's scale.
            ctx.translateBy(x: 0, y: CGFloat(h))
            ctx.scaleBy(x: scale, y: -scale)
            UIGraphicsPushContext(ctx)
            window.drawHierarchy(in: bounds, afterScreenUpdates: false)
            UIGraphicsPopContext()
            return true
        }
        guard drawn, bytes != last else { return false }
        last = bytes
        send(["event": "frame", "w": w, "h": h, "scale": Double(scale), "bytes": bytes.count],
             Data(bytes))
        return true
    }

    func handle(_ c: [String: Any]) {
        switch c["cmd"] as? String {
        case "load":
            load(c["lib"] as? String ?? "", c["index"] as? Int ?? 0, c["dark"] as? Bool ?? true,
                 quiet: c["layers"] as? Bool ?? false)
        case "show": show(c["index"] as? Int ?? 0)
        case "dark": setDark(c["on"] as? Bool ?? true)
        case "poke": burst()
        default: break
        }
    }
}

/// The bridge's socket, or exit: the host is no use without it.
func connectToBridge() -> Int32 {
    guard let port = ProcessInfo.processInfo.environment["OXIDE_PORT"].flatMap(UInt16.init)
    else { exit(1) }
    let fd = socket(AF_INET, SOCK_STREAM, 0)
    var addr = sockaddr_in()
    addr.sin_family = sa_family_t(AF_INET)
    addr.sin_port = port.bigEndian
    addr.sin_addr.s_addr = inet_addr("127.0.0.1")
    let ok = withUnsafePointer(to: &addr) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
        }
    }
    if ok != 0 { exit(1) }
    var one: Int32 = 1
    setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, socklen_t(MemoryLayout<Int32>.size))
    return fd
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(
        _ scene: UIScene, willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        self.window = window
        let fd = connectToBridge()
        Host.shared = Host(window: window, fd: fd)
        // Commands come on a thread of their own, run on the main one.
        Thread.detachNewThread {
            let input = FileHandle(fileDescriptor: fd, closeOnDealloc: false)
            var pending = Data()
            while true {
                let chunk = input.availableData
                if chunk.isEmpty { exit(0) }  // OxIDE went away.
                pending.append(chunk)
                while let nl = pending.firstIndex(of: 0x0a) {
                    let line = pending[pending.startIndex..<nl]
                    pending = Data(pending[(nl + 1)...])
                    guard let c = try? JSONSerialization.jsonObject(with: line) as? [String: Any]
                    else { continue }
                    DispatchQueue.main.async {
                        MainActor.assumeIsolated { Host.shared?.handle(c) }
                    }
                }
            }
        }
    }
}

final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        configurationForConnecting session: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let c = UISceneConfiguration(name: nil, sessionRole: session.role)
        c.delegateClass = SceneDelegate.self
        return c
    }
}

@main
struct Main {
    static func main() {
        UIApplicationMain(
            CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(AppDelegate.self))
    }
}
