import XCTest
@testable import Celeste

final class HaloTests: XCTestCase {
    // MARK: - Uniform layout & palette

    func testUniformLayoutMatchesMetalStruct() {
        let value = HaloUniforms(size: CGSize(width: 640, height: 320), time: 2,
                                 intensity: 1, phase: .thinking, scale: 2)
        // HaloUniforms in Halo.metal: 12 fields, 96 bytes, 16-byte alignment.
        XCTAssertEqual(MemoryLayout<HaloUniforms>.stride, 96)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.alignment, 16)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.resolution), 0)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.time), 8)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.intensity), 12)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.mood), 16)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.scale), 20)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.isDark), 24)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.haloScale), 28)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.tilt), 32)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.padding), 40)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.base), 48)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.pearl), 64)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.glint), 80)

        XCTAssertEqual(value.resolution, SIMD2<Float>(640, 320))
        XCTAssertEqual(value.time, 2)
        XCTAssertEqual(value.intensity, 1)
        XCTAssertEqual(value.mood, Float(HaloMood.thinking.rawValue))
        XCTAssertEqual(value.scale, 2)
        XCTAssertEqual(value.isDark, 1)
        XCTAssertEqual(value.haloScale, 1)
        XCTAssertEqual(value.tilt, .zero)
        XCTAssertEqual(value.padding, .zero)

        // Thinking dark base = sRGB (0.50, 0.32, 0.86) resolved to linear.
        XCTAssertEqual(value.base.x, pow((0.50 + 0.055) / 1.055, 2.4), accuracy: 0.00001)
        XCTAssertEqual(value.base.w, 1)
        XCTAssertEqual(value.pearl.w, 1)
        XCTAssertEqual(value.glint.w, 1)
    }

    func testUniformCarriesLightDarkTiltAndPresetScale() {
        let dark = HaloUniforms(size: CGSize(width: 100, height: 50), time: 0, intensity: 1,
                                phase: .approval, scale: 3, isDark: true, haloScale: 1,
                                tilt: SIMD2<Float>(0.5, -0.25))
        let light = HaloUniforms(size: CGSize(width: 100, height: 50), time: 0, intensity: 1,
                                 phase: .approval, scale: 3, isDark: false, haloScale: 1.25,
                                 tilt: SIMD2<Float>(-0.5, 0.75))
        XCTAssertEqual(dark.isDark, 1)
        XCTAssertEqual(light.isDark, 0)
        XCTAssertEqual(dark.haloScale, 1)
        XCTAssertEqual(light.haloScale, 1.25)
        XCTAssertEqual(dark.tilt, SIMD2<Float>(0.5, -0.25))
        XCTAssertEqual(light.tilt, SIMD2<Float>(-0.5, 0.75))
        XCTAssertNotEqual(dark.base, light.base)
        XCTAssertNotEqual(dark.pearl, light.pearl)
        XCTAssertNotEqual(dark.glint, light.glint)
    }

    func testMoodRawValuesMatchShaderCodes() {
        XCTAssertEqual(HaloMood.allCases.map(\.rawValue), [0, 1, 2, 3, 4, 5, 6])
        XCTAssertEqual(HaloMood.idle.rawValue, 0)
        XCTAssertEqual(HaloMood.thinking.rawValue, 1)
        XCTAssertEqual(HaloMood.tool.rawValue, 2)
        XCTAssertEqual(HaloMood.streaming.rawValue, 3)
        XCTAssertEqual(HaloMood.compacting.rawValue, 4)
        XCTAssertEqual(HaloMood.approval.rawValue, 5)
        XCTAssertEqual(HaloMood.error.rawValue, 6)
    }

    func testAllSevenMoodsHaveDistinctPalettesInLightAndDark() {
        let size = CGSize(width: 320, height: 160)
        for dark in [true, false] {
            var bases = Set<[Float]>()
            var pearls = Set<[Float]>()
            var glints = Set<[Float]>()
            for mood in HaloMood.allCases {
                let value = HaloUniforms(size: size, time: 0, intensity: 1,
                                         phase: mood, scale: 3, isDark: dark)
                bases.insert([value.base.x, value.base.y, value.base.z])
                pearls.insert([value.pearl.x, value.pearl.y, value.pearl.z])
                glints.insert([value.glint.x, value.glint.y, value.glint.z])
            }
            XCTAssertEqual(bases.count, HaloMood.allCases.count,
                           "base palettes must be distinct (dark: \(dark))")
            XCTAssertEqual(pearls.count, HaloMood.allCases.count,
                           "pearl palettes must be distinct (dark: \(dark))")
            XCTAssertEqual(glints.count, HaloMood.allCases.count,
                           "glint palettes must be distinct (dark: \(dark))")
        }
    }

    func testIdlePaletteIsSeparateFromThinking() {
        for dark in [true, false] {
            let idle = HaloUniforms(size: CGSize(width: 10, height: 10), time: 0, intensity: 1,
                                    phase: .idle, scale: 3, isDark: dark)
            let thinking = HaloUniforms(size: CGSize(width: 10, height: 10), time: 0, intensity: 1,
                                        phase: .thinking, scale: 3, isDark: dark)
            XCTAssertNotEqual(idle.base, thinking.base)
            XCTAssertNotEqual(idle.pearl, thinking.pearl)
            XCTAssertNotEqual(idle.glint, thinking.glint)
        }
    }

    // MARK: - Envelope

    func testActiveFadeInUsesCappedDeltaAndReachesFullIntensity() {
        var envelope = HaloEnvelope()
        envelope.step(.tool, elapsed: 0.5, reduced: false)
        XCTAssertEqual(envelope.phase, .tool)
        XCTAssertEqual(envelope.intensity, 1 - exp(-0.55), accuracy: 0.00001)
        for _ in 0..<120 { envelope.step(.tool, elapsed: 1 / 60, reduced: false) }
        XCTAssertEqual(envelope.intensity, 1, accuracy: 0.00001)
        XCTAssertEqual(envelope.phase, .tool)
    }

    func testFadeKeepsLastMoodAndSleepsWhenIdleFloorIsZero() {
        var envelope = HaloEnvelope()
        envelope.step(.tool, elapsed: 0.5, reduced: false)
        let level = envelope.intensity
        envelope.step(.idle, elapsed: 0.05, reduced: false)
        XCTAssertEqual(envelope.phase, .tool)
        XCTAssertEqual(envelope.intensity, level * exp(-0.16), accuracy: 0.00001)
        for _ in 0..<140 {
            envelope.step(.idle, elapsed: 1 / 60, reduced: false, idleFloor: 0)
        }
        XCTAssertEqual(envelope.intensity, 0)
        XCTAssertEqual(envelope.phase, .idle)
    }

    func testIdleSettlesAtAngelcoreFloor() {
        var envelope = HaloEnvelope()
        for _ in 0..<120 {
            envelope.step(.thinking, elapsed: 1 / 60, reduced: false, idleFloor: 0.28)
        }
        XCTAssertEqual(envelope.intensity, 1, accuracy: 0.00001)
        XCTAssertEqual(envelope.phase, .thinking)

        // While fading down above the floor the last active mood is kept.
        envelope.step(.idle, elapsed: 0.05, reduced: false, idleFloor: 0.28)
        XCTAssertEqual(envelope.phase, .thinking)
        XCTAssertGreaterThan(envelope.intensity, 0.28)

        for _ in 0..<180 {
            envelope.step(.idle, elapsed: 1 / 60, reduced: false, idleFloor: 0.28)
        }
        XCTAssertEqual(envelope.intensity, 0.28, accuracy: 0.00001)
        XCTAssertEqual(envelope.phase, .idle)

        // Resting at the floor does not drift or snap back to sleep.
        envelope.step(.idle, elapsed: 0.05, reduced: false, idleFloor: 0.28)
        XCTAssertEqual(envelope.intensity, 0.28, accuracy: 0.00001)
        XCTAssertEqual(envelope.phase, .idle)
    }

    func testIdleFadesInFromZeroToFloorAtLaunch() {
        var envelope = HaloEnvelope()
        envelope.step(.idle, elapsed: 0.05, reduced: false, idleFloor: 0.28)
        XCTAssertEqual(envelope.phase, .idle)
        XCTAssertGreaterThan(envelope.intensity, 0)
        XCTAssertLessThan(envelope.intensity, 0.28)
        for _ in 0..<200 {
            envelope.step(.idle, elapsed: 1 / 60, reduced: false, idleFloor: 0.28)
        }
        XCTAssertEqual(envelope.intensity, 0.28, accuracy: 0.00001)
        XCTAssertEqual(envelope.phase, .idle)
    }

    func testAllVibePresetsSleepAtIdleLikeBed() {
        for preset in CelesteVibePreset.allCases {
            XCTAssertEqual(preset.idleHaloFloor, 0, "Preset \(preset) should sleep when idle")
        }
    }

    func testFullCRTFloorIsHigherThanAngelcore() {
        var envelope = HaloEnvelope()
        for _ in 0..<120 {
            envelope.step(.streaming, elapsed: 1 / 60, reduced: false, idleFloor: 0.42)
        }
        for _ in 0..<240 {
            envelope.step(.idle, elapsed: 1 / 60, reduced: false, idleFloor: 0.42)
        }
        XCTAssertEqual(envelope.intensity, 0.42, accuracy: 0.00001)
        XCTAssertEqual(envelope.phase, .idle)
    }

    func testReduceMotionSnapsToStaticFrames() {
        var envelope = HaloEnvelope()
        envelope.step(.approval, elapsed: 0, reduced: true)
        XCTAssertEqual(envelope.intensity, 1)
        XCTAssertEqual(envelope.phase, .approval)

        envelope.step(.idle, elapsed: 0, reduced: true, idleFloor: 0)
        XCTAssertEqual(envelope.intensity, 0)
        XCTAssertEqual(envelope.phase, .idle)

        envelope.step(.idle, elapsed: 0, reduced: true, idleFloor: 0.28)
        XCTAssertEqual(envelope.intensity, 0.28, accuracy: 0.00001)
        XCTAssertEqual(envelope.phase, .idle)

        envelope.step(.streaming, elapsed: 0, reduced: true, idleFloor: 0.28)
        XCTAssertEqual(envelope.intensity, 1)
        XCTAssertEqual(envelope.phase, .streaming)
    }
}
