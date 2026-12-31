import MetalKit
import SwiftUI

/// Same phase ordering and sRGB triples as Bed's Celeste ambient panel.
enum HaloMood: Int, Equatable {
    case idle, thinking, tool, streaming, compacting, approval, error

    var palette: (base: Color, pearl: Color, glint: Color) {
        func rgb(_ r: Double, _ g: Double, _ b: Double) -> Color { Color(red: r, green: g, blue: b) }
        switch self {
        case .idle, .thinking:
            return (rgb(0.56, 0.31, 0.68), rgb(0.94, 0.78, 0.89), rgb(0.98, 0.94, 1))
        case .tool:
            return (rgb(0.32, 0.62, 0.88), rgb(0.68, 0.56, 0.92), rgb(0.88, 0.96, 1))
        case .streaming:
            return (rgb(0.84, 0.62, 0.84), rgb(0.82, 0.91, 0.99), rgb(1, 0.98, 1))
        case .compacting:
            return (rgb(0.45, 0.28, 0.62), rgb(0.76, 0.68, 0.92), rgb(0.92, 0.92, 0.98))
        case .approval:
            return (rgb(0.90, 0.64, 0.28), rgb(0.95, 0.56, 0.52), rgb(1, 0.94, 0.82))
        case .error:
            return (rgb(0.82, 0.22, 0.34), rgb(0.94, 0.44, 0.52), rgb(1, 0.82, 0.86))
        }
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
struct HaloEnvelope {
    private(set) var phase = HaloMood.thinking
    private(set) var intensity: Float = 0

    mutating func step(_ mood: HaloMood, elapsed: Float, reduced: Bool) {
        if mood != .idle { phase = mood }
        let target: Float = mood == .idle ? 0 : 1
        let rate: Float = target > intensity ? 5.5 : 3.2
        intensity += (target - intensity) * (1 - exp(-rate * min(max(elapsed, 0), 0.1)))
        if reduced || abs(target - intensity) < 0.002 { intensity = target }
    }
}

/// Layout matches Halo in Halo.metal (80 bytes). Bed sends linear, not sRGB,
/// colors to the shader, then encodes the render target as sRGB.
struct HaloUniforms {
    var resolution: SIMD2<Float>
    var time, intensity, mood, scale: Float
    var padding = SIMD2<Float>.zero
    var base, pearl, glint: SIMD4<Float>

    init(size: CGSize, time: Float, intensity: Float, phase: HaloMood, scale: Float) {
        func linear(_ color: Color) -> SIMD4<Float> {
            let value = color.resolve(in: EnvironmentValues())
            return SIMD4(value.linearRed, value.linearGreen, value.linearBlue, 1)
        }
        resolution = SIMD2(Float(size.width), Float(size.height))
        self.time = time
        self.intensity = intensity
        mood = Float(phase.rawValue)
        self.scale = scale
        let palette = phase.palette
        base = linear(palette.base)
        pearl = linear(palette.pearl)
        glint = linear(palette.glint)
    }
}

struct CelesteHalo: UIViewRepresentable {
    let mood: HaloMood
    @Environment(\.displayScale) private var scale
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.scenePhase) private var scene

    func makeCoordinator() -> HaloRenderer { HaloRenderer() }

    func makeUIView(context: Context) -> MTKView {
        let view = MTKView(frame: .zero, device: context.coordinator.device)
        view.colorPixelFormat = .bgra8Unorm_srgb
        view.preferredFramesPerSecond = 60
        view.isPaused = true
        view.isHidden = true
        view.isUserInteractionEnabled = false
        view.delegate = context.coordinator
        return view
    }

    func updateUIView(_ view: MTKView, context: Context) {
        view.clearColor = scheme == .dark ? MTLClearColorMake(0, 0, 0, 1) : MTLClearColorMake(1, 1, 1, 1)
        context.coordinator.update(view, mood: mood, scale: Float(scale), reduced: reduced, active: scene == .active)
    }

    static func dismantleUIView(_ view: MTKView, coordinator: HaloRenderer) {
        view.isPaused = true
        view.delegate = nil
    }
}

@MainActor
final class HaloRenderer: NSObject, MTKViewDelegate {
    let device = MTLCreateSystemDefaultDevice()
    private var queue: MTLCommandQueue?
    private var haloPass: MTLRenderPipelineState?
    private var displayPass: MTLRenderPipelineState?
    private var texture: MTLTexture?
    private var envelope = HaloEnvelope()
    private var mood = HaloMood.idle
    private var reduced = false
    private var scale: Float = 1
    private var previous = CACurrentMediaTime()
    private static let start = CACurrentMediaTime()

    override init() {
        super.init()
        guard let device, let library = device.makeDefaultLibrary() else { return }
        queue = device.makeCommandQueue()
        let descriptor = MTLRenderPipelineDescriptor()
        descriptor.vertexFunction = library.makeFunction(name: "halo_vertex")
        descriptor.fragmentFunction = library.makeFunction(name: "halo_fragment")
        let output = descriptor.colorAttachments[0]!
        output.pixelFormat = .rgba8Unorm_srgb
        do {
            haloPass = try device.makeRenderPipelineState(descriptor: descriptor)
            descriptor.fragmentFunction = library.makeFunction(name: "presentHalo")
            output.pixelFormat = .bgra8Unorm_srgb
            output.isBlendingEnabled = true
            output.sourceRGBBlendFactor = .one
            output.destinationRGBBlendFactor = .oneMinusSourceAlpha
            output.sourceAlphaBlendFactor = .one
            output.destinationAlphaBlendFactor = .oneMinusSourceAlpha
            displayPass = try device.makeRenderPipelineState(descriptor: descriptor)
        } catch {
            assertionFailure("Halo pipeline: \(error)")
        }
    }

    func update(_ view: MTKView, mood: HaloMood, scale: Float, reduced: Bool, active: Bool) {
        self.mood = mood
        self.scale = max(1, scale)
        self.reduced = reduced
        if reduced { envelope.step(mood, elapsed: 0, reduced: true) }
        let visible = active && displayPass != nil && (mood != .idle || envelope.intensity > 0.002)
        view.isHidden = !visible
        view.isPaused = !visible || reduced
        view.enableSetNeedsDisplay = reduced
        if visible && reduced { view.setNeedsDisplay() }
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        texture = nil
        if reduced { view.setNeedsDisplay() }
    }

    func draw(in view: MTKView) {
        guard !view.isHidden, let device, let haloPass, let displayPass else { return }
        let now = CACurrentMediaTime()
        envelope.step(mood, elapsed: Float(now - previous), reduced: reduced)
        previous = now
        guard envelope.intensity > 0.002 else {
            if mood == .idle { view.isPaused = true; view.isHidden = true; texture = nil }
            return
        }
        let size = view.drawableSize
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
        pass.colorAttachments[0].storeAction = .store
        guard let band = command.makeRenderCommandEncoder(descriptor: pass) else { return }
        var params = HaloUniforms(size: CGSize(width: texture.width, height: texture.height),
            time: reduced ? 0 : Float((now - Self.start).truncatingRemainder(dividingBy: 3600)),
            intensity: envelope.intensity, phase: envelope.phase, scale: scale)
        band.setRenderPipelineState(haloPass)
        band.setFragmentBytes(&params, length: MemoryLayout<HaloUniforms>.stride, index: 0)
        band.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        band.endEncoding()
        guard let target = view.currentRenderPassDescriptor, let drawable = view.currentDrawable,
              let display = command.makeRenderCommandEncoder(descriptor: target) else { return }
        display.setRenderPipelineState(displayPass)
        display.setFragmentTexture(texture, index: 0)
        display.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        display.endEncoding()
        command.present(drawable)
        command.commit()
    }
}
