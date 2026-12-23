// Draws the app icon. Usage: swift icon.swift <folder.iconset>
import AppKit

let folder = URL(fileURLWithPath: CommandLine.arguments[1])

func draw(pixels: Int) -> Data {
    let image = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
    let size = CGFloat(pixels)
    let tile = NSRect(x: 0, y: 0, width: size, height: size).insetBy(dx: size * 0.1, dy: size * 0.1)
    let shape = NSBezierPath(roundedRect: tile, xRadius: size * 0.18, yRadius: size * 0.18)
    NSGradient(
        starting: NSColor(red: 0.16, green: 0.55, blue: 0.98, alpha: 1),
        ending: NSColor(red: 0.0, green: 0.30, blue: 0.72, alpha: 1))!.draw(in: shape, angle: -90)

    // An arrow that lands in a tray: something new arrives.
    NSColor.white.setStroke()
    let lines = NSBezierPath()
    lines.lineWidth = size * 0.07
    lines.lineCapStyle = .round
    lines.lineJoinStyle = .round
    lines.move(to: NSPoint(x: size * 0.5, y: size * 0.74))
    lines.line(to: NSPoint(x: size * 0.5, y: size * 0.42))
    lines.move(to: NSPoint(x: size * 0.37, y: size * 0.54))
    lines.line(to: NSPoint(x: size * 0.5, y: size * 0.41))
    lines.line(to: NSPoint(x: size * 0.63, y: size * 0.54))
    lines.move(to: NSPoint(x: size * 0.28, y: size * 0.40))
    lines.line(to: NSPoint(x: size * 0.28, y: size * 0.27))
    lines.line(to: NSPoint(x: size * 0.72, y: size * 0.27))
    lines.line(to: NSPoint(x: size * 0.72, y: size * 0.40))
    lines.stroke()
    NSGraphicsContext.restoreGraphicsState()
    return image.representation(using: .png, properties: [:])!
}

for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let suffix = scale == 2 ? "@2x" : ""
        let file = folder.appendingPathComponent("icon_\(points)x\(points)\(suffix).png")
        try draw(pixels: points * scale).write(to: file)
    }
}
