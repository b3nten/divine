import Combine
import os
import SwiftUI
#if canImport(CoreMotion) && os(iOS)
import CoreMotion
#endif
#if canImport(UIKit)
import UIKit
#endif

// MARK: - Vibe presets (retro pixel angelcore & CRT intensity)

/// Controls how strongly Celeste applies retro pixel shaders and CRT effects.
/// Mirrors bEd's Screen Effects philosophy in a mobile-friendly 3-step dial.
enum CelesteVibePreset: String, CaseIterable, Identifiable, Sendable {
    case clean
    case angelcore
    case fullCRT

    var id: String { rawValue }

    var title: String {
        switch self {
        case .clean: "Clean"
        case .angelcore: "Angelcore"
        case .fullCRT: "Full CRT"
        }
    }

    var subtitle: String {
        switch self {
        case .clean: "Quiet halo, no CRT pass"
        case .angelcore: "Pixel dither, holofoil & soft CRT"
        case .fullCRT: "Max dither, scanlines, bloom & curve"
        }
    }

    /// Multiplier for active halo intensity in `Halo.metal`.
    var haloScale: Float {
        switch self {
        case .clean: 0.55
        case .angelcore: 1.0
        case .fullCRT: 1.25
        }
    }

    /// Resting idle halo floor. Matches bEd's Celeste chats: the transcript
    /// halo only illuminates while a turn is actively running and fades to
    /// sleep when idle.
    var idleHaloFloor: Float {
        0.0
    }

    /// Holofoil intensity for floating tool docks and pixel chrome.
    var holofoilIntensity: Float {
        switch self {
        case .clean: 0.35
        case .angelcore: 1.0
        case .fullCRT: 1.35
        }
    }

    /// Terminal CRT overlay parameters (adapted from bEd's `bed/visuals/effects.wesl`).
    var crtEnabled: Bool { self != .clean }

    var crtScanlines: Float {
        switch self {
        case .clean: 0.0
        case .angelcore: 0.22
        case .fullCRT: 0.42
        }
    }

    var crtBloom: Float {
        switch self {
        case .clean: 0.0
        case .angelcore: 0.16
        case .fullCRT: 0.30
        }
    }

    var crtVignette: Float {
        switch self {
        case .clean: 0.0
        case .angelcore: 0.20
        case .fullCRT: 0.38
        }
    }

    var crtCurvature: Float {
        switch self {
        case .clean: 0.0
        case .angelcore: 0.0
        case .fullCRT: 0.14
        }
    }

    var crtNoise: Float {
        switch self {
        case .clean: 0.0
        case .angelcore: 0.025
        case .fullCRT: 0.055
        }
    }
}

/// Shared observable aesthetic configuration persisted in UserDefaults.
@MainActor
final class CelesteVibe: ObservableObject {
    static let shared = CelesteVibe()

    private static let presetKey = "celeste.vibe.preset.v1"
    private static let parallaxKey = "celeste.vibe.parallax.v1"

    @Published var preset: CelesteVibePreset {
        didSet { UserDefaults.standard.set(preset.rawValue, forKey: Self.presetKey) }
    }

    @Published var tiltParallax: Bool {
        didSet { UserDefaults.standard.set(tiltParallax, forKey: Self.parallaxKey) }
    }

    init() {
        let raw = UserDefaults.standard.string(forKey: Self.presetKey)
        self.preset = raw.flatMap(CelesteVibePreset.init(rawValue:)) ?? .angelcore
        if UserDefaults.standard.object(forKey: Self.parallaxKey) == nil {
            self.tiltParallax = true
        } else {
            self.tiltParallax = UserDefaults.standard.bool(forKey: Self.parallaxKey)
        }
    }
}

// MARK: - Retro Pixel Angelcore Palette

/// Semantic color tokens calibrated for both midnight-plum dark mode and
/// warm pearl-parchment light mode.
enum AngelPalette {
    // Canvas & surfaces
    static func canvas(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.043, green: 0.027, blue: 0.075)   // #0B0713 midnight plum
            : Color(red: 0.969, green: 0.953, blue: 0.988)   // #F7F3FC pearl parchment
    }

    static func surface(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.082, green: 0.055, blue: 0.133)   // #150E22 twilight surface
            : Color(red: 1.000, green: 0.992, blue: 1.000)   // #FFFDFF snow pearl
    }

    static func recessed(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.114, green: 0.078, blue: 0.180)   // #1D142E deep velvet
            : Color(red: 0.937, green: 0.910, blue: 0.969)   // #EFE8F7 soft lilac paper
    }

    static func border(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.255, green: 0.188, blue: 0.376)   // #413060 crisp pixel violet
            : Color(red: 0.788, green: 0.714, blue: 0.875)   // #C9B6DF lilac frame
    }

    static func bevelHighlight(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.86, green: 0.76, blue: 0.98).opacity(0.22)
            : Color.white.opacity(0.90)
    }

    static func pixelShadow(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color.black.opacity(0.72)
            : Color(red: 0.36, green: 0.22, blue: 0.52).opacity(0.24)
    }

    // Crystal glass-fusion tokens (bridges pixel surfaces with iOS 26 Liquid Glass)
    static func canvasAura(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.118, green: 0.067, blue: 0.212)   // #1E1136 deep twilight amethyst
            : Color(red: 0.925, green: 0.890, blue: 0.980)   // #ECE3FA pearl lilac mist
    }

    static func glassSheenTop(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.92, green: 0.86, blue: 1.00).opacity(0.085)
            : Color.white.opacity(0.68)
    }

    static func glassRimTop(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.92, green: 0.85, blue: 1.00).opacity(0.28)
            : Color.white.opacity(0.95)
    }

    static func glassRimBottom(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.45, green: 0.33, blue: 0.65).opacity(0.22)
            : Color(red: 0.58, green: 0.46, blue: 0.76).opacity(0.26)
    }

    /// Subtle static atmospheric gradient shared across list & chat canvases so
    /// translucent crystal cards and Liquid Glass chrome sit in one atmosphere.
    static func canvasGradient(_ scheme: ColorScheme) -> LinearGradient {
        LinearGradient(
            stops: [
                .init(color: canvasAura(scheme), location: 0.0),
                .init(color: canvas(scheme), location: 0.42),
                .init(color: canvas(scheme), location: 1.0),
            ],
            startPoint: .top,
            endPoint: .bottom
        )
    }

    // Core angelcore accents
    static func lavender(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.804, green: 0.627, blue: 0.980)   // #CDA0FA
            : Color(red: 0.431, green: 0.224, blue: 0.659)   // #6E39A8
    }

    static func rose(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.957, green: 0.643, blue: 0.800)   // #F4A4CC
            : Color(red: 0.733, green: 0.220, blue: 0.478)   // #BB387A
    }

    static func gold(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.976, green: 0.812, blue: 0.435)   // #F9CF6F
            : Color(red: 0.690, green: 0.459, blue: 0.067)   // #B07511
    }

    static func cerulean(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.490, green: 0.796, blue: 0.984)   // #7DCBFB
            : Color(red: 0.145, green: 0.451, blue: 0.745)   // #2573BE
    }

    static func mint(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.545, green: 0.902, blue: 0.722)   // #8BE6B8
            : Color(red: 0.114, green: 0.533, blue: 0.322)   // #1D8852
    }

    static func crimson(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.965, green: 0.435, blue: 0.525)   // #F66F86
            : Color(red: 0.788, green: 0.165, blue: 0.278)   // #C92A47
    }

    static func muted(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.620, green: 0.557, blue: 0.725)   // #9E8EB9
            : Color(red: 0.435, green: 0.369, blue: 0.525)   // #6F5E86
    }

    static func pearl(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.969, green: 0.937, blue: 1.000)   // #F7EFFF
            : Color(red: 0.153, green: 0.106, blue: 0.227)   // #271B3A deep ink
    }

    /// Adaptive UIColor helper for UIKit / List backgrounds.
    #if canImport(UIKit)
    static var uiCanvas: UIColor {
        UIColor { traits in
            traits.userInterfaceStyle == .dark
                ? UIColor(red: 0.043, green: 0.027, blue: 0.075, alpha: 1)
                : UIColor(red: 0.969, green: 0.953, blue: 0.988, alpha: 1)
        }
    }
    #endif
}

// MARK: - Typography

enum AngelFont {
    /// Crisp retro monospaced display voice for headings, titles and HUD counters.
    static func display(_ style: Font.TextStyle, weight: Font.Weight = .bold) -> Font {
        .system(style, design: .monospaced, weight: weight)
    }

    static func display(size: CGFloat, weight: Font.Weight = .bold) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }

    /// Clean monospaced face for paths, badges, tool rows, commands and code.
    static func mono(_ style: Font.TextStyle = .caption, weight: Font.Weight = .regular) -> Font {
        .system(style, design: .monospaced, weight: weight)
    }

    static func mono(size: CGFloat, weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }

    /// Crisp geometric sans (never `.rounded`) for comfortable long-form prose.
    static func body(_ style: Font.TextStyle = .body, weight: Font.Weight = .regular) -> Font {
        .system(style, design: .default, weight: weight)
    }

    static func body(size: CGFloat, weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .default)
    }

    /// Uppercase tracked micro-label used in tags, section strips and title bars.
    static func tag(_ size: CGFloat = 10) -> Font {
        .system(size: size, weight: .bold, design: .monospaced)
    }
}

// MARK: - Haptics

enum AngelHaptics {
    static func tap() {
        #if canImport(UIKit) && os(iOS)
        let generator = UIImpactFeedbackGenerator(style: .light)
        generator.impactOccurred(intensity: 0.65)
        #endif
    }

    static func tick() {
        #if canImport(UIKit) && os(iOS)
        let generator = UISelectionFeedbackGenerator()
        generator.selectionChanged()
        #endif
    }

    static func confirm() {
        #if canImport(UIKit) && os(iOS)
        let generator = UINotificationFeedbackGenerator()
        generator.notificationOccurred(.success)
        #endif
    }
}

// MARK: - Optional Tilt Parallax (CoreMotion)

/// Publishes smoothed normalized device tilt in `[-1, 1]` for holographic
/// halo and holofoil parallax. Intentionally NOT an `ObservableObject` so
/// CoreMotion updates run on a dedicated background queue and never trigger
/// SwiftUI view-tree invalidations; shaders read `TiltTracker.shared.offset`
/// lazily during their own draw ticks.
final class TiltTracker: @unchecked Sendable {
    static let shared = TiltTracker()

    private let state = OSAllocatedUnfairLock(initialState: SIMD2<Float>.zero)
    private var subscribers = 0

    var offset: SIMD2<Float> {
        state.withLock { $0 }
    }

    #if canImport(CoreMotion) && os(iOS)
    private let manager = CMMotionManager()
    private let motionQueue: OperationQueue = {
        let queue = OperationQueue()
        queue.name = "celeste.tilt-tracker"
        queue.maxConcurrentOperationCount = 1
        queue.qualityOfService = .utility
        return queue
    }()
    #endif

    @MainActor
    func retain() {
        subscribers += 1
        if subscribers == 1 { startIfPossible() }
    }

    @MainActor
    func release() {
        subscribers = max(0, subscribers - 1)
        if subscribers == 0 { stop() }
    }

    @MainActor
    private func startIfPossible() {
        #if canImport(CoreMotion) && os(iOS)
        guard CelesteVibe.shared.tiltParallax, manager.isDeviceMotionAvailable else {
            state.withLock { $0 = .zero }
            return
        }
        manager.deviceMotionUpdateInterval = 1.0 / 24.0
        manager.startDeviceMotionUpdates(to: motionQueue) { [weak self] motion, _ in
            guard let self, let motion else { return }
            // Clamp roll/pitch to a comfortable ±35° window and low-pass filter.
            let targetX = Float(max(-1.0, min(1.0, motion.attitude.roll / 0.6)))
            let targetY = Float(max(-1.0, min(1.0, (motion.attitude.pitch - 0.55) / 0.6)))
            let smooth: Float = 0.16
            self.state.withLock { current in
                current = SIMD2(
                    current.x + (targetX - current.x) * smooth,
                    current.y + (targetY - current.y) * smooth
                )
            }
        }
        #endif
    }

    @MainActor
    private func stop() {
        #if canImport(CoreMotion) && os(iOS)
        manager.stopDeviceMotionUpdates()
        #endif
        state.withLock { $0 = .zero }
    }
}
