import Metal
import SwiftUI

// MARK: - Metal Shader Availability Probe

enum AngelcoreShaderSupport {
    static let libraryFunctions: Set<String> = {
        guard let device = MTLCreateSystemDefaultDevice(),
              let library = device.makeDefaultLibrary()
        else { return [] }
        return Set(library.functionNames)
    }()

    static func has(_ name: String) -> Bool {
        libraryFunctions.contains(name)
    }
}

// MARK: - Pixel Holofoil Overlay (Floating Tool Docks)

/// Bayer-dithered iridescent angelcore holofoil shimmer.
/// Designed to sit inside native iOS 26 Liquid Glass capsules and hero cards
/// for a retro-pixel-inside-glass blend. Animates gently at 12fps by default
/// (pausing automatically when Reduce Motion is enabled).
struct PixelHolofoilOverlay: View {
    var cornerRadius: CGFloat = 26
    var capsule: Bool = false
    var intensityScale: Float = 1.0
    var animated: Bool = true
    @ObservedObject private var vibe = CelesteVibe.shared
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if AngelcoreShaderSupport.has("pixelHolofoil") {
            let shouldAnimate = animated && !reduceMotion
            GeometryReader { geo in
                if shouldAnimate {
                    TimelineView(.animation(minimumInterval: 1.0 / 12.0)) { context in
                        let time = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 300)
                        let tiltVec = vibe.tiltParallax ? TiltTracker.shared.offset : .zero
                        foilShape(size: geo.size, time: Float(time), tilt: tiltVec)
                    }
                } else {
                    foilShape(size: geo.size, time: 0, tilt: .zero)
                }
            }
            .onAppear { if shouldAnimate { TiltTracker.shared.retain() } }
            .onDisappear { if shouldAnimate { TiltTracker.shared.release() } }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    @ViewBuilder
    private func foilShape(size: CGSize, time: Float, tilt: SIMD2<Float>) -> some View {
        let shader = ShaderLibrary.pixelHolofoil(
            .float2(size.width, size.height),
            .float(time),
            .color(AngelPalette.lavender(scheme)),
            .color(AngelPalette.cerulean(scheme)),
            .color(AngelPalette.pearl(scheme)),
            .float(vibe.preset.holofoilIntensity * intensityScale * (scheme == .dark ? 1.0 : 0.80)),
            .float2(tilt.x, tilt.y)
        )
        if capsule {
            Capsule(style: .continuous)
                .fill(Color.white)
                .colorEffect(shader)
        } else {
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .fill(Color.white)
                .colorEffect(shader)
        }
    }
}

// MARK: - Full-Screen Pixel-Dithered Angelic Sky Backdrop

/// Bayer-dithered twilight sky with drifting pixel clouds, scanlines and
/// twinkling 4-point pixel stars. Used on PairView and privacy cover.
struct AngelicSkyBackdrop: View {
    var animated: Bool = true
    var intensity: Float = 1.0
    @ObservedObject private var vibe = CelesteVibe.shared
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if AngelcoreShaderSupport.has("angelicSky") {
            let paused = reduceMotion || !animated
            GeometryReader { geo in
                TimelineView(.animation(minimumInterval: 1.0 / 8.0, paused: paused)) { context in
                    let time = paused
                        ? 0.0
                        : context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 600)
                    let tiltVec = (paused || !vibe.tiltParallax) ? SIMD2<Float>.zero : TiltTracker.shared.offset
                    Rectangle()
                        .fill(AngelPalette.canvas(scheme))
                        .colorEffect(
                            ShaderLibrary.angelicSky(
                                .float2(geo.size.width, geo.size.height),
                                .float(Float(time)),
                                .float(scheme == .dark ? 1.0 : 0.0),
                                .float(intensity * vibe.preset.haloScale),
                                .float2(tiltVec.x, tiltVec.y)
                            )
                        )
                }
            }
            .onAppear { if animated { TiltTracker.shared.retain() } }
            .onDisappear { if animated { TiltTracker.shared.release() } }
            .ignoresSafeArea()
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        } else {
            AngelPalette.canvas(scheme)
                .ignoresSafeArea()
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }
}

// MARK: - Marching Gold Pixel Border Overlay (Approval Cards)

struct GoldPulseBorderOverlay: View {
    var cornerRadius: CGFloat = 5
    var borderWidth: CGFloat = 2.0
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if AngelcoreShaderSupport.has("goldPulseBorder") {
            GeometryReader { geo in
                TimelineView(.animation(minimumInterval: 1.0 / 12.0, paused: reduceMotion)) { context in
                    let time = reduceMotion
                        ? 0.0
                        : context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 300)
                    RoundedRectangle(cornerRadius: cornerRadius, style: .circular)
                        .fill(Color.white)
                        .colorEffect(
                            ShaderLibrary.goldPulseBorder(
                                .float2(geo.size.width, geo.size.height),
                                .float(Float(time)),
                                .color(AngelPalette.gold(scheme)),
                                .color(AngelPalette.pearl(scheme)),
                                .float(Float(borderWidth))
                            )
                        )
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: cornerRadius, style: .circular))
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        } else {
            RoundedRectangle(cornerRadius: cornerRadius, style: .circular)
                .strokeBorder(AngelPalette.gold(scheme), lineWidth: borderWidth)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }
}

// MARK: - Terminal CRT Glass Overlay Modifier

/// Overlays the `terminalCRTOverlay` Metal shader directly over the terminal
/// canvas without interfering with UIKit `UIKeyInput` responder or touch handling.
struct TerminalCRTEffectModifier: ViewModifier {
    @ObservedObject private var vibe = CelesteVibe.shared
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        let preset = vibe.preset
        content.overlay {
            if preset.crtEnabled && AngelcoreShaderSupport.has("terminalCRTOverlay") {
                GeometryReader { geo in
                    TimelineView(.animation(minimumInterval: 1.0 / 12.0, paused: reduceMotion)) { context in
                        let time = reduceMotion
                            ? 0.0
                            : context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 700)
                        Rectangle()
                            .fill(Color.white)
                            .colorEffect(
                                ShaderLibrary.terminalCRTOverlay(
                                    .float2(geo.size.width, geo.size.height),
                                    .float(Float(time)),
                                    .float(preset.crtScanlines),
                                    .float(preset.crtBloom),
                                    .float(preset.crtVignette),
                                    .float(preset.crtCurvature),
                                    .float(preset.crtNoise),
                                    .float(scheme == .dark ? 1.0 : 0.0)
                                )
                            )
                    }
                }
                .allowsHitTesting(false)
                .accessibilityHidden(true)
            }
        }
    }
}

extension View {
    func terminalCRTEffect() -> some View {
        modifier(TerminalCRTEffectModifier())
    }
}
