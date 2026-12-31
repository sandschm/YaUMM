// Draws the app icon. Usage: swift icon.swift <folder.iconset>
//
// The motif is the one of YaUMW, the version for Windows. Its circle becomes the
// tile that macOS expects; newer systems put any other shape on a grey tile.
// crates/yaumm/src/gui/icon.png is a copy of icon_128x128@2x.png.
import AppKit

let folder = URL(fileURLWithPath: CommandLine.arguments[1])

/// All shapes are described on an area of this size with its centre at 0, 0.
let area: CGFloat = 512
/// Size and corners of the tile as in Apple's template.
let tile: CGFloat = 412
let corner: CGFloat = 93
/// The gear needs some distance from the edge of the tile.
let motif: CGFloat = 0.9

struct Look {
    var root, tip: CGFloat
    var teeth: Int
    var blade, grip, jaw, head, end, handle, gap: CGFloat
    var hasDetails: Bool

    /// Small icons need thicker tools and fewer details.
    static let small = Look(
        root: 146, tip: 196, teeth: 8, blade: 21, grip: 46, jaw: 32, head: 76, end: 36,
        handle: 33, gap: 56, hasDetails: false)
    static let large = Look(
        root: 142, tip: 180, teeth: 10, blade: 15, grip: 37, jaw: 30, head: 64, end: 36,
        handle: 25, gap: 37, hasDetails: true)
}

func color(_ hex: Int) -> CGColor {
    let part = { (shift: Int) in CGFloat((hex >> shift) & 0xFF) / 255 }
    return CGColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: 1)
}

func polygon(_ points: [(CGFloat, CGFloat)]) -> CGPath {
    let path = CGMutablePath()
    path.addLines(between: points.map { CGPoint(x: $0.0, y: $0.1) })
    path.closeSubpath()
    return path
}

func circle(y: CGFloat, radius: CGFloat) -> CGRect {
    CGRect(x: -radius, y: y - radius, width: 2 * radius, height: 2 * radius)
}

func gear(_ look: Look) -> CGPath {
    let step = 2 * CGFloat.pi / CGFloat(look.teeth)
    let corners = [
        (look.root, -0.30), (look.tip, -0.19), (look.tip, 0.19), (look.root, 0.30),
        (look.root, 0.5),
    ]
    return polygon((0..<look.teeth).flatMap { tooth in
        corners.map { radius, offset in
            let angle = (CGFloat(tooth) + offset) * step - CGFloat.pi / 2
            return (radius * cos(angle), radius * sin(angle))
        }
    })
}

extension CGContext {
    /// Fills a shape and rounds its corners.
    func fill(_ path: CGPath, _ hex: Int, rounding: CGFloat) {
        setFillColor(color(hex))
        setStrokeColor(color(hex))
        setLineWidth(rounding)
        setLineJoin(.round)
        addPath(path)
        drawPath(using: .fillStroke)
    }

    func exclude(_ path: CGPath) {
        addRect(CGRect(x: -area, y: -area, width: 2 * area, height: 2 * area))
        addPath(path)
        clip(using: .evenOdd)
    }

    func drawScrewdriver(_ look: Look) {
        var w = look.blade
        let blade = polygon([
            (-(w + 7), -186), (w + 7, -186), (w, -132), (w, 0), (-w, 0), (-w, -132),
        ])
        fill(blade, 0x33475B, rounding: 6)
        // The rounding is part of the size.
        w = look.grip - 24
        fill(polygon([(-w, 44), (w, 44), (w, 158), (-w, 158)]), 0xF59E1B, rounding: 48)
        guard look.hasDetails else { return }
        setStrokeColor(color(0xB96A00))
        setLineWidth(9)
        setLineCap(.round)
        for x: CGFloat in [-13, 13] {
            strokeLineSegments(between: [CGPoint(x: x, y: 62), CGPoint(x: x, y: 146)])
        }
    }

    func drawWrench(_ look: Look) {
        let j = look.jaw
        exclude(polygon([(-j, -260), (-j, -134), (0, -120), (j, -134), (j, -260)]))
        if look.hasDetails {
            exclude(CGPath(ellipseIn: circle(y: 136, radius: 15), transform: nil))
        }
        setFillColor(color(0x0B4F3A))
        fillEllipse(in: circle(y: -136, radius: look.head))
        fillEllipse(in: circle(y: 136, radius: look.end))
        fill(CGRect(x: -look.handle, y: -136, width: 2 * look.handle, height: 272))
    }
}

func draw(pixels: Int) -> Data {
    let image = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!
    let canvas = NSGraphicsContext(bitmapImageRep: image)!.cgContext
    let look = pixels <= 32 ? Look.small : Look.large
    let scale = CGFloat(pixels) / area
    // The shapes are described from top to bottom.
    canvas.translateBy(x: CGFloat(pixels) / 2, y: CGFloat(pixels) / 2)
    canvas.scaleBy(x: scale, y: -scale)

    let edge = CGRect(x: -tile / 2, y: -tile / 2, width: tile, height: tile)
    canvas.addPath(
        CGPath(roundedRect: edge, cornerWidth: corner, cornerHeight: corner, transform: nil))
    canvas.setFillColor(color(0xB4E3CB))
    canvas.fillPath()
    canvas.scaleBy(x: motif, y: motif)
    canvas.fill(gear(look), 0x6FBE9A, rounding: 16)

    // The wrench lies on top. A gap keeps the two tools apart.
    canvas.rotate(by: -.pi / 4)
    canvas.saveGState()
    let g = look.gap
    canvas.exclude(polygon([(-g, -136), (g, -136), (g, 136), (-g, 136)]))
    canvas.rotate(by: .pi / 2)
    canvas.drawScrewdriver(look)
    canvas.restoreGState()
    canvas.drawWrench(look)
    return image.representation(using: .png, properties: [:])!
}

for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let suffix = scale == 2 ? "@2x" : ""
        let file = folder.appendingPathComponent("icon_\(points)x\(points)\(suffix).png")
        try draw(pixels: points * scale).write(to: file)
    }
}
