// SPDX-License-Identifier: GPL-3.0-or-later
// Draws the app icon and writes Raskladka.iconset PNGs. Usage: swift tools/make-icon.swift <out.iconset>
import AppKit
let out = CommandLine.arguments[1]
try? FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)
func draw(_ px: Int) -> Data {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let s = CGFloat(px)
    let rect = NSRect(x: s * 0.1, y: s * 0.1, width: s * 0.8, height: s * 0.8)
    let path = NSBezierPath(roundedRect: rect, xRadius: s * 0.18, yRadius: s * 0.18)
    NSGradient(starting: NSColor(red: 0.20, green: 0.45, blue: 0.95, alpha: 1), ending: NSColor(red: 0.45, green: 0.25, blue: 0.85, alpha: 1))!.draw(in: path, angle: -90)
    let font = NSFont.systemFont(ofSize: s * 0.30, weight: .bold)
    let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.white]
    let text = NSAttributedString(string: "Яz", attributes: attrs)
    let ts = text.size()
    text.draw(at: NSPoint(x: (s - ts.width) / 2, y: s * 0.40 - ts.height / 2 + s * 0.12))
    // arrows ⇄ under the letters
    let arrows = NSAttributedString(string: "⇄", attributes: [.font: NSFont.systemFont(ofSize: s * 0.20, weight: .semibold), .foregroundColor: NSColor.white.withAlphaComponent(0.85)])
    let asz = arrows.size()
    arrows.draw(at: NSPoint(x: (s - asz.width) / 2, y: s * 0.20))
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}
for base in [16, 32, 128, 256, 512] {
    try! draw(base).write(to: URL(fileURLWithPath: "\(out)/icon_\(base)x\(base).png"))
    try! draw(base * 2).write(to: URL(fileURLWithPath: "\(out)/icon_\(base)x\(base)@2x.png"))
}
