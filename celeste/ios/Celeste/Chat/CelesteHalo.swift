import MetalKit
import SwiftUI

/// Seven halo phases. Raw values are shared with `HaloUniforms.mood` and the
/// `mood` checks in Halo.metal: 0 idle, 1 thinking, 2 tool, 3 streaming,
/// 4 compacting, 5 approval, 6 error.
enum HaloMood: Int, Equatable, CaseIterable {
    case idle, thinking, tool, streaming, compacting, approval, error

    /// Luminous dark-mode palette (also the legacy default used by accents).
    var palette: (base: Color, pearl: Color, glint: Color) {
        palette(dark: true)
    }

    /// Mood palette tuned per appearance: luminous midnight-lavender / pearl /
    /// champagne-gold on `#0B0713`, and deeper saturated violet / rose /
    /// cerulean watercolor on `#F7F3FC` parchment so it never washes to white.
    func palette(dark: Bool) -> (base: Color, pearl: Color, glint: Color) {
        typealias Triple = (Double, Double, Double)
        let values: (base: Triple, pearl: Triple, glint: Triple)
        switch self {
        case .idle:
            values = dark
                ? ((0.52, 0.38, 0.78), (0.93, 0.72, 0.88), (0.99, 0.94, 1.00))
                : ((0.43, 0.24, 0.68), (0.76, 0.30, 0.58), (0.34, 0.15, 0.54))
        case .thinking:
            values = dark
                ? ((0.50, 0.32, 0.86), (0.82, 0.78, 1.00), (0.72, 0.94, 1.00))
                : ((0.30, 0.26, 0.72), (0.22, 0.44, 0.78), (0.10, 0.32, 0.62))
        case .tool:
            values = dark
                ? ((0.28, 0.62, 0.92), (0.66, 0.60, 0.96), (0.72, 0.98, 0.88))
                : ((0.14, 0.45, 0.75), (0.36, 0.28, 0.72), (0.10, 0.52, 0.32))
        case .streaming:
            values = dark
                ? ((0.86, 0.58, 0.86), (0.80, 0.92, 1.00), (1.00, 0.97, 1.00))
                : ((0.72, 0.24, 0.56), (0.20, 0.46, 0.78), (0.44, 0.14, 0.52))
        case .compacting:
            values = dark
                ? ((0.46, 0.28, 0.70), (0.74, 0.66, 0.94), (0.90, 0.90, 1.00))
                : ((0.34, 0.20, 0.60), (0.48, 0.36, 0.74), (0.22, 0.12, 0.46))
        case .approval:
            values = dark
                ? ((0.94, 0.68, 0.30), (0.96, 0.58, 0.52), (1.00, 0.94, 0.78))
                : ((0.69, 0.46, 0.07), (0.78, 0.32, 0.22), (0.50, 0.28, 0.03))
        case .error:
            values = dark
                ? ((0.86, 0.22, 0.36), (0.95, 0.45, 0.54), (1.00, 0.82, 0.86))
                : ((0.79, 0.17, 0.28), (0.84, 0.32, 0.42), (0.58, 0.07, 0.18))
        }
        func color(_ value: Triple) -> Color {
            Color(red: value.0, green: value.1, blue: value.2)
        }
        return (color(values.base), color(values.pearl), color(values.glint))
    }
}

extension ChatTranscript {
    func haloMood(connection: ChatConnectionPhase) -> HaloMood {
        if hasPendingApproval { return .approval }
        if case .failed = connection { return .error }
        if case .error = entries.last { return .error }
        if case .compaction(let row) = entries.last, row.isRunning { return .compacting }
        if live.reasoningRequested && live.text.isEmpty { return .thinking }
        if !live.text.isEmpty { return .streaming }
        guard active else { return .idle }
        if !live.reasoning.isEmpty { return .thinking }
        if !live.toolDrafts.isEmpty { return .tool }
        for entry in entries.reversed() {
            if case .user = entry { break }
            if case .tool(let tool) = entry, tool.status.isActive { return .tool }
        }
        return .thinking
    }
}

/// The two rates, dt cap, last non-idle phase and sleep threshold are from
/// Bed's sync_halos. Fade the *uniform*, not view opacity: it drives dithering.
///
/// When `idleFloor > 0` (Angelcore / Full CRT presets) the halo keeps breathing
/// at the resting shimmer instead of sleeping; the phase stays on the last
/// active mood while fading down, then hands off to `.idle` near the floor.
struct HaloEnvelope {
    private(set) var phase = HaloMood.thinking
    private(set) var intensity: Float = 0

    mutating func step(_ mood: HaloMood, elapsed: Float, reduced: Bool, idleFloor: Float = 0) {
        let floor = min(max(idleFloor, 0), 1)
        if reduced {
            // Freeze at a single crisp static frame: active moods full, idle
            // at the preset's resting floor (zero for Clean, which sleeps).
            if mood == .idle {
                phase = .idle
                intensity = floor
            } else {
                phase = mood
                intensity = 1
            }
            return
        }
        if mood != .idle { phase = mood }
        let target: Float = mood == .idle ? floor : 1
        let rate: Float = target > intensity ? 5.5 : 3.2
        let dt = min(max(elapsed, 0), 0.1)
        intensity += (target - intensity) * (1 - exp(-rate * dt))
        if mood == .idle {
            if intensity <= floor + 0.02 { phase = .idle }
            if abs(intensity - floor) < 0.002 {
                intensity = floor
                phase = .idle
            }
        } else if abs(intensity - 1) < 0.002 {
            intensity = 1
        }
    }
}

/// Layout matches HaloUniforms in Halo.metal (96 bytes, 16-byte alignment).
/// Bed sends linear, not sRGB, colors to the shader, then encodes the render
/// target as sRGB.
struct HaloUniforms {
    var resolution: SIMD2<Float>       // offset 0
    var time: Float                    // offset 8
    var intensity: Float               // offset 12
    var mood: Float                    // offset 16
    var scale: Float                   // offset 20
    var isDark: Float                  // offset 24
    var haloScale: Float               // offset 28
    var tilt: SIMD2<Float>             // offset 32
    var padding = SIMD2<Float>.zero    // offset 40
    var base: SIMD4<Float>             // offset 48
    var pearl: SIMD4<Float>            // offset 64
    var glint: SIMD4<Float>            // offset 80

    init(size: CGSize, time: Float, intensity: Float, phase: HaloMood, scale: Float,
         isDark: Bool = true, haloScale: Float = 1, tilt: SIMD2<Float> = .zero) {
        func linear(_ color: Color) -> SIMD4<Float> {
            let value = color.resolve(in: EnvironmentValues())
            return SIMD4(value.linearRed, value.linearGreen, value.linearBlue, 1)
        }
        resolution = SIMD2(Float(size.width), Float(size.height))
        self.time = time
        self.intensity = intensity
        mood = Float(phase.rawValue)
        self.scale = scale
        self.isDark = isDark ? 1 : 0
        self.haloScale = haloScale
        self.tilt = tilt
        let palette = phase.palette(dark: isDark)
        base = linear(palette.base)
        pearl = linear(palette.pearl)
        glint = linear(palette.glint)
    }
}

struct CelesteHaloView: UIViewRepresentable {
    let mood: HaloMood
    @ObservedObject private var vibe = CelesteVibe.shared
    @Environment(\.displayScale) private var scale
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.scenePhase) private var scene

    init(mood: HaloMood) {
        self.mood = mood
    }

    func makeCoordinator() -> HaloRenderer { HaloRenderer() }

    func makeUIView(context: Context) -> MTKView {
        let view = MTKView(frame: .zero, device: context.coordinator.device)
        view.colorPixelFormat = .bgra8Unorm_srgb
        view.preferredFramesPerSecond = 30
        view.isPaused = true
        view.isHidden = true
        view.isUserInteractionEnabled = false
        view.delegate = context.coordinator
        TiltTracker.shared.retain()
        return view
    }

    func updateUIView(_ view: MTKView, context: Context) {
        let dark = scheme == .dark
        let canvas = AngelPalette.canvas(scheme).resolve(in: EnvironmentValues())
        view.clearColor = MTLClearColorMake(
            Double(canvas.linearRed), Double(canvas.linearGreen), Double(canvas.linearBlue), 1)
        let preset = vibe.preset
        context.coordinator.update(
            view,
            mood: mood,
            scale: Float(scale),
            reduced: reduced,
            active: scene == .active,
            isDark: dark,
            haloScale: preset.haloScale,
            idleFloor: preset.idleHaloFloor,
            tiltEnabled: !reduced && vibe.tiltParallax)
    }

    static func dismantleUIView(_ view: MTKView, coordinator: HaloRenderer) {
        view.isPaused = true
        view.delegate = nil
        TiltTracker.shared.release()
    }
}

/// Backwards-compatible name for existing `CelesteHalo(mood:)` call sites.
typealias CelesteHalo = CelesteHaloView

/// Process-wide Metal device, command queue, and compiled halo render pipelines.
/// Compiling Metal pipelines once avoids main-thread stalls every time a chat
/// thread slides onto the navigation stack.
@MainActor
private final class HaloMetalResources {
    static let shared = HaloMetalResources()

    let device: MTLDevice?
    let queue: MTLCommandQueue?
    let haloPass: MTLRenderPipelineState?
    let displayPass: MTLRenderPipelineState?

    private init() {
        let device = MTLCreateSystemDefaultDevice()
        self.device = device
        guard let device, let library = device.makeDefaultLibrary() else {
            self.queue = nil
            self.haloPass = nil
            self.displayPass = nil
            return
        }
        self.queue = device.makeCommandQueue()
        let descriptor = MTLRenderPipelineDescriptor()
        descriptor.vertexFunction = library.makeFunction(name: "halo_vs")
        descriptor.fragmentFunction = library.makeFunction(name: "halo_fs")
        let output = descriptor.colorAttachments[0]!
        output.pixelFormat = .rgba8Unorm_srgb
        var builtHalo: MTLRenderPipelineState?
        var builtDisplay: MTLRenderPipelineState?
        do {
            builtHalo = try device.makeRenderPipelineState(descriptor: descriptor)
            descriptor.fragmentFunction = library.makeFunction(name: "presentHalo")
            output.pixelFormat = .bgra8Unorm_srgb
            output.isBlendingEnabled = true
            output.sourceRGBBlendFactor = .one
            output.destinationRGBBlendFactor = .oneMinusSourceAlpha
            output.sourceAlphaBlendFactor = .one
            output.destinationAlphaBlendFactor = .oneMinusSourceAlpha
            builtDisplay = try device.makeRenderPipelineState(descriptor: descriptor)
        } catch {
            assertionFailure("Halo pipeline: \(error)")
        }
        self.haloPass = builtHalo
        self.displayPass = builtDisplay
    }
}

@MainActor
final class HaloRenderer: NSObject, MTKViewDelegate {
    private let resources = HaloMetalResources.shared
    var device: MTLDevice? { resources.device }
    private var queue: MTLCommandQueue? { resources.queue }
    private var haloPass: MTLRenderPipelineState? { resources.haloPass }
    private var displayPass: MTLRenderPipelineState? { resources.displayPass }
    private var texture: MTLTexture?
    private var envelope = HaloEnvelope()
    private var mood = HaloMood.idle
    private var reduced = false
    private var scale: Float = 1
    private var isDark = true
    private var haloScale: Float = 1
    private var idleFloor: Float = 0
    private var tiltEnabled = true
    private var background = SIMD4<Float>(0, 0, 0, 1)
    private var previous = CACurrentMediaTime()
    private var lastReducedSignature: ReducedSignature?
    private static let start = CACurrentMediaTime()

    private struct ReducedSignature: Equatable {
        var mood: HaloMood
        var isDark: Bool
        var haloScale: Float
        var idleFloor: Float
        var scale: Float
        var width: Int
        var height: Int
    }

    override init() {
        super.init()
    }

    func update(_ view: MTKView, mood: HaloMood, scale: Float, reduced: Bool, active: Bool,
                isDark: Bool, haloScale: Float, idleFloor: Float, tiltEnabled: Bool) {
        self.mood = mood
        self.scale = max(1, scale)
        self.reduced = reduced
        self.isDark = isDark
        self.haloScale = haloScale
        self.idleFloor = min(max(idleFloor, 0), 1)
        self.tiltEnabled = tiltEnabled
        let canvas = AngelPalette.canvas(isDark ? .dark : .light).resolve(in: EnvironmentValues())
        self.background = SIMD4(
            Float(canvas.linearRed), Float(canvas.linearGreen), Float(canvas.linearBlue), 1)
        if reduced {
            envelope.step(mood, elapsed: 0, reduced: true, idleFloor: self.idleFloor)
        }
        let hasPipeline = displayPass != nil
        let visible = active && hasPipeline
            && (mood != .idle || envelope.intensity > 0.002 || self.idleFloor > 0)
        view.isHidden = !visible
        if reduced {
            // Draw one crisp static frame at time 0 when anything changes, then
            // stay paused until the next change.
            view.enableSetNeedsDisplay = true
            view.isPaused = true
            guard visible else {
                lastReducedSignature = nil
                return
            }
            let size = view.drawableSize
            let signature = ReducedSignature(
                mood: mood,
                isDark: isDark,
                haloScale: haloScale,
                idleFloor: self.idleFloor,
                scale: self.scale,
                width: Int(size.width),
                height: Int(size.height))
            if signature != lastReducedSignature {
                lastReducedSignature = signature
                view.setNeedsDisplay()
            }
        } else {
            view.enableSetNeedsDisplay = false
            // Battery-friendly cadence: calm idle shimmer vs. active work.
            view.preferredFramesPerSecond = mood == .idle ? 20 : 30
            view.isPaused = !visible
            // Re-entering Reduce Motion must draw a fresh time-zero frame.
            lastReducedSignature = nil
        }
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        texture = nil
        lastReducedSignature = nil
        if reduced && !view.isHidden { view.setNeedsDisplay() }
    }

    func draw(in view: MTKView) {
        guard !view.isHidden, let device, let haloPass, let displayPass else { return }
        let now = CACurrentMediaTime()
        if !reduced {
            let elapsed = Float(now - previous)
            previous = now
            envelope.step(mood, elapsed: elapsed, reduced: false, idleFloor: idleFloor)
        } else {
            previous = now
        }
        // Clean preset (idleFloor == 0): sleep completely once faded out.
        if mood == .idle && idleFloor <= 0 && envelope.intensity <= 0.002 {
            view.isPaused = true
            view.isHidden = true
            texture = nil
            return
        }
        let size = view.drawableSize
        guard size.width >= 1, size.height >= 1 else { return }
        if texture == nil {
            let desc = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba8Unorm_srgb,
                width: min(max(64, Int(size.width)), 1920), height: min(max(32, Int(size.height)), 1280), mipmapped: false)
            desc.storageMode = .private
            desc.usage = [.renderTarget, .shaderRead]
            texture = device.makeTexture(descriptor: desc)
        }
        guard let texture, let command = queue?.makeCommandBuffer() else { return }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0)
        pass.colorAttachments[0].storeAction = .store
        guard let band = command.makeRenderCommandEncoder(descriptor: pass) else { return }
        let liveTilt = tiltEnabled ? TiltTracker.shared.offset : .zero
        var params = HaloUniforms(
            size: CGSize(width: texture.width, height: texture.height),
            time: reduced ? 0 : Float((now - Self.start).truncatingRemainder(dividingBy: 3600)),
            intensity: envelope.intensity,
            phase: envelope.phase,
            scale: scale,
            isDark: isDark,
            haloScale: haloScale,
            tilt: liveTilt)
        band.setRenderPipelineState(haloPass)
        band.setFragmentBytes(&params, length: MemoryLayout<HaloUniforms>.stride, index: 0)
        band.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        band.endEncoding()
        guard let target = view.currentRenderPassDescriptor, let drawable = view.currentDrawable,
              let display = command.makeRenderCommandEncoder(descriptor: target) else { return }
        display.setRenderPipelineState(displayPass)
        display.setFragmentTexture(texture, index: 0)
        var backdrop = background
        display.setFragmentBytes(&backdrop, length: MemoryLayout<SIMD4<Float>>.stride, index: 0)
        display.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        display.endEncoding()
        command.present(drawable)
        command.commit()
    }
}
