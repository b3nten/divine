import CoreGraphics
import SwiftUI

// MARK: - Crisp 1-bit Pixel Art Glyphs

/// Handcrafted retro pixel-art icons (12×12 bitmaps, plus 24×24 Celeste crest
/// adapted from `bed/assets/icons/pixel/bed/celeste.svg`). Rendered on a pixel
/// grid via SwiftUI `Canvas` so every edge stays razor-sharp at any scale.
enum PixelGlyph: String, CaseIterable, Sendable {
    case celeste
    case star4
    case sparkle
    case folder
    case file
    case terminal
    case gitBranch
    case edit
    case write
    case search
    case web
    case workers
    case shield
    case lock
    case bolt
    case check
    case cross
    case chevronRight
    case chevronDown
    case paperclip
    case sliders
    case compress
    case arrowUp
    case arrowDown
    case stop
    case refresh
    case copy
    case plus
    case eye
    case chat
    case moon
    case antenna
    case warning
    case keyboard

    /// Bitmap rows where `#` is a filled pixel and `.` is transparent.
    var rows: [String] {
        switch self {
        case .celeste:
            // Direct 12×12 pixel crest (halo + winged star), inspired by bed/assets/icons/pixel/bed/celeste.svg
            return [
                "...######...",
                "..#......#..",
                "...######...",
                "............",
                ".###.##.###.",
                "#####..#####",
                ".##########.",
                "..###..###..",
                "...#.##.#...",
                ".....##.....",
                "............",
                "............",
            ]
        case .star4:
            return [
                ".....##.....",
                ".....##.....",
                "....####....",
                "...######...",
                "..########..",
                "############",
                "############",
                "..########..",
                "...######...",
                "....####....",
                ".....##.....",
                ".....##.....",
            ]
        case .sparkle:
            return [
                ".....#......",
                ".....#......",
                "....###.....",
                "..#.###.#...",
                ".#########..",
                "....###.....",
                ".....#....#.",
                ".....#...###",
                "..#.......#.",
                ".###........",
                "..#.........",
                "............",
            ]
        case .folder:
            return [
                "............",
                ".####.......",
                ".#####......",
                ".##########.",
                ".#........#.",
                ".#........#.",
                ".#........#.",
                ".#........#.",
                ".#........#.",
                ".##########.",
                "............",
                "............",
            ]
        case .file:
            return [
                "..######....",
                "..#....##...",
                "..#....#.#..",
                "..#....####.",
                "..#.......#.",
                "..#..####.#.",
                "..#.......#.",
                "..#..####.#.",
                "..#.......#.",
                "..#########.",
                "............",
                "............",
            ]
        case .terminal:
            return [
                "............",
                ".##########.",
                ".#........#.",
                ".#.#......#.",
                ".#..#.....#.",
                ".#...#....#.",
                ".#..#.....#.",
                ".#.#..###.#.",
                ".#........#.",
                ".##########.",
                "............",
                "............",
            ]
        case .gitBranch:
            return [
                "..##....##..",
                "..##....##..",
                "...#....#...",
                "...#....#...",
                "...#...##...",
                "...#####....",
                "...#........",
                "...#........",
                "..##........",
                "..##........",
                "............",
                "............",
            ]
        case .edit:
            return [
                "........##..",
                ".......###..",
                "......####..",
                ".....####...",
                "....####....",
                "...####.....",
                "..####......",
                ".####.......",
                ".###........",
                ".##...#####.",
                "............",
                "............",
            ]
        case .write:
            return [
                ".######..##.",
                ".#......###.",
                ".#.....###..",
                ".#....###.#.",
                ".#...###..#.",
                ".#..###...#.",
                ".#..##....#.",
                ".#........#.",
                ".#........#.",
                ".##########.",
                "............",
                "............",
            ]
        case .search:
            return [
                "...####.....",
                "..#....#....",
                ".#......#...",
                ".#......#...",
                ".#......#...",
                "..#....#....",
                "...####.#...",
                "........##..",
                ".........##.",
                "..........#.",
                "............",
                "............",
            ]
        case .web:
            return [
                "...######...",
                "..#..##..#..",
                ".#..#..#..#.",
                ".##########.",
                ".#..#..#..#.",
                ".#..#..#..#.",
                ".##########.",
                ".#..#..#..#.",
                "..#..##..#..",
                "...######...",
                "............",
                "............",
            ]
        case .workers:
            return [
                "..##....##..",
                "..##....##..",
                "............",
                ".####..####.",
                ".#..#..#..#.",
                ".....##.....",
                ".....##.....",
                "....####....",
                "...######...",
                "...#....#...",
                "............",
                "............",
            ]
        case .shield:
            return [
                ".....##.....",
                "..########..",
                ".##......##.",
                ".#...##...#.",
                ".#..####..#.",
                ".#...##...#.",
                "..#......#..",
                "...#....#...",
                "....#..#....",
                ".....##.....",
                "............",
                "............",
            ]
        case .lock:
            return [
                "....####....",
                "...#....#...",
                "...#....#...",
                "..########..",
                "..#......#..",
                "..#..##..#..",
                "..#..##..#..",
                "..#......#..",
                "..########..",
                "............",
                "............",
                "............",
            ]
        case .bolt:
            return [
                "......###...",
                ".....###....",
                "....###.....",
                "...#######..",
                "..#######...",
                ".....###....",
                "....###.....",
                "...###......",
                "..##........",
                "............",
                "............",
                "............",
            ]
        case .check:
            return [
                "............",
                ".........##.",
                "........###.",
                ".......###..",
                ".##...###...",
                ".###.###....",
                "..#####.....",
                "...###......",
                "....#.......",
                "............",
                "............",
                "............",
            ]
        case .cross:
            return [
                "............",
                "..##....##..",
                "..###..###..",
                "...######...",
                "....####....",
                "....####....",
                "...######...",
                "..###..###..",
                "..##....##..",
                "............",
                "............",
                "............",
            ]
        case .chevronRight:
            return [
                "............",
                "....##......",
                "....###.....",
                ".....###....",
                "......###...",
                "......###...",
                ".....###....",
                "....###.....",
                "....##......",
                "............",
                "............",
                "............",
            ]
        case .chevronDown:
            return [
                "............",
                "............",
                "............",
                "..##....##..",
                "..###..###..",
                "...######...",
                "....####....",
                ".....##.....",
                "............",
                "............",
                "............",
                "............",
            ]
        case .paperclip:
            return [
                "....####....",
                "...#....#...",
                "...#.##.#...",
                "...#.#..#...",
                "...#.#..#...",
                "...#.#..#...",
                "...#.#..#...",
                "...#..##....",
                "....#.......",
                ".....####...",
                "............",
                "............",
            ]
        case .sliders:
            return [
                "............",
                ".##.##.####.",
                ".##.##.####.",
                "............",
                ".#####.##.#.",
                ".#####.##.#.",
                "............",
                ".###.##.###.",
                ".###.##.###.",
                "............",
                "............",
                "............",
            ]
        case .compress:
            return [
                ".....##.....",
                "....####....",
                "...######...",
                "............",
                ".##########.",
                ".##########.",
                "............",
                "...######...",
                "....####....",
                ".....##.....",
                "............",
                "............",
            ]
        case .arrowUp:
            return [
                ".....##.....",
                "....####....",
                "...######...",
                "..##.##.##..",
                ".....##.....",
                ".....##.....",
                ".....##.....",
                ".....##.....",
                ".....##.....",
                "............",
                "............",
                "............",
            ]
        case .arrowDown:
            return [
                ".....##.....",
                ".....##.....",
                ".....##.....",
                ".....##.....",
                "..##.##.##..",
                "...######...",
                "....####....",
                ".....##.....",
                ".##########.",
                "............",
                "............",
                "............",
            ]
        case .stop:
            return [
                "............",
                "............",
                "..########..",
                "..########..",
                "..########..",
                "..########..",
                "..########..",
                "..########..",
                "..########..",
                "..########..",
                "............",
                "............",
            ]
        case .refresh:
            return [
                "...######...",
                "..#......#..",
                ".#......###.",
                ".#.......##.",
                ".#..........",
                ".#........#.",
                "..#......#..",
                "...######...",
                "............",
                "............",
                "............",
                "............",
            ]
        case .copy:
            return [
                ".######.....",
                ".#....#.....",
                ".#..######..",
                ".#..#....#..",
                ".#..#....#..",
                ".####....#..",
                "....#....#..",
                "....#....#..",
                "....######..",
                "............",
                "............",
                "............",
            ]
        case .plus:
            return [
                "............",
                ".....##.....",
                ".....##.....",
                ".....##.....",
                "..########..",
                "..########..",
                ".....##.....",
                ".....##.....",
                ".....##.....",
                "............",
                "............",
                "............",
            ]
        case .eye:
            return [
                "............",
                "...######...",
                "..#......#..",
                ".#...##...#.",
                "#...####...#",
                "#...####...#",
                ".#...##...#.",
                "..#......#..",
                "...######...",
                "............",
                "............",
                "............",
            ]
        case .chat:
            return [
                ".##########.",
                ".#........#.",
                ".#.##..##.#.",
                ".#........#.",
                ".#..####..#.",
                ".#........#.",
                ".###..#####.",
                ".##.........",
                ".#..........",
                "............",
                "............",
                "............",
            ]
        case .moon:
            return [
                "....####....",
                "..###...#...",
                ".###........",
                ".###......#.",
                ".###.....###",
                ".####.....#.",
                "..#####.....",
                "...#######..",
                "....#####...",
                "............",
                "............",
                "............",
            ]
        case .antenna:
            return [
                ".#........#.",
                "#..#....#..#",
                "#...#..#...#",
                ".#...##...#.",
                ".....##.....",
                ".....##.....",
                "....####....",
                "...##..##...",
                "..##....##..",
                "............",
                "............",
                "............",
            ]
        case .warning:
            return [
                ".....##.....",
                "....####....",
                "...##..##...",
                "..##.##.##..",
                "..##.##.##..",
                ".###.##.###.",
                ".###....###.",
                "####.##.####",
                "############",
                "............",
                "............",
                "............",
            ]
        case .keyboard:
            return [
                "............",
                ".##########.",
                ".#.#.#.#.##.",
                ".#........#.",
                ".#.#.#.#.##.",
                ".#..####..#.",
                ".##########.",
                "............",
                "....####....",
                ".....##.....",
                "............",
                "............",
            ]
        }
    }
}

/// Pre-rasterizes each 12×12 `PixelGlyph` once into a tiny `CGImage` texture so
/// `PixelIcon` blits directly on the GPU with nearest-neighbor scaling instead
/// of allocating a SwiftUI `Canvas` + dozens of `Path`s on every layout pass.
private enum PixelGlyphImageCache {
    private static let lock = NSLock()
    private static var glyphCache: [PixelGlyph: CGImage] = [:]
    private static var markCache: [Int: CGImage] = [:] // key: (dark ? 10 : 0) + frame

    static func image(for glyph: PixelGlyph) -> CGImage? {
        lock.lock()
        if let existing = glyphCache[glyph] {
            lock.unlock()
            return existing
        }
        lock.unlock()

        let rows = glyph.rows
        let dim = rows.count
        guard dim > 0 else { return nil }
        var bytes = [UInt8](repeating: 0, count: dim * dim * 4)
        for (y, row) in rows.enumerated() {
            for (x, ch) in row.enumerated() where ch == "#" && x < dim {
                let offset = (y * dim + x) * 4
                bytes[offset] = 255
                bytes[offset + 1] = 255
                bytes[offset + 2] = 255
                bytes[offset + 3] = 255
            }
        }
        guard let cg = makeRGBAImage(width: dim, height: dim, bytes: bytes) else { return nil }

        lock.lock()
        glyphCache[glyph] = cg
        lock.unlock()
        return cg
    }

    static func celesteMarkImage(dark: Bool, frame: Int) -> CGImage? {
        let key = (dark ? 10 : 0) + (frame & 3)
        lock.lock()
        if let existing = markCache[key] {
            lock.unlock()
            return existing
        }
        lock.unlock()

        let dim = 12
        var bytes = [UInt8](repeating: 0, count: dim * dim * 4)
        func plot(_ x: Int, _ y: Int, _ r: UInt8, _ g: UInt8, _ b: UInt8, _ a: UInt8 = 255) {
            guard x >= 0, x < dim, y >= 0, y < dim else { return }
            let offset = (y * dim + x) * 4
            // Premultiplied RGBA
            let alpha = Int(a)
            bytes[offset] = UInt8((Int(r) * alpha) / 255)
            bytes[offset + 1] = UInt8((Int(g) * alpha) / 255)
            bytes[offset + 2] = UInt8((Int(b) * alpha) / 255)
            bytes[offset + 3] = a
        }

        let bg: (UInt8, UInt8, UInt8) = dark ? (41, 23, 71) : (92, 51, 143)
        let bgHi: (UInt8, UInt8, UInt8) = dark ? (82, 46, 122) : (133, 77, 184)
        let haloGold: (UInt8, UInt8, UInt8) = (255, 227, 140)
        let haloBright: (UInt8, UInt8, UInt8) = (255, 250, 214)
        let wingSnow: (UInt8, UInt8, UInt8) = (255, 255, 255)
        let wingPearl: (UInt8, UInt8, UInt8) = (245, 212, 242)
        let starIce: (UInt8, UInt8, UInt8) = (194, 242, 255)

        for y in 0..<12 {
            for x in 0..<12 {
                if (x == 0 || x == 11) && (y == 0 || y == 11) { continue }
                let c = ((x + y) % 2 == 0 && y > 6) ? bgHi : bg
                plot(x, y, c.0, c.1, c.2)
            }
        }

        let haloY = (frame == 1 || frame == 2) ? 1 : 2
        for x in 3...8 {
            let c = (x == 4 || x == 5) ? haloBright : haloGold
            plot(x, haloY, c.0, c.1, c.2)
        }
        plot(2, haloY + 1, haloGold.0, haloGold.1, haloGold.2)
        plot(9, haloY + 1, haloGold.0, haloGold.1, haloGold.2)
        for x in 3...8 {
            let c = (x == 6 || x == 7) ? haloBright : haloGold
            plot(x, haloY + 1, c.0, c.1, c.2, (x == 6 || x == 7) ? 255 : 217)
        }

        let tipLift = (frame == 2) ? -1 : 0
        plot(1, 5 + tipLift, wingSnow.0, wingSnow.1, wingSnow.2)
        plot(10, 5 + tipLift, wingSnow.0, wingSnow.1, wingSnow.2)
        for x in [2, 3] {
            plot(x, 6, wingSnow.0, wingSnow.1, wingSnow.2)
            plot(11 - x, 6, wingSnow.0, wingSnow.1, wingSnow.2)
        }
        for x in [2, 3, 4] {
            plot(x, 7, wingSnow.0, wingSnow.1, wingSnow.2)
            plot(11 - x, 7, wingSnow.0, wingSnow.1, wingSnow.2)
        }
        for x in [3, 4] {
            plot(x, 8, wingPearl.0, wingPearl.1, wingPearl.2)
            plot(11 - x, 8, wingPearl.0, wingPearl.1, wingPearl.2)
        }

        plot(5, 5, starIce.0, starIce.1, starIce.2); plot(6, 5, starIce.0, starIce.1, starIce.2)
        plot(5, 6, 255, 255, 255); plot(6, 6, 255, 255, 255)
        plot(4, 7, starIce.0, starIce.1, starIce.2); plot(5, 7, 255, 255, 255); plot(6, 7, 255, 255, 255); plot(7, 7, starIce.0, starIce.1, starIce.2)
        plot(5, 8, 255, 255, 255); plot(6, 8, 255, 255, 255)
        plot(5, 9, starIce.0, starIce.1, starIce.2); plot(6, 9, starIce.0, starIce.1, starIce.2)

        if frame == 1 || frame == 3 {
            plot(10, 2, starIce.0, starIce.1, starIce.2)
        }

        guard let cg = makeRGBAImage(width: dim, height: dim, bytes: bytes) else { return nil }
        lock.lock()
        markCache[key] = cg
        lock.unlock()
        return cg
    }

    private static func makeRGBAImage(width: Int, height: Int, bytes: [UInt8]) -> CGImage? {
        let data = Data(bytes) as CFData
        guard let provider = CGDataProvider(data: data) else { return nil }
        return CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: width * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
            provider: provider,
            decode: nil,
            shouldInterpolate: false,
            intent: .defaultIntent
        )
    }
}

/// Renders a crisp nearest-neighbor `PixelGlyph` at any square size using a
/// pre-baked GPU template texture (zero SwiftUI `Canvas` per-frame overhead).
struct PixelIcon: View {
    let glyph: PixelGlyph
    var size: CGFloat = 14
    var color: Color? = nil

    var body: some View {
        Group {
            if let cg = PixelGlyphImageCache.image(for: glyph) {
                if let color {
                    Image(decorative: cg, scale: 1)
                        .interpolation(.none)
                        .resizable()
                        .renderingMode(.template)
                        .foregroundStyle(color)
                } else {
                    Image(decorative: cg, scale: 1)
                        .interpolation(.none)
                        .resizable()
                        .renderingMode(.template)
                }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

// MARK: - Animated Pixel Celestial Spinner

/// Stepped pixel-art orbiting halo spinner, inspired by bEd's `paint_celestial_spinner`.
struct PixelSpinner: View {
    var size: CGFloat = 14
    var color: Color? = nil
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    // 8-point pixel orbit around a 7×7 grid
    private let orbit: [(Int, Int)] = [
        (3, 0), (5, 1), (6, 3), (5, 5),
        (3, 6), (1, 5), (0, 3), (1, 1),
    ]

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 8.0, paused: reduceMotion)) { context in
            let phase = reduceMotion
                ? 0
                : Int(context.date.timeIntervalSinceReferenceDate * 8.0) % orbit.count
            Canvas { ctx, canvasSize in
                let step = canvasSize.width / 7.0
                let tint = color ?? AngelPalette.lavender(scheme)
                let gold = AngelPalette.gold(scheme)
                // Center pixel star
                let center = CGRect(x: floor(3 * step), y: floor(3 * step), width: ceil(step), height: ceil(step))
                ctx.fill(Path(center), with: .color(gold.opacity(phase % 2 == 0 ? 0.95 : 0.6)))
                // 4 trailing orbit pixels
                for trail in 0..<5 {
                    let idx = (phase - trail + orbit.count * 2) % orbit.count
                    let (gx, gy) = orbit[idx]
                    let alpha = trail == 0 ? 1.0 : max(0.18, 0.82 - Double(trail) * 0.18)
                    let px = CGRect(x: floor(CGFloat(gx) * step), y: floor(CGFloat(gy) * step), width: ceil(step), height: ceil(step))
                    ctx.fill(Path(px), with: .color((trail == 0 ? AngelPalette.pearl(scheme) : tint).opacity(alpha)))
                }
            }
            .frame(width: size, height: size)
        }
        .accessibilityHidden(true)
    }
}

// MARK: - Animated Pixel Celeste Mark

/// Crisp pixel-art winged star + golden halo mark. Uses pre-baked 12×12 GPU
/// textures for all 4 frames, and skips `TimelineView` completely when static.
struct AnimatedCelesteMark: View {
    var size: CGFloat = 20
    var isAnimating: Bool = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let dark = scheme == .dark
        if isAnimating && !reduceMotion {
            TimelineView(.animation(minimumInterval: 1.0 / 6.0)) { context in
                let frame = Int(context.date.timeIntervalSinceReferenceDate * 6.0) & 3
                markImage(dark: dark, frame: frame)
            }
            .accessibilityHidden(true)
        } else {
            markImage(dark: dark, frame: 0)
                .accessibilityHidden(true)
        }
    }

    @ViewBuilder
    private func markImage(dark: Bool, frame: Int) -> some View {
        if let cg = PixelGlyphImageCache.celesteMarkImage(dark: dark, frame: frame) {
            Image(decorative: cg, scale: 1)
                .interpolation(.none)
                .resizable()
                .frame(width: size, height: size)
        } else {
            Color.clear.frame(width: size, height: size)
        }
    }
}

// MARK: - Proportional Pixel DNA Telemetry Bar (WorkBurst)

/// Stepped pixel-art telemetry bar inspired by bEd's `paint_burst_dna_bar`.
/// Uses native lightweight rectangles (no `Canvas`) for 120fps scrolling.
struct PixelDNABar: View {
    let edits: Int
    let commands: Int
    let inspects: Int
    let thoughts: Int
    let failed: Int
    var width: CGFloat = 78
    var height: CGFloat = 6
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let segments: [(id: Int, count: Int, color: Color)] = [
            (0, edits, AngelPalette.mint(scheme)),
            (1, commands, AngelPalette.cerulean(scheme)),
            (2, inspects, AngelPalette.muted(scheme)),
            (3, thoughts, AngelPalette.lavender(scheme)),
            (4, failed, AngelPalette.crimson(scheme)),
        ].filter { $0.count > 0 }

        let total = max(1, segments.reduce(0) { $0 + $1.count })
        let gap: CGFloat = 2
        let usable = max(8, width - gap * CGFloat(max(0, segments.count - 1)))

        HStack(spacing: gap) {
            ForEach(Array(segments.enumerated()), id: \.element.id) { index, seg in
                let isLast = index + 1 == segments.count
                let segWidth: CGFloat = isLast
                    ? max(4, usable - segments.prefix(index).reduce(0) {
                        $0 + max(4, (usable * CGFloat($1.count) / CGFloat(total)).rounded())
                    })
                    : max(4, (usable * CGFloat(seg.count) / CGFloat(total)).rounded())
                Rectangle()
                    .fill(seg.color)
                    .frame(width: max(4, segWidth), height: height)
            }
        }
        .frame(width: width, height: height, alignment: .leading)
        .accessibilityHidden(true)
    }
}

// MARK: - Crystal Pixel Glass Chrome & Tags

/// Luminous crystal-glass panel tuned to fuse seamlessly with iOS 26 Liquid
/// Glass toolbars while framing crisp pixel glyphs and monospaced typography:
/// continuous rounded corners, translucent tinted fill, whisper-soft top
/// inner sheen, and a directional specular glass rim stroke (1 GPU pass, 120fps).
struct PixelPanelModifier: ViewModifier {
    var fill: Color? = nil
    var border: Color? = nil
    var corner: CGFloat = 14
    var shadowOffset: CGFloat = 0
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        // Lift legacy tight radii (3..6pt) into our continuous glass family so
        // every surface harmonizes cleanly with Liquid Glass chrome.
        let resolvedCorner: CGFloat = corner <= 3 ? 8 : max(12, corner)
        let shape = RoundedRectangle(cornerRadius: resolvedCorner, style: .continuous)
        let baseFill = fill ?? AngelPalette.surface(scheme)
        let glassFill = baseFill.opacity(scheme == .dark ? 0.68 : 0.78)
        let rimGradient: LinearGradient = if let border {
            LinearGradient(
                colors: [
                    AngelPalette.glassRimTop(scheme),
                    border.opacity(scheme == .dark ? 0.72 : 0.62),
                    border.opacity(scheme == .dark ? 0.34 : 0.38),
                ],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )
        } else {
            LinearGradient(
                colors: [
                    AngelPalette.glassRimTop(scheme),
                    AngelPalette.border(scheme).opacity(scheme == .dark ? 0.52 : 0.45),
                    AngelPalette.glassRimBottom(scheme),
                ],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )
        }

        content
            .background {
                ZStack {
                    shape.fill(glassFill)
                    shape.fill(
                        LinearGradient(
                            stops: [
                                .init(color: AngelPalette.glassSheenTop(scheme), location: 0.0),
                                .init(color: .clear, location: 0.55),
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                }
            }
            .overlay {
                shape.strokeBorder(rimGradient, lineWidth: 1)
            }
    }
}

extension View {
    func pixelPanel(
        fill: Color? = nil,
        border: Color? = nil,
        corner: CGFloat = 14,
        shadowOffset: CGFloat = 0
    ) -> some View {
        modifier(PixelPanelModifier(fill: fill, border: border, corner: corner, shadowOffset: shadowOffset))
    }
}

/// Compact monospaced crystal tag with translucent tint and luminous rim.
struct PixelTag: View {
    let text: String
    var glyph: PixelGlyph? = nil
    var tint: Color? = nil
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let color = tint ?? AngelPalette.lavender(scheme)
        let shape = RoundedRectangle(cornerRadius: 6, style: .continuous)
        HStack(spacing: 4) {
            if let glyph {
                PixelIcon(glyph: glyph, size: 9, color: color)
            }
            Text(text.uppercased())
                .font(AngelFont.tag(9.5))
                .tracking(0.6)
                .foregroundStyle(color)
                .lineLimit(1)
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(color.opacity(scheme == .dark ? 0.16 : 0.11), in: shape)
        .overlay(
            shape.strokeBorder(
                LinearGradient(
                    colors: [
                        color.opacity(scheme == .dark ? 0.58 : 0.45),
                        color.opacity(scheme == .dark ? 0.24 : 0.22),
                    ],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                ),
                lineWidth: 0.75
            )
        )
        .fixedSize(horizontal: true, vertical: false)
        .accessibilityElement(children: .combine)
    }
}

// MARK: - Retro Pixel Glass List Styling

/// Styles a SwiftUI `List` onto a subtle twilight atmospheric wash so
/// translucent crystal cards and Liquid Glass navigation/tool bars share
/// one luminous atmosphere while keeping native swipe actions, pull-to-refresh,
/// and search.
struct PixelListCanvasModifier: ViewModifier {
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .background(AngelPalette.canvasGradient(scheme).ignoresSafeArea())
    }
}

/// Wraps a `List` row inside a luminous crystal-glass card with crisp pixel
/// iconography and zero stock iOS table chrome.
struct PixelListRowModifier: ViewModifier {
    var fill: Color? = nil
    var border: Color? = nil
    var corner: CGFloat = 14
    var shadowOffset: CGFloat = 0
    var horizontalPadding: CGFloat = 14
    var verticalPadding: CGFloat = 12
    var rowInsets: EdgeInsets = EdgeInsets(top: 5, leading: 14, bottom: 5, trailing: 14)
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, horizontalPadding)
            .padding(.vertical, verticalPadding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .pixelPanel(
                fill: fill ?? AngelPalette.surface(scheme),
                border: border,
                corner: corner,
                shadowOffset: shadowOffset
            )
            .listRowInsets(rowInsets)
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
    }
}

/// Transparent inset modifier for rows that already draw their own `.pixelPanel`
/// card (such as `LibraryHostCard`, `LibraryEmptyCard`, or custom action grids).
struct PixelPlainRowModifier: ViewModifier {
    var rowInsets: EdgeInsets = EdgeInsets(top: 4, leading: 14, bottom: 4, trailing: 14)

    func body(content: Content) -> some View {
        content
            .listRowInsets(rowInsets)
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
    }
}

/// Crisp monospaced section header strip for pixel-styled `List`s.
struct PixelListSectionHeader: View {
    let title: String
    var glyph: PixelGlyph = .star4
    var count: Int? = nil
    var tint: Color? = nil
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let accent = tint ?? AngelPalette.lavender(scheme)
        HStack(spacing: 6) {
            PixelIcon(glyph: glyph, size: 10, color: accent)
            Text(title.uppercased())
                .font(AngelFont.tag(10.5))
                .tracking(1.0)
                .foregroundStyle(AngelPalette.muted(scheme))
            Spacer(minLength: 8)
            if let count {
                PixelTag(text: "\(count)", tint: accent)
            }
        }
        .padding(.vertical, 3)
        .textCase(nil)
    }
}

/// Monospaced footer note for pixel-styled `List` sections.
struct PixelListFooter: View {
    let text: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Text(text)
            .font(AngelFont.mono(size: 11))
            .foregroundStyle(AngelPalette.muted(scheme))
            .fixedSize(horizontal: false, vertical: true)
            .padding(.top, 2)
    }
}

extension View {
    func pixelListCanvas() -> some View {
        modifier(PixelListCanvasModifier())
    }

    func pixelListRow(
        fill: Color? = nil,
        border: Color? = nil,
        corner: CGFloat = 14,
        shadowOffset: CGFloat = 0,
        horizontalPadding: CGFloat = 14,
        verticalPadding: CGFloat = 12,
        rowInsets: EdgeInsets = EdgeInsets(top: 5, leading: 14, bottom: 5, trailing: 14)
    ) -> some View {
        modifier(PixelListRowModifier(
            fill: fill,
            border: border,
            corner: corner,
            shadowOffset: shadowOffset,
            horizontalPadding: horizontalPadding,
            verticalPadding: verticalPadding,
            rowInsets: rowInsets
        ))
    }

    func pixelPlainRow(
        rowInsets: EdgeInsets = EdgeInsets(top: 4, leading: 14, bottom: 4, trailing: 14)
    ) -> some View {
        modifier(PixelPlainRowModifier(rowInsets: rowInsets))
    }
}

// MARK: - Vibe Picker Menu (Shared across Library, Chat & Terminal)

/// Inline menu section letting the user dial Celeste's retro pixel/CRT vibe.
struct VibePickerSection: View {
    @ObservedObject private var vibe = CelesteVibe.shared

    var body: some View {
        Section("Visual Vibe") {
            Picker("Visual Vibe", selection: $vibe.preset) {
                ForEach(CelesteVibePreset.allCases) { preset in
                    Label(preset.title, systemImage: symbol(for: preset))
                        .tag(preset)
                }
            }
            Toggle(isOn: $vibe.tiltParallax) {
                Label("Halo Tilt Parallax", systemImage: "gyroscope")
            }
        }
    }

    private func symbol(for preset: CelesteVibePreset) -> String {
        switch preset {
        case .clean: "sparkle"
        case .angelcore: "sparkles"
        case .fullCRT: "tv"
        }
    }
}
