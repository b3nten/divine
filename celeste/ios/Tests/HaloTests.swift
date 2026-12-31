import XCTest
@testable import Celeste

final class HaloTests: XCTestCase {
    func testBedUniformLayoutAndPalette() {
        let value = HaloUniforms(size: CGSize(width: 640, height: 320), time: 2,
                                 intensity: 1, phase: .thinking, scale: 2)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.stride, 80)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.base), 32)
        XCTAssertEqual(MemoryLayout<HaloUniforms>.offset(of: \.glint), 64)
        XCTAssertEqual(value.base.x, pow((0.56 + 0.055) / 1.055, 2.4), accuracy: 0.00001)
        XCTAssertEqual(value.pearl.w, 1)
    }

    func testFadeKeepsLastMoodAndReachesSleep() {
        var envelope = HaloEnvelope()
        envelope.step(.tool, elapsed: 0.5, reduced: false)
        XCTAssertEqual(envelope.intensity, 1 - exp(-0.55), accuracy: 0.00001)
        let level = envelope.intensity
        envelope.step(.idle, elapsed: 0.05, reduced: false)
        XCTAssertEqual(envelope.phase, .tool)
        XCTAssertEqual(envelope.intensity, level * exp(-0.16), accuracy: 0.00001)
        for _ in 0..<140 { envelope.step(.idle, elapsed: 1 / 60, reduced: false) }
        XCTAssertEqual(envelope.intensity, 0)
        envelope.step(.approval, elapsed: 0, reduced: true)
        XCTAssertEqual(envelope.intensity, 1)
        XCTAssertEqual(envelope.phase, .approval)
        envelope.step(.idle, elapsed: 0, reduced: true)
        XCTAssertEqual(envelope.intensity, 0)
    }
}
