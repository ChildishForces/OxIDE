// Draws the window's traffic lights onto a headless OxIDE snapshot, which
// renders only OxIDE's own content (macOS draws the lights in a live window).
//
// They go where OxIDE's title bar puts them (oxide-ui's platform/macos.rs:
// centred vertically in the 40 pt header, the first 20 pt from the left, each
// next 20 pt on), 14 pt across as AppKit draws them on macOS 26 and later
// (measured from its own buttons), in macOS's colours for an active window.
// AppKit won't draw its buttons in colour for a window that isn't really the
// active app's key window, so they're drawn here.
//
//   swift scripts/traffic-lights.swift in.png out.png [scale]
import AppKit

let args = CommandLine.arguments
guard args.count >= 3 else {
    print("usage: swift traffic-lights.swift in.png out.png [scale]")
    exit(2)
}
let (input, output) = (args[1], args[2])
let scale: CGFloat = args.count > 3 ? CGFloat(Double(args[3]) ?? 2) : 2
let header: CGFloat = 40, pitch: CGFloat = 20, diameter: CGFloat = 14

guard let shot = NSImage(contentsOfFile: input),
      let cg = shot.cgImage(forProposedRect: nil, context: nil, hints: nil)
else {
    print("can't read \(input)")
    exit(1)
}
let (w, h) = (cg.width, cg.height)

func rgb(_ hex: UInt32) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: 1)
}
// Close, minimize, zoom: fill and rim.
let lights: [(UInt32, UInt32)] = [(0xFF5F57, 0xE2463F), (0xFEBC2E, 0xE1A116), (0x28C840, 0x14AE2A)]

let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
for (i, (fill, rim)) in lights.enumerated() {
    let cx = (header / 2 + CGFloat(i) * pitch) * scale
    let cy = CGFloat(h) - header / 2 * scale
    let r = diameter / 2 * scale
    let line = 0.5 * scale
    let circle = CGRect(x: cx - r + line / 2, y: cy - r + line / 2, width: 2 * r - line, height: 2 * r - line)
    ctx.setFillColor(rgb(fill))
    ctx.fillEllipse(in: circle)
    ctx.setStrokeColor(rgb(rim))
    ctx.setLineWidth(line)
    ctx.strokeEllipse(in: circle)
}
try! NSBitmapImageRep(cgImage: ctx.makeImage()!).representation(using: .png, properties: [:])!
    .write(to: URL(fileURLWithPath: output))
print("wrote \(output) (\(w)x\(h))")
