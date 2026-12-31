import XCTest
@testable import Celeste

final class RemoteTests: XCTestCase {
    // Loopback is exempt from ATS. Check the actual app bundle so simulator
    // tests can't pass just because the test server lives on localhost.
    func testAppAllowsPairedTrustOnlyOnTailnetIPv4() throws {
        let ats = try XCTUnwrap(Bundle.main.object(forInfoDictionaryKey: "NSAppTransportSecurity") as? [String: Any])
        XCTAssertNil(ats["NSAllowsArbitraryLoads"])
        let domains = try XCTUnwrap(ats["NSExceptionDomains"] as? [String: [String: Any]])
        XCTAssertEqual(Array(domains.keys), ["100.64.0.0/10"])
        XCTAssertEqual(domains["100.64.0.0/10"]?["NSExceptionAllowsInsecureHTTPLoads"] as? Bool, true)
    }

    func testPairingAddresses() throws {
        let pin = String(repeating: "a", count: 64)
        let key = String(repeating: "2", count: 64)
        let code = "celeste1 100.80.2.13:12345 \(pin) \(key)"
        XCTAssertEqual(try Pairing(" \(code)\n").address, "100.80.2.13:12345")
        for host in ["100.63.255.255:1", "100.128.0.0:1", "127.0.0.1:80", "server:22",
                     "100.64.2.3:0", "100.064.2.3:44", "100.64.2.3:65536", "100.64.2.3:1@host"] {
            XCTAssertThrowsError(try Pairing("celeste1 \(host) \(pin) \(key)"))
        }
        XCTAssertThrowsError(try Pairing(String(code.dropLast())))
        XCTAssertThrowsError(try Pairing(code + " extra"))
        XCTAssertThrowsError(try Pairing(code.replacingOccurrences(of: pin, with: "not-a-pin")))
    }

    func testReasoningBudgetsRoundTrip() throws {
        let options = try JSONDecoder().decode(SessionOptions.self, from:
            Data(#"{"provider":"test","model":"one","reasoning":1250}"#.utf8))
        XCTAssertEqual(options.reasoning, "1250")
        let json = try JSONSerialization.jsonObject(with: JSONEncoder().encode(options)) as? [String: Any]
        XCTAssertEqual(json?["reasoning"] as? Int, 1250)
    }

    // Wire shape asserted by transport::remote::tests::live_event_envelope.
    func testLiveEventEnvelope() throws {
        var state = ChatTranscript()
        let frame = #"{"type":"agent","data":{"thread":1,"kind":{"kind":"delta","delta":{"kind":"text","text":"Hello"}}}}"#
        state.active = true
        XCTAssertEqual(state.haloMood(connection: .live), .thinking)
        state.apply(try ChatWire.decodeEvent(frame))
        XCTAssertEqual(state.live.text, "Hello")
        XCTAssertEqual(state.haloMood(connection: .live), .streaming)
        XCTAssertEqual(state.haloMood(connection: .failed("offline")), .error)
    }

    func testApprovalTakesPriorityOverOtherMoods() throws {
        var state = ChatTranscript()
        XCTAssertEqual(state.haloMood(connection: .live), .idle)
        state.apply(try ChatWire.decodeEvent(#"{"type":"agent","data":{"thread":1,"kind":{"kind":"tool_requested","call":{"id":"1","name":"read","arguments":{}}}}}"#))
        state.active = true
        XCTAssertEqual(state.haloMood(connection: .live), .tool)
        state.apply(try ChatWire.decodeEvent(#"{"type":"agent","data":{"thread":1,"kind":{"kind":"compaction_started","id":3,"automatic":true}}}"#))
        XCTAssertEqual(state.haloMood(connection: .live), .compacting)
        state.apply(try ChatWire.decodeEvent(#"{"type":"approval","data":{"id":3,"call":{"id":"1","name":"read","arguments":{}}}}"#))
        XCTAssertEqual(state.haloMood(connection: .live), .approval)
    }
}
