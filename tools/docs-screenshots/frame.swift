// Finishes a documentation screenshot (D-1045): crops a headless snapshot
// to a rect (logical px), and draws the window's traffic lights when the crop
// shows the title bar's left end (a snapshot has only OxIDE's own content;
// macOS draws them in a live window).
//
// The lights go where OxIDE's title bar puts them (oxide-ui's
// platform/macos.rs: centred vertically in the 40 pt header, the first 20 pt
// from the left, each next 20 pt on), 14 pt across as AppKit draws them on
// macOS 26 and later, in macOS's colours for an active window.
//
//   swift frame.swift IN.png OUT.png SCALE [X Y W H]
import AppKit

let a = CommandLine.arguments
guard a.count == 4 || a.count == 8, let scale = Double(a[3]) else {
    print("usage: swift frame.swift IN.png OUT.png SCALE [X Y W H]")
    exit(2)
}
guard let image = NSImage(contentsOfFile: a[1]),
      let full = image.cgImage(forProposedRect: nil, context: nil, hints: nil)
else {
    print("can't read \(a[1])")
    exit(1)
}
let s = CGFloat(scale)
// The crop, in logical px (the whole picture if none).
var crop = CGRect(x: 0, y: 0, width: CGFloat(full.width) / s, height: CGFloat(full.height) / s)
if a.count == 8 {
    let n = a[4...7].compactMap { Double($0) }.map { CGFloat($0) }
    guard n.count == 4 else { print("bad crop"); exit(2) }
    crop = CGRect(x: n[0], y: n[1], width: n[2], height: n[3])
}
let px = CGRect(x: (crop.minX * s).rounded(), y: (crop.minY * s).rounded(),
                width: (crop.width * s).rounded(), height: (crop.height * s).rounded())
    .intersection(CGRect(x: 0, y: 0, width: full.width, height: full.height))
guard let cut = full.cropping(to: px) else { print("empty crop"); exit(1) }
let (w, h) = (cut.width, cut.height)

let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
ctx.draw(cut, in: CGRect(x: 0, y: 0, width: w, height: h))

// The traffic lights, if the crop holds the title bar's left end.
let header: CGFloat = 40, pitch: CGFloat = 20, diameter: CGFloat = 14
if crop.minX < header / 2 + 2 * pitch + diameter && crop.minY < header / 2 {
    func rgb(_ hex: UInt32) -> CGColor {
        CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
                blue: CGFloat(hex & 0xff) / 255, alpha: 1)
    }
    // Close, minimize, zoom: fill and rim.
    let lights: [(UInt32, UInt32)] = [(0xFF5F57, 0xE2463F), (0xFEBC2E, 0xE1A116), (0x28C840, 0x14AE2A)]
    for (i, (fill, rim)) in lights.enumerated() {
        // Centre in the crop's pixels (CoreGraphics' y goes up).
        let cx = (header / 2 + CGFloat(i) * pitch - crop.minX) * s
        let cy = CGFloat(h) - (header / 2 - crop.minY) * s
        let r = diameter / 2 * s
        let line = 0.5 * s
        let circle = CGRect(x: cx - r + line / 2, y: cy - r + line / 2, width: 2 * r - line, height: 2 * r - line)
        ctx.setFillColor(rgb(fill))
        ctx.fillEllipse(in: circle)
        ctx.setStrokeColor(rgb(rim))
        ctx.setLineWidth(line)
        ctx.strokeEllipse(in: circle)
    }
}
try! NSBitmapImageRep(cgImage: ctx.makeImage()!).representation(using: .png, properties: [:])!
    .write(to: URL(fileURLWithPath: a[2]))
