import SwiftUI
#if canImport(UIKit)
import UIKit
typealias PlatformImage = UIImage
#elseif canImport(AppKit)
import AppKit
typealias PlatformImage = NSImage
#endif

// Small SwiftUI/platform helpers shared by the chat views.

extension Image {
    init(platformImage: PlatformImage) {
        #if canImport(UIKit)
        self.init(uiImage: platformImage)
        #else
        self.init(nsImage: platformImage)
        #endif
    }
}

/// Decodes attachment bytes once per image so streaming updates elsewhere in
/// the transcript don't re-decode user photos on every token.
@MainActor
enum ChatImageCache {
    private static let cache: NSCache<NSString, PlatformImage> = {
        let cache = NSCache<NSString, PlatformImage>()
        cache.countLimit = 24
        return cache
    }()

    static func image(for attachment: ChatAttachment) -> PlatformImage? {
        guard attachment.isImage, !attachment.data.isEmpty else { return nil }
        let key = cacheKey(for: attachment.data) as NSString
        if let cached = cache.object(forKey: key) { return cached }
        guard let image = PlatformImage(data: attachment.data) else { return nil }
        cache.setObject(image, forKey: key, cost: attachment.data.count)
        return image
    }

    private static func cacheKey(for data: Data) -> String {
        let head = data.prefix(48).base64EncodedString()
        let tail = data.suffix(24).base64EncodedString()
        return "\(data.count)-\(head)-\(tail)"
    }
}

/// The little Celeste sparkle emblem used beside assistant output.
/// Renders the pixel-art winged star + golden halo crest; pass
/// `isAnimating: true` while a turn is active to flutter its wings.
struct CelesteMark: View {
    var size: CGFloat = 18
    var isAnimating: Bool = false

    var body: some View {
        AnimatedCelesteMark(size: size, isAnimating: isAnimating)
    }
}

/// Three stepped pixel diamonds (`◇ ◆ ◇`) pulsing in lavender, rose and gold
/// on a crisp ~6fps clock while a turn is working without output.
struct TypingDots: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 6.0, paused: reduceMotion)) { context in
            let tick = reduceMotion
                ? 0
                : Int(context.date.timeIntervalSinceReferenceDate * 6.0)
            HStack(spacing: 3) {
                ForEach(0..<3, id: \.self) { index in
                    let filled = reduceMotion
                        ? index == 1
                        : (tick + index) % 3 == 0
                    PixelDiamond(color: diamondColor(index), filled: filled)
                        .frame(width: 7, height: 7)
                }
            }
        }
        .accessibilityHidden(true)
    }

    private func diamondColor(_ index: Int) -> Color {
        switch index {
        case 0: AngelPalette.lavender(colorScheme)
        case 1: AngelPalette.rose(colorScheme)
        default: AngelPalette.gold(colorScheme)
        }
    }
}

/// A single crisp 7×7 pixel diamond, filled (`◆`) or hollow (`◇`).
private struct PixelDiamond: View {
    let color: Color
    let filled: Bool

    private static let filledRows = [
        "...#...",
        "..###..",
        ".#####.",
        "#######",
        ".#####.",
        "..###..",
        "...#...",
    ]

    private static let outlineRows = [
        "...#...",
        "..#.#..",
        ".#...#.",
        "#.....#",
        ".#...#.",
        "..#.#..",
        "...#...",
    ]

    var body: some View {
        Canvas(opaque: false, colorMode: .nonLinear, rendersAsynchronously: false) { context, size in
            let rows = filled ? Self.filledRows : Self.outlineRows
            let count = CGFloat(rows.count)
            let stepX = size.width / count
            let stepY = size.height / count
            let shading = GraphicsContext.Shading.color(color.opacity(filled ? 1.0 : 0.62))
            for (y, row) in rows.enumerated() {
                for (x, ch) in row.enumerated() where ch == "#" {
                    let rect = CGRect(
                        x: floor(CGFloat(x) * stepX),
                        y: floor(CGFloat(y) * stepY),
                        width: ceil(stepX),
                        height: ceil(stepY)
                    )
                    context.fill(Path(rect), with: shading)
                }
            }
        }
    }
}
