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
struct CelesteMark: View {
    var size: CGFloat = 18

    var body: some View {
        Image("Orbit")
            .resizable().scaledToFit()
            .frame(width: size, height: size)
            .clipShape(.rect(cornerRadius: size * 0.28, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// Three softly pulsing dots shown while a turn is working without output.
struct TypingDots: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var animating = false

    var body: some View {
        HStack(spacing: 3) {
            ForEach(0..<3, id: \.self) { index in
                Circle()
                    .fill(Color.secondary)
                    .frame(width: 4.5, height: 4.5)
                    .opacity(animating ? 0.25 : 0.9)
                    .scaleEffect(animating ? 0.72 : 1.0)
                    .animation(
                        reduceMotion
                            ? nil
                            : .easeInOut(duration: 0.55)
                                .repeatForever(autoreverses: true)
                                .delay(Double(index) * 0.16),
                        value: animating)
            }
        }
        .onAppear { animating = true }
        .accessibilityHidden(true)
    }
}
