import CoreGraphics
import ImageIO
import UniformTypeIdentifiers
import XCTest
@testable import Celeste

// Scoped tests for the chat slice: wire format (matching the server's serde
// output), frame reassembly, command encoding, the transcript reducer,
// Markdown parsing and attachment preparation. `@testable import Celeste` so
// the same file runs inside the app's test target.

private func data(_ text: String) -> Data { Data(text.utf8) }

private func decodeEvent(_ text: String) throws -> WireServerEvent {
    try ChatWire.decodeEvent(text)
}

private func agentEvent(_ fields: String) throws -> WireServerEvent {
    try ChatWire.decodeEvent(#"{"type":"agent","data":{"thread":1,"kind":{\#(fields)}}}"#)
}

private func serverItem(_ text: String) throws -> WireServerItem {
    try ChatWire.decodeServerItem(data(text))
}

private func jsonObject(_ text: String) throws -> [String: Any] {
    let object = try JSONSerialization.jsonObject(with: data(text))
    return try XCTUnwrap(object as? [String: Any])
}

private func makeImageData(type: UTType, width: Int, height: Int) throws -> Data {
    let context = try XCTUnwrap(CGContext(
        data: nil,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.setFillColor(CGColor(red: 0.3, green: 0.5, blue: 0.9, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    let image = try XCTUnwrap(context.makeImage())
    let output = NSMutableData()
    let destination = try XCTUnwrap(CGImageDestinationCreateWithData(output, type.identifier as CFString, 1, nil))
    CGImageDestinationAddImage(destination, image, nil)
    XCTAssertTrue(CGImageDestinationFinalize(destination))
    return output as Data
}

// MARK: - Wire decoding

final class ChatWireTests: XCTestCase {
    func testSnapshotStartDecodesFullAndMinimalForms() throws {
        let full = #"""
        {"type":"start","id":42,"options":{"provider":"anthropic","model":"claude-sonnet","context_window":200000,"system":null,"reasoning":4000,"worker":{"provider":"deepseek","model":"deepseek-chat","reasoning":"low"}},"permission":"read_only","approval":"auto_review","count":3,"active":true,"turn":{"active":7,"last_outcome":"cancelled"},"pending":[{"id":4,"kind":"interject","text":"change course"}]}
        """#
        guard case .start(let start) = try ChatWire.decodeSnapshot(data(full)) else {
            return XCTFail("expected a start record")
        }
        XCTAssertEqual(start.id, 42)
        XCTAssertEqual(start.options.provider, "anthropic")
        XCTAssertEqual(start.options.model, "claude-sonnet")
        XCTAssertEqual(start.options.context_window, 200000)
        XCTAssertEqual(start.options.reasoning, .budget(4000))
        XCTAssertEqual(start.options.worker?.provider, "deepseek")
        XCTAssertEqual(start.options.worker?.reasoning, .low)
        XCTAssertEqual(start.permission, "read_only")
        XCTAssertEqual(start.approval, "auto_review")
        XCTAssertEqual(start.count, 3)
        XCTAssertTrue(start.active)
        XCTAssertEqual(start.turn.active, 7)
        XCTAssertEqual(start.turn.last_outcome, "cancelled")
        XCTAssertEqual(start.pending, [WirePendingMessage(id: 4, kind: "interject", text: "change course")])

        // The server's own test decodes a snapshot start with only id, options
        // and count; the remaining keys carry serde defaults.
        let minimal = #"{"type":"start","id":1,"options":{"provider":"scripted","model":"model"},"count":0}"#
        guard case .start(let bare) = try ChatWire.decodeSnapshot(data(minimal)) else {
            return XCTFail("expected a start record")
        }
        XCTAssertEqual(bare.id, 1)
        XCTAssertEqual(bare.permission, "write")
        XCTAssertEqual(bare.approval, "ask")
        XCTAssertEqual(bare.count, 0)
        XCTAssertFalse(bare.active)
        XCTAssertNil(bare.turn.active)
        XCTAssertNil(bare.turn.last_outcome)
        XCTAssertEqual(bare.pending, [])
    }

    func testSnapshotEndErrorAndUnknownRecord() throws {
        XCTAssertEqual(try ChatWire.decodeSnapshot(data(#"{"type":"end"}"#)), .end)
        XCTAssertEqual(
            try ChatWire.decodeSnapshot(data(#"{"type":"error","error":"model not found"}"#)),
            .error("model not found"))
        XCTAssertThrowsError(try ChatWire.decodeSnapshot(data(#"{"type":"surprise"}"#)))
    }

    func testUserMessagePartsDecodeTextAndAttachments() throws {
        let json = #"""
        {"kind":"message","data":{"role":"user","parts":[{"kind":"text","text":"look at this"},{"kind":"attachment","name":"shot.png","pages":2,"media_type":"image/png","data":"AAH+/w=="}]}}
        """#
        let item = try serverItem(json)
        guard case .message(.user(let text, let attachments)) = item else {
            return XCTFail("expected a user message, got \(item)")
        }
        XCTAssertEqual(text, "look at this")
        XCTAssertEqual(attachments.count, 1)
        XCTAssertEqual(attachments[0].name, "shot.png")
        XCTAssertEqual(attachments[0].pages, 2)
        XCTAssertEqual(attachments[0].mediaType, "image/png")
        XCTAssertEqual(attachments[0].data, Data([0, 1, 254, 255]))
        XCTAssertTrue(attachments[0].isImage)

        // Attachment-only input, plus the legacy `image` part alias.
        let legacy = #"""
        {"role":"user","parts":[{"kind":"image","media_type":"image/png","data":"AAH+/w=="}]}
        """#
        guard case .user(let emptyText, let lone) = try ChatWire.decode(WireMessage.self, from: data(legacy)) else {
            return XCTFail("expected a user message")
        }
        XCTAssertEqual(emptyText, "")
        XCTAssertEqual(lone.count, 1)
        XCTAssertNil(lone[0].name)
        XCTAssertEqual(lone[0].mediaType, "image/png")
    }

    func testAssistantMessagePartsStopAndUsage() throws {
        let json = #"""
        {"role":"assistant","parts":[{"kind":"reasoning","text":"Let me think."},{"kind":"signature","data":"sig"},{"kind":"text","text":"Running it."},{"kind":"tool_call","id":"call_1","name":"bash","arguments":{"command":"ls -la"},"echo":{"thought":"x"}},{"kind":"tool_call","id":"call_2","name":"read"}],"stop":{"kind":"tool_use"},"usage":{"input_tokens":120,"output_tokens":45,"cached_input_tokens":80,"reasoning_tokens":12},"echo":{"gemini":"opaque"}}
        """#
        guard case .assistant(let assistant) = try ChatWire.decode(WireMessage.self, from: data(json)) else {
            return XCTFail("expected an assistant message")
        }
        XCTAssertEqual(assistant.parts.count, 5)
        XCTAssertEqual(assistant.parts[0], .reasoning("Let me think."))
        XCTAssertEqual(assistant.parts[1], .signature("sig"))
        XCTAssertEqual(assistant.parts[2], .text("Running it."))
        guard case .toolCall(let firstCall) = assistant.parts[3] else {
            return XCTFail("expected a tool call")
        }
        XCTAssertEqual(firstCall.id, "call_1")
        XCTAssertEqual(firstCall.name, "bash")
        XCTAssertEqual(firstCall.arguments, .object(["command": .string("ls -la")]))
        XCTAssertEqual(firstCall.echo, .object(["thought": .string("x")]))
        guard case .toolCall(let secondCall) = assistant.parts[4] else {
            return XCTFail("expected a tool call")
        }
        XCTAssertEqual(secondCall.arguments, .null)
        XCTAssertNil(secondCall.echo)
        XCTAssertNotNil(assistant.stop)
        XCTAssertEqual(assistant.usage?.input_tokens, 120)
        XCTAssertEqual(assistant.usage?.output_tokens, 45)
        XCTAssertEqual(assistant.usage?.cached_input_tokens, 80)
        XCTAssertEqual(assistant.usage?.reasoning_tokens, 12)
    }

    func testToolMessageResultsDecodeStatusOutputAndDuration() throws {
        let json = #"""
        {"role":"tool","results":[{"id":"call_1","tool":"bash","status":"ok","output":{"text":"file.txt","annotation":"exit 0","written":["/w/a.txt"],"diff":{"path":"a.txt","before":"a","after":"b"},"attachments":[{"name":"out.png","media_type":"image/png","data":"AAH+/w=="}],"truncated":{"original_bytes":100,"original_lines":null},"exit_code":0,"duration":{"secs":1,"nanos":500000000}}},{"id":"call_2","tool":"write","status":{"denied":"user"},"output":{"text":"denied"},"failure":"permission_denied"}]}
        """#
        guard case .tool(let results) = try ChatWire.decode(WireMessage.self, from: data(json)) else {
            return XCTFail("expected tool results")
        }
        XCTAssertEqual(results.count, 2)
        let first = results[0]
        XCTAssertEqual(first.id, "call_1")
        XCTAssertEqual(first.tool, "bash")
        XCTAssertEqual(first.status, .ok)
        XCTAssertEqual(first.output.text, "file.txt")
        XCTAssertEqual(first.output.annotation, "exit 0")
        XCTAssertEqual(first.output.written, ["/w/a.txt"])
        XCTAssertEqual(first.output.diff, WireDiff(path: "a.txt", before: "a", after: "b"))
        XCTAssertEqual(first.output.attachments.count, 1)
        XCTAssertEqual(first.output.attachments[0].name, "out.png")
        XCTAssertEqual(first.output.truncated, WireTruncation(original_bytes: 100, original_lines: nil))
        XCTAssertEqual(first.output.exit_code, 0)
        XCTAssertEqual(try XCTUnwrap(first.output.duration), 1.5, accuracy: 0.0001)
        XCTAssertNil(first.failure)

        let second = results[1]
        XCTAssertEqual(second.status, .denied("user"))
        XCTAssertEqual(second.failure, "permission_denied")

        // Every ToolStatus spelling the server can emit.
        let statuses: [(String, WireToolStatus)] = [
            (#""ok""#, .ok),
            (#""invalid_arguments""#, .invalidArguments),
            (#""failed""#, .failed),
            (#""timed_out""#, .timedOut),
            (#""cancelled""#, .cancelled),
            (#"{"denied":"user"}"#, .denied("user")),
            (#"{"denied":"policy"}"#, .denied("policy")),
        ]
        for (wire, expected) in statuses {
            let single = #"{"id":"x","tool":"t","status":\#(wire),"output":{"text":""}}"#
            let result = try ChatWire.decode(WireToolResult.self, from: data(single))
            XCTAssertEqual(result.status, expected, wire)
        }
    }

    func testNoticeMessageAndPresentation() throws {
        let json = #"""
        {"role":"notice","kind":"subagent.report","title":"Subagent Ada · reviewer · task 1 · idle","body":"  Finished \n","meta":{"child":"Ada","role":"reviewer"}}
        """#
        guard case .notice(let notice) = try ChatWire.decode(WireMessage.self, from: data(json)) else {
            return XCTFail("expected a notice")
        }
        XCTAssertEqual(notice.kind, "subagent.report")
        XCTAssertEqual(notice.presentation, NoticePresentation(label: "Ada · reviewer", body: "Finished", expandedByDefault: false))

        // Legacy transcripts flagged a subagent report on a user message.
        let legacy = #"{"role":"user","subagent_report":true,"parts":[{"kind":"text","text":"Subagent Ada asks\nDetails"}]}"#
        guard case .notice(let legacyNotice) = try ChatWire.decode(WireMessage.self, from: data(legacy)) else {
            return XCTFail("expected a legacy report to become a notice")
        }
        XCTAssertEqual(legacyNotice.kind, "subagent.report")
        XCTAssertEqual(legacyNotice.body, "Subagent Ada asks\nDetails")
    }

    func testNoticePresentationMatchesServerDisplayRules() {
        func present(_ kind: String, title: String? = nil, body: String = "Details", meta: [String: JSONValue] = [:]) -> NoticePresentation {
            WireNotice(kind: kind, title: title, body: body, meta: meta).presentation
        }
        XCTAssertEqual(
            present("subagent.question", title: "Subagent Ada asks (reply with send_worker to Ada)"),
            NoticePresentation(label: "Ada asks", body: "Details", expandedByDefault: true))
        XCTAssertEqual(
            present("subagent.error", title: "Subagent Ada · worker · task 1 · failed"),
            NoticePresentation(label: "Ada failed", body: "Details", expandedByDefault: true))
        XCTAssertEqual(
            present("subagent.waiting", title: "Subagent awaiting answer"),
            NoticePresentation(label: "Awaiting answer", body: "Details", expandedByDefault: true))
        XCTAssertEqual(
            present("subagent.error", title: "Subagent Ada stopped at the round limit"),
            NoticePresentation(label: "Ada stopped", body: "Details", expandedByDefault: true))
        XCTAssertEqual(
            present("subagent.question"),
            NoticePresentation(label: "Worker asks", body: "Details", expandedByDefault: true))
        XCTAssertEqual(
            present("subagent.report", title: "Subagent legacy #2", body: "  Finished \n", meta: ["child": .string("Ada"), "role": .string("reviewer")]),
            NoticePresentation(label: "Ada · reviewer", body: "Finished", expandedByDefault: false))
        XCTAssertEqual(
            present("subagent.report", body: "Finished", meta: ["child": .string("Ada"), "role": .string("worker")]),
            NoticePresentation(label: "Ada", body: "Finished", expandedByDefault: false))
        XCTAssertEqual(
            present("subagent.report", title: "Subagent Ada · reviewer · task 1 · idle", body: "Finished"),
            NoticePresentation(label: "Ada", body: "Finished", expandedByDefault: false))
        XCTAssertEqual(
            present("subagent.report", body: "Finished"),
            NoticePresentation(label: "Worker", body: "Finished", expandedByDefault: false))
        XCTAssertEqual(
            present("subagent.question", title: "Subagent Ada asks (reply with send_worker to Ada)", meta: ["child": .string("")]),
            NoticePresentation(label: "Ada asks", body: "Details", expandedByDefault: true))
        XCTAssertEqual(
            present("custom", body: " body "),
            NoticePresentation(label: "Notice", body: "body", expandedByDefault: false))
        XCTAssertEqual(
            present("custom", title: "Subagent Ada asks (reply)", body: "Details"),
            NoticePresentation(label: "Ada asks (reply)", body: "Details", expandedByDefault: true))
        for title in ["awaiting answer", "Ada failed", "Ada stopped at the round limit"] {
            let presentation = present("custom", title: title)
            XCTAssertTrue(presentation.expandedByDefault, title)
            XCTAssertEqual(presentation.label, title)
        }
    }

    func testCompactionConfiguredAndStatusItems() throws {
        let started = try serverItem(#"{"kind":"compaction","data":{"kind":"started","data":{"id":2,"automatic":true,"instructions":"Keep dates"}}}"#)
        XCTAssertEqual(started, .compaction(.started(id: 2, automatic: true, instructions: "Keep dates")))

        let completed = try serverItem(#"{"kind":"compaction","data":{"kind":"ended","data":{"id":2,"outcome":{"kind":"completed","data":{"summary":"Done","covered_messages":3,"estimated_tokens":900}}}}}"#)
        XCTAssertEqual(completed, .compaction(.ended(id: 2, outcome: .completed(summary: "Done", coveredMessages: 3, estimatedTokens: 900))))

        let failed = try serverItem(#"{"kind":"compaction","data":{"kind":"ended","data":{"id":2,"outcome":{"kind":"failed","data":{"error":"boom"}}}}}"#)
        XCTAssertEqual(failed, .compaction(.ended(id: 2, outcome: .failed(error: "boom"))))

        let cancelled = try serverItem(#"{"kind":"compaction","data":{"kind":"ended","data":{"id":2,"outcome":{"kind":"cancelled"}}}}"#)
        XCTAssertEqual(cancelled, .compaction(.ended(id: 2, outcome: .cancelled)))

        let configured = try serverItem(#"{"kind":"configured","data":{"provider":"deepseek","model":"deepseek-flash","context_window":64000,"reasoning":1024}}"#)
        guard case .configured(let entry) = configured else { return XCTFail("expected configured") }
        XCTAssertEqual(entry.provider, "deepseek")
        XCTAssertEqual(entry.model, "deepseek-flash")
        XCTAssertEqual(entry.context_window, 64000)
        XCTAssertEqual(entry.reasoning, .budget(1024))

        let requested = try serverItem(#"{"kind":"custom","data":{"kind":"status","data":{"kind":"requested","data":{"id":2}}}}"#)
        XCTAssertEqual(requested, .custom(.status(.requested(id: 2))))

        let received = try serverItem(#"{"kind":"custom","data":{"kind":"status","data":{"kind":"received","data":{"id":2,"report":{"summary":"Done","completed":["Built"],"in_progress":["Testing"],"blockers":[],"next_steps":["Ship"]}}}}}"#)
        guard case .custom(.status(.received(let id, let report))) = received else {
            return XCTFail("expected a received status record")
        }
        XCTAssertEqual(id, 2)
        XCTAssertEqual(report.summary, "Done")
        XCTAssertEqual(report.completed, ["Built"])
        XCTAssertEqual(report.in_progress, ["Testing"])
        XCTAssertEqual(report.blockers, [])
        XCTAssertEqual(report.next_steps, ["Ship"])

        let failedStatus = try serverItem(#"{"kind":"custom","data":{"kind":"status","data":{"kind":"failed","data":{"id":3,"error":"no model"}}}}"#)
        XCTAssertEqual(failedStatus, .custom(.status(.failed(id: 3, error: "no model"))))

        let unknown = try serverItem(#"{"kind":"custom","data":{"kind":"mystery","data":{"x":1}}}"#)
        XCTAssertEqual(unknown, .custom(.unknown(kind: "mystery")))

        let unknownItem = try serverItem(#"{"kind":"future_record","data":{}}"#)
        XCTAssertEqual(unknownItem, .unknown(kind: "future_record"))
    }

    func testAgentEventsDecode() throws {
        XCTAssertEqual(
            try agentEvent(#""kind":"turn_started","turn":7"#),
            .agent(WireAgentEvent(thread: 1, kind: .turnStarted(turn: 7))))
        XCTAssertEqual(
            try agentEvent(#""kind":"reasoning_requested""#),
            .agent(WireAgentEvent(thread: 1, kind: .reasoningRequested)))
        XCTAssertEqual(
            try agentEvent(#""kind":"delta","delta":{"kind":"text","text":"hi"}"#),
            .agent(WireAgentEvent(thread: 1, kind: .delta(.text("hi")))))
        XCTAssertEqual(
            try agentEvent(#""kind":"delta","delta":{"kind":"reasoning","text":"hmm"}"#),
            .agent(WireAgentEvent(thread: 1, kind: .delta(.reasoning("hmm")))))
        XCTAssertEqual(
            try agentEvent(#""kind":"delta","delta":{"kind":"tool_call_started","id":"c1","name":"bash"}"#),
            .agent(WireAgentEvent(thread: 1, kind: .delta(.toolCallStarted(id: "c1", name: "bash")))))
        XCTAssertEqual(
            try agentEvent(#""kind":"delta","delta":{"kind":"tool_call_arguments","id":"c1","arguments":{"command":"ls"}}"#),
            .agent(WireAgentEvent(thread: 1, kind: .delta(.toolCallArguments(id: "c1", arguments: .object(["command": .string("ls")]))))))

        XCTAssertEqual(
            try agentEvent(#""kind":"committed","content":{"role":"user","parts":[{"kind":"text","text":"hello"}]}"#),
            .agent(WireAgentEvent(thread: 1, kind: .committed(.user(text: "hello", attachments: [])))))

        XCTAssertEqual(
            try agentEvent(#""kind":"queue_updated","pending":[{"id":4,"kind":"say","text":"next"}]"#),
            .agent(WireAgentEvent(thread: 1, kind: .queueUpdated([WirePendingMessage(id: 4, kind: "say", text: "next")]))))
        XCTAssertEqual(
            try agentEvent(#""kind":"queue_drop_rejected","id":4,"reason":"message already sent""#),
            .agent(WireAgentEvent(thread: 1, kind: .queueDropRejected(id: 4, reason: "message already sent"))))
        XCTAssertEqual(
            try agentEvent(#""kind":"steer_rejected","reason":"busy""#),
            .agent(WireAgentEvent(thread: 1, kind: .steerRejected(reason: "busy"))))
        XCTAssertEqual(
            try agentEvent(#""kind":"retry_rejected","reason":"nothing to retry""#),
            .agent(WireAgentEvent(thread: 1, kind: .retryRejected(reason: "nothing to retry"))))
        XCTAssertEqual(
            try agentEvent(#""kind":"turn_finished","turn":7,"outcome":"cancelled""#),
            .agent(WireAgentEvent(thread: 1, kind: .turnFinished(turn: 7, outcome: "cancelled"))))

        XCTAssertEqual(
            try agentEvent(#""kind":"compaction_started","id":3,"automatic":true"#),
            .agent(WireAgentEvent(thread: 1, kind: .compactionStarted(id: 3, automatic: true, instructions: nil))))
        XCTAssertEqual(
            try agentEvent(#""kind":"compaction_started","id":3,"automatic":false,"instructions":"Keep dates""#),
            .agent(WireAgentEvent(thread: 1, kind: .compactionStarted(id: 3, automatic: false, instructions: "Keep dates"))))
        XCTAssertEqual(
            try agentEvent(#""kind":"compaction_ended","id":3,"outcome":{"kind":"cancelled"}"#),
            .agent(WireAgentEvent(thread: 1, kind: .compactionEnded(id: 3, outcome: .cancelled))))

        XCTAssertEqual(
            try agentEvent(#""kind":"tool_requested","call":{"id":"c1","name":"read","arguments":{"path":"notes"}}"#),
            .agent(WireAgentEvent(thread: 1, kind: .toolRequested(WireToolCall(id: "c1", name: "read", arguments: .object(["path": .string("notes")]))))))
        XCTAssertEqual(
            try agentEvent(#""kind":"tool_finished","id":"c1","tool":"read","status":"ok","output":{"text":"hello"}"#),
            .agent(WireAgentEvent(thread: 1, kind: .toolFinished(WireToolResult(id: "c1", tool: "read", status: .ok, output: WireToolOutput(text: "hello"))))))

        XCTAssertEqual(
            try agentEvent(#""kind":"configured","model":"claude-x","provider":"anthropic","context_window":200000,"reasoning":"high""#),
            .agent(WireAgentEvent(thread: 1, kind: .configured(model: "claude-x", provider: "anthropic", contextWindow: 200000, reasoning: .high))))
        XCTAssertEqual(
            try agentEvent(#""kind":"configured","model":"m","provider":"p","context_window":null,"reasoning":null"#),
            .agent(WireAgentEvent(thread: 1, kind: .configured(model: "m", provider: "p", contextWindow: nil, reasoning: nil))))
        XCTAssertEqual(
            try agentEvent(#""kind":"configure_failed","reason":"unknown model""#),
            .agent(WireAgentEvent(thread: 1, kind: .configureFailed(reason: "unknown model"))))

        XCTAssertEqual(
            try agentEvent(#""kind":"subagent_activity","running":1,"waiting":true,"instances":[{"id":"a","role":"worker","model":"m","task":"do it","running":true,"queued":2}]"#),
            .agent(WireAgentEvent(thread: 1, kind: .subagentActivity(running: 1, waiting: true, instances: [WireSubagentInstance(id: "a", role: "worker", model: "m", task: "do it", running: true, queued: 2)]))))
        XCTAssertEqual(
            try agentEvent(#""kind":"subagent_activity","running":0,"waiting":false"#),
            .agent(WireAgentEvent(thread: 1, kind: .subagentActivity(running: 0, waiting: false, instances: []))))

        XCTAssertEqual(
            try agentEvent(#""kind":"child_spawned","child":5"#),
            .agent(WireAgentEvent(thread: 1, kind: .childSpawned(child: 5))))
        XCTAssertEqual(
            try agentEvent(#""kind":"child_said","child":5,"text":"hi parent""#),
            .agent(WireAgentEvent(thread: 1, kind: .childSaid(child: 5, text: "hi parent"))))
        XCTAssertEqual(
            try agentEvent(#""kind":"child_stopped","child":5,"error":null"#),
            .agent(WireAgentEvent(thread: 1, kind: .childStopped(child: 5, error: nil))))
        XCTAssertEqual(
            try agentEvent(#""kind":"failed","error":"provider exploded""#),
            .agent(WireAgentEvent(thread: 1, kind: .failed(error: "provider exploded"))))
        XCTAssertEqual(
            try agentEvent(#""kind":"idle","reason":"shutdown""#),
            .agent(WireAgentEvent(thread: 1, kind: .idle(reason: "shutdown"))))
        XCTAssertEqual(
            try agentEvent(#""kind":"future_event","x":1"#),
            .agent(WireAgentEvent(thread: 1, kind: .unknown(kind: "future_event"))))
    }

    func testNonAgentServerEventsDecode() throws {
        XCTAssertEqual(
            try decodeEvent(#"{"type":"worker_warning","data":"Worker unavailable: nope"}"#),
            .workerWarning("Worker unavailable: nope"))
        XCTAssertEqual(
            try decodeEvent(#"{"type":"settled","data":12}"#),
            .settled(12))
        XCTAssertEqual(
            try decodeEvent(#"{"type":"approval","data":{"id":12,"subagent":"Ada","call":{"id":"c1","name":"bash","arguments":{"command":"rm -rf build"}},"reason":"outside the workspace"}}"#),
            .approval(
                WireApproval(
                    id: 12,
                    subagent: "Ada",
                    call: WireToolCall(id: "c1", name: "bash", arguments: .object(["command": .string("rm -rf build")])),
                    reason: "outside the workspace")))
        XCTAssertEqual(
            try decodeEvent(#"{"type":"review","data":{"phase":"started","call_id":"c1","tool":"bash","gate_reason":"outside workspace"}}"#),
            .review(.started(callID: "c1", tool: "bash", gateReason: "outside workspace")))
        XCTAssertEqual(
            try decodeEvent(#"{"type":"review","data":{"phase":"finished","call_id":"c1","tool":"bash","decision":"ask","reason":"unsure"}}"#),
            .review(.finished(callID: "c1", tool: "bash", decision: "ask", reason: "unsure")))
        XCTAssertEqual(
            try decodeEvent(#"{"type":"review","data":{"phase":"failed","call_id":"c1","tool":"bash","error":"timeout"}}"#),
            .review(.failed(callID: "c1", tool: "bash", error: "timeout")))
        XCTAssertEqual(
            try decodeEvent(#"{"type":"session_updated","data":{"id":3,"workspace_id":1,"main_thread_id":9,"title":"Session"}}"#),
            .sessionUpdated(WireSessionInfo(id: 3, workspace_id: 1, main_thread_id: 9, title: "Session")))

        let threadEvent = try decodeEvent(#"{"type":"thread_updated","data":{"id":9,"session_id":3,"title":"Renamed","parent_thread_id":null,"fork_point":0,"options":{"provider":"p","model":"m","context_window":null,"system":null,"reasoning":"high"},"permission":"chat","approval":"yolo"}}"#)
        guard case .threadUpdated(let thread) = threadEvent else {
            return XCTFail("expected a thread update")
        }
        XCTAssertEqual(thread.id, 9)
        XCTAssertEqual(thread.title, "Renamed")
        XCTAssertNil(thread.parent_thread_id)
        XCTAssertEqual(thread.options.reasoning, .high)
        XCTAssertEqual(thread.permission, "chat")
        XCTAssertEqual(thread.approval, "yolo")
        let core = thread.core()
        XCTAssertEqual(core.options.reasoning, "high")
        XCTAssertEqual(core.permission, "chat")
        XCTAssertEqual(core.approval, "yolo")

        let itemEvent = try decodeEvent(#"{"type":"item","data":{"kind":"custom","data":{"kind":"status","data":{"kind":"requested","data":{"id":1}}}}}"#)
        XCTAssertEqual(itemEvent, .item(.custom(.status(.requested(id: 1)))))

        XCTAssertEqual(
            try decodeEvent(#"{"type":"future_event","data":1}"#),
            .unknown(type: "future_event"))
    }

    func testReasoningLevelCodable() throws {
        XCTAssertEqual(try ChatWire.decode(ReasoningLevel.self, from: data(#""high""#)), .high)
        XCTAssertEqual(try ChatWire.decode(ReasoningLevel.self, from: data(#""xhigh""#)), .max)
        XCTAssertEqual(try ChatWire.decode(ReasoningLevel.self, from: data(#""med""#)), .medium)
        XCTAssertEqual(try ChatWire.decode(ReasoningLevel.self, from: data(#""none""#)), .off)
        XCTAssertEqual(try ChatWire.decode(ReasoningLevel.self, from: data("4000")), .budget(4000))
        XCTAssertEqual(try ChatWire.decode(ReasoningLevel.self, from: data(#""4000""#)), .budget(4000))
        XCTAssertEqual(try ChatWire.encode(ReasoningLevel.high), #""high""#)
        XCTAssertEqual(try ChatWire.encode(ReasoningLevel.budget(1024)), "1024")
        XCTAssertEqual(ReasoningLevel.budget(2048).label, "2048 tokens")
        XCTAssertEqual(ReasoningLevel.medium.label, "Medium")
        XCTAssertThrowsError(try ChatWire.decode(ReasoningLevel.self, from: data(#""turbo""#)))
    }

    func testJSONValueFormattingAndSummaries() throws {
        let value = try ChatWire.decode(
            JSONValue.self,
            from: data(#"{"b":[1,true,null],"a":"hi\n\"there\""}"#))
        XCTAssertEqual(
            value.prettyJSON(),
            "{\n  \"a\": \"hi\\n\\\"there\\\"\",\n  \"b\": [\n    1,\n    true,\n    null\n  ]\n}")
        XCTAssertEqual(JSONValue.number(2).prettyJSON(), "2")
        XCTAssertEqual(JSONValue.number(1.5).prettyJSON(), "1.5")
        XCTAssertEqual(JSONValue.array([]).prettyJSON(), "[]")
        XCTAssertEqual(JSONValue.object([:]).prettyJSON(), "{}")

        XCTAssertEqual(JSONValue.object(["command": .string("ls -la\npwd")]).argumentSummary, "ls -la pwd")
        XCTAssertEqual(JSONValue.object(["path": .string("Sources/App.swift"), "pattern": .string("ignored")]).argumentSummary, "Sources/App.swift")
        XCTAssertEqual(JSONValue.object(["command": .string("ls"), "path": .string("ignored")]).argumentSummary, "ls")
        XCTAssertEqual(JSONValue.object(["pattern": .string("TODO")]).argumentSummary, "TODO")
        XCTAssertEqual(JSONValue.object(["paths": .array([.string("a"), .string("b")]), "path": .array([.string("a"), .string("b")])]).argumentSummary, "a b")
        XCTAssertEqual(JSONValue.object(["zeta": .string("fallback")]).argumentSummary, "fallback")
        XCTAssertEqual(JSONValue.string("plain").argumentSummary, "plain")
        XCTAssertNil(JSONValue.null.argumentSummary)
        XCTAssertNil(JSONValue.object(["count": .number(3)]).argumentSummary)
        XCTAssertEqual(JSONValue.formatNumber(1_000_000), "1000000")
    }

    func testProviderCatalogDecodes() throws {
        let json = #"""
        [{"id":"anthropic","models":["claude"],"details":{"claude":{"context":200000,"max_output":8192,"text":true,"reasoning":true,"tools":true,"image":true,"pdf":true,"deprecated":false,"efforts":["low","high"],"toggle":false,"budget":true}}},{"id":"plain","models":["m1","m2"]}]
        """#
        let providers = try ChatWire.decode([WireProviderInfo].self, from: data(json))
        XCTAssertEqual(providers.count, 2)
        XCTAssertEqual(providers[0].id, "anthropic")
        let details = try XCTUnwrap(providers[0].details["claude"])
        XCTAssertEqual(details.context, 200000)
        XCTAssertEqual(details.max_output, 8192)
        XCTAssertEqual(details.tools, true)
        XCTAssertEqual(details.image, true)
        XCTAssertEqual(details.pdf, true)
        XCTAssertEqual(details.efforts, ["low", "high"])
        XCTAssertEqual(details.budget, true)
        XCTAssertEqual(details.deprecated, false)
        XCTAssertEqual(providers[1].models, ["m1", "m2"])
        XCTAssertEqual(providers[1].details, [:])
    }

    func testCoreSessionOptionsRoundTrip() throws {
        let core = SessionOptions(
            provider: "anthropic",
            model: "claude",
            reasoning: "high",
            worker: ModelConfig(provider: "deepseek", model: "deepseek-chat", reasoning: "low"))
        let wire = WireSessionOptions(core)
        XCTAssertEqual(wire.provider, "anthropic")
        XCTAssertEqual(wire.reasoning, .high)
        XCTAssertEqual(wire.worker?.reasoning, .low)
        let back = wire.core()
        XCTAssertEqual(back.provider, "anthropic")
        XCTAssertEqual(back.model, "claude")
        XCTAssertEqual(back.reasoning, "high")
        XCTAssertEqual(back.worker?.provider, "deepseek")
        XCTAssertEqual(back.worker?.reasoning, "low")

        let budget = WireSessionOptions(SessionOptions(provider: "p", model: "m", reasoning: "4000"))
        XCTAssertEqual(budget.reasoning, .budget(4000))
        let budgetObject = try jsonObject(ChatWire.encode(budget))
        XCTAssertEqual(budgetObject["reasoning"] as? Int, 4000)
        XCTAssertEqual(Set(budgetObject.keys), ["provider", "model", "reasoning"])
    }
}

// MARK: - Command encoding

final class ChatCommandEncodingTests: XCTestCase {
    func testOpenAttachAndCreateEncoding() throws {
        let attach = try jsonObject(ChatWire.encode(ChatOpen.attach(id: 9)))
        XCTAssertEqual(attach["op"] as? String, "attach")
        XCTAssertEqual(attach["id"] as? Int, 9)
        XCTAssertNil(attach["options"])

        let create = ChatOpen.create(
            sessionID: 3,
            options: WireSessionOptions(
                provider: "anthropic",
                model: "claude",
                reasoning: .high,
                worker: WireModelConfig(provider: "deepseek", model: "deepseek-chat", reasoning: .low)),
            permission: "read_only",
            approval: "auto_review")
        let object = try jsonObject(ChatWire.encode(create))
        XCTAssertEqual(object["op"] as? String, "create")
        XCTAssertEqual(object["session_id"] as? Int, 3)
        XCTAssertEqual(object["permission"] as? String, "read_only")
        XCTAssertEqual(object["approval"] as? String, "auto_review")
        let options = try XCTUnwrap(object["options"] as? [String: Any])
        XCTAssertEqual(options["provider"] as? String, "anthropic")
        XCTAssertEqual(options["model"] as? String, "claude")
        XCTAssertEqual(options["reasoning"] as? String, "high")
        XCTAssertNil(options["system"])
        XCTAssertNil(options["context_window"])
        let worker = try XCTUnwrap(options["worker"] as? [String: Any])
        XCTAssertEqual(worker["provider"] as? String, "deepseek")
        XCTAssertEqual(worker["model"] as? String, "deepseek-chat")
        XCTAssertEqual(worker["reasoning"] as? String, "low")

        // Nil session, permission and approval: session_id is null, the
        // optional policy keys are omitted like serde's skip_serializing_if.
        let bare = try jsonObject(ChatWire.encode(ChatOpen.create(
            sessionID: nil,
            options: WireSessionOptions(provider: "p", model: "m"),
            permission: nil,
            approval: nil)))
        XCTAssertTrue(bare["session_id"] is NSNull)
        XCTAssertNil(bare["permission"])
        XCTAssertNil(bare["approval"])
        let bareOptions = try XCTUnwrap(bare["options"] as? [String: Any])
        XCTAssertEqual(Set(bareOptions.keys), ["provider", "model"])
    }

    func testSayAndInterjectEncodeMessages() throws {
        let say = try jsonObject(ChatWire.encode(ChatClientCommand.say(ChatUserMessage(text: "hello"))))
        XCTAssertEqual(say["type"] as? String, "agent")
        let sayData = try XCTUnwrap(say["data"] as? [String: Any])
        XCTAssertEqual(sayData["kind"] as? String, "say")
        let message = try XCTUnwrap(sayData["message"] as? [String: Any])
        XCTAssertEqual(message["role"] as? String, "user")
        let parts = try XCTUnwrap(message["parts"] as? [[String: Any]])
        XCTAssertEqual(parts.count, 1)
        XCTAssertEqual(parts[0]["kind"] as? String, "text")
        XCTAssertEqual(parts[0]["text"] as? String, "hello")
        XCTAssertNil(sayData["text"])

        let attachment = ChatAttachment(
            name: "a.png", mediaType: "image/png", data: Data([0, 1, 254, 255]))
        let interject = try jsonObject(ChatWire.encode(
            ChatClientCommand.interject(ChatUserMessage(text: "steer", attachments: [attachment]))))
        let interjectData = try XCTUnwrap(interject["data"] as? [String: Any])
        XCTAssertEqual(interjectData["kind"] as? String, "interject")
        let interjectMessage = try XCTUnwrap(interjectData["message"] as? [String: Any])
        let interjectParts = try XCTUnwrap(interjectMessage["parts"] as? [[String: Any]])
        XCTAssertEqual(interjectParts.count, 2)
        XCTAssertEqual(interjectParts[0]["kind"] as? String, "text")
        XCTAssertEqual(interjectParts[1]["kind"] as? String, "attachment")
        XCTAssertEqual(interjectParts[1]["name"] as? String, "a.png")
        XCTAssertEqual(interjectParts[1]["media_type"] as? String, "image/png")
        XCTAssertEqual(interjectParts[1]["data"] as? String, "AAH+/w==")
        XCTAssertNil(interjectParts[1]["pages"])

        // Attachment-only messages omit the text part.
        let lone = try jsonObject(ChatWire.encode(
            ChatClientCommand.say(ChatUserMessage(text: nil, attachments: [attachment]))))
        let loneParts = try XCTUnwrap((lone["data"] as? [String: Any])?["message"] as? [String: Any])
        let loneList = try XCTUnwrap(loneParts["parts"] as? [[String: Any]])
        XCTAssertEqual(loneList.count, 1)
        XCTAssertEqual(loneList[0]["kind"] as? String, "attachment")
    }

    func testControlCommandsEncode() throws {
        let drop = try jsonObject(ChatWire.encode(ChatClientCommand.dropQueued(id: 4)))
        XCTAssertEqual(drop["type"] as? String, "agent")
        XCTAssertEqual((drop["data"] as? [String: Any])?["kind"] as? String, "drop_queued")
        XCTAssertEqual((drop["data"] as? [String: Any])?["id"] as? Int, 4)

        let retry = try jsonObject(ChatWire.encode(ChatClientCommand.retry))
        XCTAssertEqual((retry["data"] as? [String: Any])?["kind"] as? String, "retry")
        XCTAssertEqual(Set(try XCTUnwrap(retry["data"] as? [String: Any]).keys), ["kind"])

        let compact = try jsonObject(ChatWire.encode(ChatClientCommand.compact(instructions: "Keep dates")))
        XCTAssertEqual((compact["data"] as? [String: Any])?["kind"] as? String, "compact")
        XCTAssertEqual((compact["data"] as? [String: Any])?["instructions"] as? String, "Keep dates")

        let cancel = try jsonObject(ChatWire.encode(ChatClientCommand.cancel(scope: "turn")))
        XCTAssertEqual((cancel["data"] as? [String: Any])?["kind"] as? String, "cancel")
        XCTAssertEqual((cancel["data"] as? [String: Any])?["scope"] as? String, "turn")

        let configure = try jsonObject(ChatWire.encode(
            ChatClientCommand.configure(ChatSettingsChange(model: "p:m", reasoning: .medium))))
        let settings = try XCTUnwrap((configure["data"] as? [String: Any])?["settings"] as? [String: Any])
        XCTAssertEqual(settings["model"] as? String, "p:m")
        XCTAssertEqual(settings["reasoning"] as? String, "medium")

        let cleared = try jsonObject(ChatWire.encode(
            ChatClientCommand.configure(ChatSettingsChange(model: nil, reasoning: nil))))
        let clearedSettings = try XCTUnwrap((cleared["data"] as? [String: Any])?["settings"] as? [String: Any])
        XCTAssertTrue(clearedSettings["model"] is NSNull)
        XCTAssertTrue(clearedSettings["reasoning"] is NSNull)
    }

    func testDecideIsWrappedInAdjacentData() throws {
        // ClientCommand is adjacently tagged: struct variants live under `data`.
        let allow = try jsonObject(ChatWire.encode(ChatClientCommand.decide(id: 12, allow: true)))
        XCTAssertEqual(allow["type"] as? String, "decide")
        let allowData = try XCTUnwrap(allow["data"] as? [String: Any])
        XCTAssertEqual(allowData["id"] as? Int, 12)
        XCTAssertEqual(allowData["allow"] as? Bool, true)
        XCTAssertEqual(Set(allow.keys), ["type", "data"])
        XCTAssertEqual(Set(allowData.keys), ["id", "allow"])

        let deny = try jsonObject(ChatWire.encode(ChatClientCommand.decide(id: 12, allow: false)))
        XCTAssertEqual((deny["data"] as? [String: Any])?["allow"] as? Bool, false)
    }

    func testUpdateThreadOmitsNilFields() throws {
        let permissionOnly = try jsonObject(ChatWire.encode(ChatUpdateThread(permission: "chat", approval: nil)))
        XCTAssertEqual(Set(permissionOnly.keys), ["permission"])
        XCTAssertEqual(permissionOnly["permission"] as? String, "chat")

        let approvalOnly = try jsonObject(ChatWire.encode(ChatUpdateThread(permission: nil, approval: "yolo")))
        XCTAssertEqual(Set(approvalOnly.keys), ["approval"])
        XCTAssertEqual(approvalOnly["approval"] as? String, "yolo")

        let empty = try jsonObject(ChatWire.encode(ChatUpdateThread(permission: nil, approval: nil)))
        XCTAssertTrue(empty.isEmpty)

        XCTAssertEqual(try ChatWire.encode(ChatEmptyBody()), "{}")
    }
}

// MARK: - Framing

final class ChatFrameAssemblerTests: XCTestCase {
    func testTextFrameCompletesImmediately() throws {
        var assembler = ChatFrameAssembler()
        let record = try assembler.ingest(.string(#"{"type":"end"}"#))
        XCTAssertEqual(record, data(#"{"type":"end"}"#))
        XCTAssertFalse(assembler.isAssembling)
    }

    func testBinaryChunksReassembleUntilEmptyTerminator() throws {
        var assembler = ChatFrameAssembler()
        XCTAssertNil(try assembler.ingest(.data(data("{\"a\":"))))
        XCTAssertTrue(assembler.isAssembling)
        XCTAssertNil(try assembler.ingest(.data(data("1}"))))
        let record = try assembler.ingest(.data(Data()))
        XCTAssertEqual(record, data("{\"a\":1}"))
        XCTAssertFalse(assembler.isAssembling)
        // The next text record works after a chunked one.
        XCTAssertEqual(try assembler.ingest(.string("next")), data("next"))
    }

    func testEmptyBinaryWithoutChunksIsIgnored() throws {
        var assembler = ChatFrameAssembler()
        XCTAssertNil(try assembler.ingest(.data(Data())))
        XCTAssertEqual(try assembler.ingest(.string("ok")), data("ok"))
    }

    func testTextMidRecordThrowsAndResets() throws {
        var assembler = ChatFrameAssembler()
        XCTAssertNil(try assembler.ingest(.data(data("part"))))
        XCTAssertThrowsError(try assembler.ingest(.string("oops"))) { error in
            guard case ChatError.protocolError = error else {
                return XCTFail("unexpected error \(error)")
            }
        }
        XCTAssertFalse(assembler.isAssembling)
        XCTAssertEqual(try assembler.ingest(.string("fresh")), data("fresh"))
    }

    func testOversizeRecordThrowsAndResets() throws {
        var assembler = ChatFrameAssembler(maxRecord: 4)
        XCTAssertNil(try assembler.ingest(.data(data("abc"))))
        XCTAssertThrowsError(try assembler.ingest(.data(data("def"))))
        XCTAssertFalse(assembler.isAssembling)
        XCTAssertNil(try assembler.ingest(.data(data("ok"))))
        XCTAssertEqual(try assembler.ingest(.data(Data())), data("ok"))
    }
}

// MARK: - Transcript reducer

final class ChatTranscriptTests: XCTestCase {
    private func snapshotStart(
        id: UInt64 = 7,
        active: Bool = false,
        turn: WireTurnStatus = WireTurnStatus(),
        pending: [WirePendingMessage] = []
    ) -> WireSnapshotStart {
        WireSnapshotStart(
            id: id,
            options: WireSessionOptions(provider: "anthropic", model: "claude", reasoning: .high),
            permission: "write",
            approval: "ask",
            count: 0,
            active: active,
            turn: turn,
            pending: pending)
    }

    func testSnapshotHistoryBuildsRows() throws {
        let items: [WireServerItem] = [
            try serverItem(#"{"kind":"message","data":{"role":"user","parts":[{"kind":"text","text":"Fix the bug"}]}}"#),
            try serverItem(#"{"kind":"message","data":{"role":"assistant","parts":[{"kind":"reasoning","text":"Looking."},{"kind":"text","text":"Checking the files."},{"kind":"tool_call","id":"c1","name":"bash","arguments":{"command":"ls"}}]}}"#),
            try serverItem(#"{"kind":"message","data":{"role":"tool","results":[{"id":"c1","tool":"bash","status":"ok","output":{"text":"main.swift","annotation":"exit 0"}}]}}"#),
            try serverItem(#"{"kind":"message","data":{"role":"notice","kind":"subagent.report","title":"Subagent Ada · worker · task 1 · idle","body":"All good","meta":{"child":"Ada"}}}"#),
            try serverItem(#"{"kind":"compaction","data":{"kind":"started","data":{"id":1,"automatic":true}}}"#),
            try serverItem(#"{"kind":"compaction","data":{"kind":"ended","data":{"id":1,"outcome":{"kind":"completed","data":{"summary":"Earlier work","covered_messages":6,"estimated_tokens":700}}}}}"#),
            try serverItem(#"{"kind":"configured","data":{"provider":"anthropic","model":"claude","context_window":200000,"reasoning":"high"}}"#),
            try serverItem(#"{"kind":"custom","data":{"kind":"status","data":{"kind":"requested","data":{"id":2}}}}"#),
            try serverItem(#"{"kind":"custom","data":{"kind":"status","data":{"kind":"received","data":{"id":2,"report":{"summary":"On track","completed":["A"],"in_progress":[],"blockers":[],"next_steps":["B"]}}}}}"#),
            try serverItem(#"{"kind":"message","data":{"role":"system","text":"secret prompt"}}"#),
        ]
        var transcript = ChatTranscript()
        let now = Date(timeIntervalSince1970: 1000)
        transcript.loadSnapshot(start: snapshotStart(active: true, turn: WireTurnStatus(active: 4)), items: items, now: now)

        XCTAssertEqual(transcript.options.provider, "anthropic")
        XCTAssertEqual(transcript.permission, "write")
        XCTAssertEqual(transcript.approvalMode, "ask")
        XCTAssertTrue(transcript.active)
        XCTAssertEqual(transcript.turn.active, 4)
        XCTAssertEqual(transcript.live.startedAt, now)
        XCTAssertFalse(transcript.isEmpty)
        XCTAssertTrue(transcript.isThinking)

        let kinds = transcript.entries.map { entry -> String in
            switch entry {
            case .user: return "user"
            case .assistant: return "assistant"
            case .tool: return "tool"
            case .notice: return "notice"
            case .compaction: return "compaction"
            case .status: return "status"
            case .configured: return "configured"
            case .error: return "error"
            }
        }
        XCTAssertEqual(kinds, ["user", "assistant", "tool", "notice", "compaction", "configured", "status"])

        guard case .user(let user) = transcript.entries[0] else { return XCTFail("expected user bubble") }
        XCTAssertEqual(user.text, "Fix the bug")

        guard case .assistant(let assistant) = transcript.entries[1] else { return XCTFail("expected assistant bubble") }
        XCTAssertEqual(assistant.parts, [.reasoning("Looking."), .text("Checking the files.")])
        XCTAssertFalse(assistant.interrupted)

        guard case .tool(let tool) = transcript.entries[2] else { return XCTFail("expected tool row") }
        XCTAssertEqual(tool.callID, "c1")
        XCTAssertEqual(tool.name, "bash")
        XCTAssertEqual(tool.status, .ok)
        XCTAssertEqual(tool.arguments, .object(["command": .string("ls")]))
        XCTAssertEqual(tool.output?.text, "main.swift")
        XCTAssertEqual(tool.summaryLine, "exit 0")

        guard case .notice(let notice) = transcript.entries[3] else { return XCTFail("expected notice") }
        XCTAssertEqual(notice.presentation.label, "Ada")
        XCTAssertEqual(notice.presentation.body, "All good")

        guard case .compaction(let compaction) = transcript.entries[4] else { return XCTFail("expected compaction") }
        XCTAssertFalse(compaction.isRunning)
        XCTAssertEqual(compaction.outcome, .completed(summary: "Earlier work", coveredMessages: 6, estimatedTokens: 700))

        guard case .configured(let configured) = transcript.entries[5] else { return XCTFail("expected configured") }
        XCTAssertEqual(configured.provider, "anthropic")
        XCTAssertEqual(configured.reasoning, .high)

        guard case .status(let status) = transcript.entries[6] else { return XCTFail("expected status") }
        guard case .received(let report) = status.state else { return XCTFail("expected received report") }
        XCTAssertEqual(report.summary, "On track")
    }

    func testStreamingTurnLifecycleWithToolReviewAndApproval() throws {
        var transcript = ChatTranscript()
        let start = Date(timeIntervalSince1970: 500)
        transcript.apply(try agentEvent(#""kind":"turn_started","turn":1"#), now: start)
        XCTAssertTrue(transcript.active)
        XCTAssertEqual(transcript.live.turnID, 1)
        XCTAssertEqual(transcript.turn.active, 1)
        XCTAssertNil(transcript.turn.last_outcome)
        XCTAssertEqual(transcript.live.startedAt, start)
        XCTAssertTrue(transcript.isThinking)

        transcript.apply(try agentEvent(#""kind":"reasoning_requested""#), now: start)
        XCTAssertTrue(transcript.live.reasoningRequested)
        transcript.apply(try agentEvent(#""kind":"delta","delta":{"kind":"reasoning","text":"Hmm"}"#), now: start)
        transcript.apply(try agentEvent(#""kind":"delta","delta":{"kind":"text","text":"Hel"}"#), now: start)
        transcript.apply(try agentEvent(#""kind":"delta","delta":{"kind":"text","text":"lo"}"#), now: start)
        transcript.apply(try agentEvent(#""kind":"delta","delta":{"kind":"tool_call_started","id":"c1","name":"bash"}"#), now: start)
        transcript.apply(try agentEvent(#""kind":"delta","delta":{"kind":"tool_call_arguments","id":"c1","arguments":{"command":"ls"}}"#), now: start)
        XCTAssertEqual(transcript.live.reasoning, "Hmm")
        XCTAssertEqual(transcript.live.text, "Hello")
        XCTAssertEqual(transcript.live.toolDrafts, [ToolDraft(id: "c1", name: "bash", arguments: .object(["command": .string("ls")]))])
        XCTAssertFalse(transcript.isThinking)

        // Committed assistant message clears the draft and adds the tool row.
        transcript.apply(try agentEvent(#""kind":"committed","content":{"role":"assistant","parts":[{"kind":"reasoning","text":"Hmm"},{"kind":"text","text":"Hello"},{"kind":"tool_call","id":"c1","name":"bash","arguments":{"command":"ls"}}]}"#))
        XCTAssertEqual(transcript.entries.count, 2)
        XCTAssertFalse(transcript.live.hasContent)
        XCTAssertFalse(transcript.live.reasoningRequested)
        guard case .assistant(let bubble) = transcript.entries[0] else { return XCTFail("expected assistant") }
        XCTAssertEqual(bubble.parts, [.reasoning("Hmm"), .text("Hello")])
        guard case .tool(let pendingTool) = transcript.entries[1] else { return XCTFail("expected tool") }
        XCTAssertEqual(pendingTool.status, .pending)
        XCTAssertEqual(pendingTool.statusLabel, "Queued")

        // ToolRequested runs it in place — no duplicate row.
        transcript.apply(try agentEvent(#""kind":"tool_requested","call":{"id":"c1","name":"bash","arguments":{"command":"ls -la"}}"#))
        XCTAssertEqual(transcript.entries.count, 2)
        guard case .tool(let running) = transcript.entries[1] else { return XCTFail("expected tool") }
        XCTAssertEqual(running.status, .running)
        XCTAssertEqual(running.arguments, .object(["command": .string("ls -la")]))
        XCTAssertTrue(running.isRunning)

        // Auto-review progress.
        transcript.apply(try decodeEvent(#"{"type":"review","data":{"phase":"started","call_id":"c1","tool":"bash","gate_reason":"writes outside workspace"}}"#))
        guard case .tool(let reviewing) = transcript.entries[1] else { return XCTFail("expected tool") }
        XCTAssertEqual(reviewing.review?.reviewing, true)
        XCTAssertEqual(reviewing.statusLabel, "Reviewing")

        transcript.apply(try decodeEvent(#"{"type":"review","data":{"phase":"finished","call_id":"c1","tool":"bash","decision":"ask","reason":"outside the workspace"}}"#))
        guard case .tool(let reviewed) = transcript.entries[1] else { return XCTFail("expected tool") }
        XCTAssertEqual(reviewed.review?.reviewing, false)
        XCTAssertEqual(reviewed.review?.decision, "ask")
        XCTAssertEqual(reviewed.review?.reason, "outside the workspace")
        XCTAssertEqual(reviewed.statusLabel, "Running")

        // Approval arrives: attached to the tool row and queued for the tray.
        transcript.apply(try decodeEvent(#"{"type":"approval","data":{"id":5,"call":{"id":"c1","name":"bash","arguments":{"command":"ls -la"}},"reason":"outside the workspace"}}"#))
        XCTAssertEqual(transcript.entries.count, 2)
        XCTAssertEqual(transcript.approvals.count, 1)
        XCTAssertEqual(transcript.approvals[0].id, 5)
        XCTAssertEqual(transcript.approvals[0].reason, "outside the workspace")
        guard case .tool(let waiting) = transcript.entries[1] else { return XCTFail("expected tool") }
        XCTAssertEqual(waiting.approvalID, 5)
        XCTAssertEqual(waiting.statusLabel, "Needs approval")
        XCTAssertEqual(transcript.approval(for: waiting)?.id, 5)
        XCTAssertTrue(transcript.hasPendingApproval)

        // Deciding state while the decision is in flight.
        transcript.setApprovalDeciding(id: 5, allow: true)
        XCTAssertEqual(transcript.approvals[0].deciding, true)
        transcript.clearApprovalDeciding(id: 5)
        XCTAssertNil(transcript.approvals[0].deciding)

        // Settled resolves the approval and clears the tool's badge.
        transcript.apply(try decodeEvent(#"{"type":"settled","data":5}"#))
        XCTAssertTrue(transcript.approvals.isEmpty)
        guard case .tool(let settled) = transcript.entries[1] else { return XCTFail("expected tool") }
        XCTAssertNil(settled.approvalID)
        XCTAssertEqual(settled.statusLabel, "Running")

        transcript.apply(try agentEvent(#""kind":"tool_finished","id":"c1","tool":"bash","status":"ok","output":{"text":"file.txt","annotation":"exit 0"}"#))
        guard case .tool(let finished) = transcript.entries[1] else { return XCTFail("expected tool") }
        XCTAssertEqual(finished.status, .ok)
        XCTAssertEqual(finished.output?.text, "file.txt")
        XCTAssertEqual(finished.summaryLine, "exit 0")
        XCTAssertFalse(finished.isRunning)

        transcript.apply(try agentEvent(#""kind":"committed","content":{"role":"assistant","parts":[{"kind":"text","text":"Done."}]}"#))
        XCTAssertEqual(transcript.entries.count, 3)
        guard case .assistant(let final) = transcript.entries[2] else { return XCTFail("expected final assistant") }
        XCTAssertEqual(final.parts, [.text("Done.")])

        transcript.apply(try agentEvent(#""kind":"turn_finished","turn":1,"outcome":"completed""#))
        XCTAssertFalse(transcript.active)
        XCTAssertNil(transcript.turn.active)
        XCTAssertEqual(transcript.turn.last_outcome, "completed")
        XCTAssertFalse(transcript.retryable)
        let effects = transcript.apply(try agentEvent(#""kind":"idle","reason":"turn_complete""#))
        XCTAssertFalse(effects.serverShutdown)
        XCTAssertFalse(transcript.active)
        XCTAssertEqual(transcript.entries.count, 3)
    }

    func testCancelMidStreamFoldsDraftAndRetryState() throws {
        var transcript = ChatTranscript()
        transcript.apply(try agentEvent(#""kind":"turn_started","turn":1"#))
        transcript.apply(try agentEvent(#""kind":"delta","delta":{"kind":"text","text":"Partial answer"}"#))
        transcript.apply(try agentEvent(#""kind":"turn_finished","turn":1,"outcome":"cancelled""#))
        XCTAssertFalse(transcript.active)
        XCTAssertEqual(transcript.turn.last_outcome, "cancelled")
        XCTAssertTrue(transcript.retryable)
        XCTAssertFalse(transcript.live.hasContent)
        XCTAssertEqual(transcript.entries.count, 1)
        guard case .assistant(let draft) = transcript.entries[0] else { return XCTFail("expected folded draft") }
        XCTAssertEqual(draft.parts, [.text("Partial answer")])
        XCTAssertTrue(draft.interrupted)

        transcript.apply(try agentEvent(#""kind":"idle","reason":"turn_complete""#))
        XCTAssertTrue(transcript.retryable)

        // Retry clears the retryable state as soon as the next turn starts.
        transcript.apply(try agentEvent(#""kind":"turn_started","turn":2"#))
        XCTAssertFalse(transcript.retryable)
        XCTAssertEqual(transcript.entries.count, 1)

        // Cancelling with no output leaves a quiet notice instead of an empty bubble.
        transcript.apply(try agentEvent(#""kind":"turn_finished","turn":2,"outcome":"cancelled""#))
        XCTAssertEqual(transcript.entries.count, 2)
        guard case .notice(let cancelled) = transcript.entries[1] else { return XCTFail("expected cancel notice") }
        XCTAssertEqual(cancelled.presentation.label, "Response cancelled")
        XCTAssertTrue(cancelled.presentation.body.isEmpty)
        XCTAssertTrue(transcript.retryable)

        // A rejected retry with "nothing to retry" clears the retry affordance.
        transcript.apply(try agentEvent(#""kind":"retry_rejected","reason":"nothing to retry""#))
        XCTAssertFalse(transcript.retryable)
        guard case .notice(let rejected) = transcript.entries[2] else { return XCTFail("expected retry notice") }
        XCTAssertEqual(rejected.presentation.label, "Retry")
        XCTAssertEqual(rejected.presentation.body, "nothing to retry")
    }

    func testInterruptedFoldKeepsReasoningOnlyDrafts() throws {
        var transcript = ChatTranscript()
        transcript.apply(try agentEvent(#""kind":"turn_started","turn":1"#))
        transcript.apply(try agentEvent(#""kind":"delta","delta":{"kind":"reasoning","text":"thinking hard"}"#))
        transcript.apply(try agentEvent(#""kind":"turn_finished","turn":1,"outcome":"interrupted""#))
        guard case .assistant(let draft) = try XCTUnwrap(transcript.entries.first) else {
            return XCTFail("expected folded draft")
        }
        XCTAssertEqual(draft.parts, [.reasoning("thinking hard")])
        XCTAssertTrue(draft.interrupted)
        XCTAssertEqual(transcript.turn.last_outcome, "interrupted")
        XCTAssertTrue(transcript.retryable)
    }

    func testQueueUpdatesAndRejections() throws {
        var transcript = ChatTranscript()
        transcript.apply(try agentEvent(#""kind":"queue_updated","pending":[{"id":4,"kind":"say","text":"first"},{"id":5,"kind":"interject","text":"second"}]"#))
        XCTAssertEqual(transcript.queue.count, 2)
        XCTAssertEqual(transcript.queue[1].isInterjection, true)
        XCTAssertEqual(transcript.queue[0].isInterjection, false)

        transcript.apply(try agentEvent(#""kind":"queue_drop_rejected","id":4,"reason":"message already sent""#))
        guard case .notice(let notice) = try XCTUnwrap(transcript.entries.last) else {
            return XCTFail("expected a queue notice")
        }
        XCTAssertEqual(notice.presentation.label, "Queue")
        XCTAssertTrue(notice.presentation.body.contains("message already sent"))
        XCTAssertTrue(notice.presentation.expandedByDefault)

        // The queued message is committed as a normal user message.
        transcript.apply(try agentEvent(#""kind":"committed","content":{"role":"user","parts":[{"kind":"text","text":"first"}]}"#))
        XCTAssertEqual(transcript.entries.count, 2)
        guard case .user(let bubble) = transcript.entries[1] else {
            return XCTFail("expected user bubble")
        }
        XCTAssertEqual(bubble.text, "first")

        transcript.apply(try agentEvent(#""kind":"queue_updated","pending":[]"#))
        XCTAssertTrue(transcript.queue.isEmpty)
    }

    func testApprovalForUnknownCallCreatesToolRow() throws {
        var transcript = ChatTranscript()
        transcript.apply(try decodeEvent(#"{"type":"approval","data":{"id":7,"subagent":"Ada","call":{"id":"c9","name":"write","arguments":{"path":"a.txt"}},"reason":"overwrite"}}"#))
        XCTAssertEqual(transcript.entries.count, 1)
        guard case .tool(let tool) = transcript.entries[0] else { return XCTFail("expected tool") }
        XCTAssertEqual(tool.callID, "c9")
        XCTAssertEqual(tool.status, .running)
        XCTAssertEqual(tool.approvalID, 7)
        XCTAssertEqual(transcript.approvals.first?.subagent, "Ada")

        transcript.apply(try agentEvent(#""kind":"tool_finished","id":"c9","tool":"write","status":{"denied":"user"},"output":{"text":"the user said no"}"#))
        guard case .tool(let denied) = transcript.entries[0] else { return XCTFail("expected tool") }
        XCTAssertEqual(denied.status, .denied("user"))
        XCTAssertEqual(denied.statusLabel, "Denied")
        XCTAssertNil(denied.approvalID)
        XCTAssertEqual(transcript.entries.count, 1)

        // Settling afterwards is harmless and removes the pending approval.
        transcript.apply(try decodeEvent(#"{"type":"settled","data":7}"#))
        XCTAssertTrue(transcript.approvals.isEmpty)
    }

    func testToolResultWithoutCallAndNoDowngrade() throws {
        var transcript = ChatTranscript()
        transcript.apply(try agentEvent(#""kind":"tool_finished","id":"c5","tool":"read","status":"ok","output":{"text":"contents"}"#))
        guard case .tool(let orphan) = try XCTUnwrap(transcript.entries.first) else {
            return XCTFail("expected tool row")
        }
        XCTAssertEqual(orphan.callID, "c5")
        XCTAssertEqual(orphan.name, "read")
        XCTAssertEqual(orphan.status, .ok)
        XCTAssertEqual(orphan.arguments, .null)

        // A late ToolRequested or Committed must not move a finished call back.
        transcript.apply(try agentEvent(#""kind":"tool_requested","call":{"id":"c5","name":"read","arguments":{"path":"a"}}"#))
        guard case .tool(let updated) = transcript.entries[0] else { return XCTFail("expected tool") }
        XCTAssertEqual(updated.status, .ok)
        XCTAssertEqual(updated.arguments, .object(["path": .string("a")]))

        transcript.apply(try agentEvent(#""kind":"committed","content":{"role":"assistant","parts":[{"kind":"tool_call","id":"c5","name":"read","arguments":{"path":"a"}}]}"#))
        XCTAssertEqual(transcript.entries.count, 1)
        guard case .tool(let stillDone) = transcript.entries[0] else { return XCTFail("expected tool") }
        XCTAssertEqual(stillDone.status, .ok)

        // pending + running keeps running; running + pending (Committed after
        // ToolRequested) also stays running.
        transcript.apply(try agentEvent(#""kind":"committed","content":{"role":"assistant","parts":[{"kind":"tool_call","id":"c6","name":"bash"}]}"#))
        transcript.apply(try agentEvent(#""kind":"tool_requested","call":{"id":"c6","name":"bash","arguments":{"command":"pwd"}}"#))
        transcript.apply(try agentEvent(#""kind":"committed","content":{"role":"assistant","parts":[{"kind":"tool_call","id":"c6","name":"bash"}]}"#))
        guard case .tool(let running) = transcript.entries[1] else { return XCTFail("expected tool") }
        XCTAssertEqual(running.status, .running)
        XCTAssertEqual(running.arguments, .object(["command": .string("pwd")]))
    }

    func testSnapshotActiveWithPreviewAndIdleFold() throws {
        var transcript = ChatTranscript()
        let now = Date(timeIntervalSince1970: 2000)
        transcript.loadSnapshot(
            start: snapshotStart(active: true, turn: WireTurnStatus(active: 3), pending: [WirePendingMessage(id: 8, kind: "say", text: "next")]),
            items: [
                try serverItem(#"{"kind":"message","data":{"role":"user","parts":[{"kind":"text","text":"hi"}]}}"#),
            ],
            now: now)
        XCTAssertTrue(transcript.active)
        XCTAssertTrue(transcript.isThinking)
        XCTAssertEqual(transcript.queue.map(\.id), [8])

        // The server replays uncommitted output as preview deltas after `end`.
        transcript.apply(try agentEvent(#""kind":"delta","delta":{"kind":"text","text":"partial"}"#), now: now.addingTimeInterval(1))
        XCTAssertEqual(transcript.live.text, "partial")
        XCTAssertFalse(transcript.isThinking)
        XCTAssertFalse(transcript.live.startedAt == nil)

        transcript.apply(try agentEvent(#""kind":"idle","reason":"turn_complete""#))
        XCTAssertFalse(transcript.active)
        XCTAssertFalse(transcript.live.hasContent)
        XCTAssertEqual(transcript.entries.count, 2)
        guard case .assistant(let draft) = transcript.entries[1] else { return XCTFail("expected folded draft") }
        XCTAssertEqual(draft.parts, [.text("partial")])
        XCTAssertTrue(draft.interrupted)
    }

    func testCompactionLiveEventsUpdateOneRow() throws {
        var transcript = ChatTranscript()
        transcript.apply(try agentEvent(#""kind":"compaction_started","id":3,"automatic":true,"instructions":"Keep dates""#))
        XCTAssertTrue(transcript.active)
        XCTAssertEqual(transcript.entries.count, 1)
        guard case .compaction(let running) = transcript.entries[0] else { return XCTFail("expected compaction") }
        XCTAssertTrue(running.isRunning)
        XCTAssertTrue(running.automatic)
        XCTAssertEqual(running.instructions, "Keep dates")

        transcript.apply(try agentEvent(#""kind":"compaction_ended","id":3,"outcome":{"kind":"completed","data":{"summary":"Sum","covered_messages":4,"estimated_tokens":500}}"#))
        XCTAssertEqual(transcript.entries.count, 1)
        guard case .compaction(let done) = transcript.entries[0] else { return XCTFail("expected compaction") }
        XCTAssertFalse(done.isRunning)
        XCTAssertEqual(done.outcome, .completed(summary: "Sum", coveredMessages: 4, estimatedTokens: 500))

        // A late Ended for an unseen id still produces a row.
        transcript.apply(try agentEvent(#""kind":"compaction_ended","id":4,"outcome":{"kind":"cancelled"}"#))
        XCTAssertEqual(transcript.entries.count, 2)
        transcript.apply(try agentEvent(#""kind":"idle","reason":"awaiting_input""#))
        XCTAssertFalse(transcript.active)
    }

    func testStatusRecordsUpdateInPlace() throws {
        var transcript = ChatTranscript()
        transcript.apply(try decodeEvent(#"{"type":"item","data":{"kind":"custom","data":{"kind":"status","data":{"kind":"requested","data":{"id":1}}}}}"#))
        XCTAssertEqual(transcript.entries.count, 1)
        guard case .status(let requested) = transcript.entries[0] else { return XCTFail("expected status") }
        XCTAssertEqual(requested.state, .requested)
        XCTAssertEqual(requested.id, "s:1")

        transcript.apply(try decodeEvent(#"{"type":"item","data":{"kind":"custom","data":{"kind":"status","data":{"kind":"received","data":{"id":1,"report":{"summary":"Done","completed":[],"in_progress":[],"blockers":[],"next_steps":[]}}}}}}"#))
        XCTAssertEqual(transcript.entries.count, 1)
        guard case .status(let received) = transcript.entries[0] else { return XCTFail("expected status") }
        guard case .received(let report) = received.state else { return XCTFail("expected received") }
        XCTAssertEqual(report.summary, "Done")

        transcript.apply(try decodeEvent(#"{"type":"item","data":{"kind":"custom","data":{"kind":"status","data":{"kind":"failed","data":{"id":2,"error":"no model"}}}}}"#))
        XCTAssertEqual(transcript.entries.count, 2)
        guard case .status(let failed) = transcript.entries[1] else { return XCTFail("expected status") }
        XCTAssertEqual(failed.state, .failed("no model"))
    }

    func testConfiguredAndThreadUpdates() throws {
        var transcript = ChatTranscript()
        transcript.apply(try agentEvent(#""kind":"configured","model":"claude-x","provider":"anthropic","context_window":200000,"reasoning":"high""#))
        XCTAssertEqual(transcript.options.model, "claude-x")
        XCTAssertEqual(transcript.options.provider, "anthropic")
        XCTAssertEqual(transcript.options.context_window, 200000)
        XCTAssertEqual(transcript.options.reasoning, .high)
        XCTAssertEqual(transcript.entries.count, 1)
        guard case .configured(let row) = transcript.entries[0] else { return XCTFail("expected configured row") }
        XCTAssertEqual(row.model, "claude-x")

        transcript.apply(try agentEvent(#""kind":"configure_failed","reason":"unknown model""#))
        guard case .notice(let notice) = try XCTUnwrap(transcript.entries.last) else {
            return XCTFail("expected notice")
        }
        XCTAssertEqual(notice.presentation.label, "Model")
        XCTAssertEqual(notice.presentation.body, "unknown model")

        let update = WireThreadInfo(
            id: 7, session_id: 3, title: "Renamed", parent_thread_id: nil, fork_point: 0,
            options: WireSessionOptions(provider: "deepseek", model: "deepseek-chat", reasoning: .low),
            permission: "chat", approval: "yolo")
        let effects = transcript.apply(.threadUpdated(update))
        XCTAssertEqual(effects.title, "Renamed")
        XCTAssertEqual(transcript.options.provider, "deepseek")
        XCTAssertEqual(transcript.options.reasoning, .low)
        XCTAssertEqual(transcript.permission, "chat")
        XCTAssertEqual(transcript.approvalMode, "yolo")

        // A partial update leaves missing policy fields untouched.
        let partial = WireThreadInfo(
            id: 7, session_id: 3, title: "Renamed again", parent_thread_id: nil, fork_point: 0,
            options: WireSessionOptions(provider: "deepseek", model: "deepseek-chat"),
            permission: nil, approval: "ask")
        transcript.applyThreadUpdate(partial)
        XCTAssertEqual(transcript.permission, "chat")
        XCTAssertEqual(transcript.approvalMode, "ask")

        let noTitle = transcript.apply(.sessionUpdated(WireSessionInfo(id: 3, workspace_id: 1, main_thread_id: 7, title: "S")))
        XCTAssertNil(noTitle.title)
    }

    func testThreadUpdatesForOtherThreadsAreIgnored() throws {
        var transcript = ChatTranscript()
        transcript.loadSnapshot(
            start: WireSnapshotStart(
                id: 7,
                options: WireSessionOptions(provider: "anthropic", model: "claude"),
                permission: "write",
                approval: "ask"),
            items: [])
        XCTAssertEqual(transcript.threadID, 7)

        let sibling = WireThreadInfo(
            id: 9, session_id: 3, title: "Sibling", parent_thread_id: nil, fork_point: 0,
            options: WireSessionOptions(provider: "other", model: "other-model"),
            permission: "chat", approval: "yolo")
        let ignored = transcript.apply(.threadUpdated(sibling))
        XCTAssertNil(ignored.title)
        XCTAssertEqual(transcript.options.provider, "anthropic")
        XCTAssertEqual(transcript.permission, "write")
        XCTAssertEqual(transcript.approvalMode, "ask")

        let mine = WireThreadInfo(
            id: 7, session_id: 3, title: "Mine", parent_thread_id: nil, fork_point: 0,
            options: WireSessionOptions(provider: "anthropic", model: "claude-2"),
            permission: "read_only", approval: "auto_review")
        let applied = transcript.apply(.threadUpdated(mine))
        XCTAssertEqual(applied.title, "Mine")
        XCTAssertEqual(transcript.options.model, "claude-2")
        XCTAssertEqual(transcript.permission, "read_only")
        XCTAssertEqual(transcript.approvalMode, "auto_review")
    }

    func testWorkerWarningFailureAndSubagentActivity() throws {
        var transcript = ChatTranscript()
        transcript.apply(.workerWarning("Worker unavailable: nope"))
        guard case .notice(let warning) = try XCTUnwrap(transcript.entries.last) else {
            return XCTFail("expected worker notice")
        }
        XCTAssertEqual(warning.presentation.label, "Worker warning")
        XCTAssertEqual(warning.presentation.body, "Worker unavailable: nope")
        XCTAssertTrue(warning.presentation.expandedByDefault)

        transcript.apply(try agentEvent(#""kind":"turn_started","turn":1"#))
        transcript.apply(try agentEvent(#""kind":"subagent_activity","running":2,"waiting":true,"instances":[{"id":"a","role":"worker","model":"m","task":"t1","running":true,"queued":0},{"id":"b","role":"reviewer","model":"m","task":"t2","running":false,"queued":1}]"#))
        XCTAssertEqual(transcript.subagents?.running, 2)
        XCTAssertEqual(transcript.subagents?.waiting, true)
        XCTAssertEqual(transcript.subagents?.instances.count, 2)

        transcript.apply(try agentEvent(#""kind":"child_stopped","child":5,"error":"crashed""#))
        guard case .notice(let stopped) = try XCTUnwrap(transcript.entries.last) else {
            return XCTFail("expected stopped notice")
        }
        XCTAssertEqual(stopped.presentation.label, "Worker stopped")
        XCTAssertEqual(stopped.presentation.body, "crashed")

        let countBefore = transcript.entries.count
        transcript.apply(try agentEvent(#""kind":"child_spawned","child":5"#))
        transcript.apply(try agentEvent(#""kind":"child_said","child":5,"text":"hello""#))
        transcript.apply(try agentEvent(#""kind":"child_stopped","child":5,"error":null"#))
        XCTAssertEqual(transcript.entries.count, countBefore)

        transcript.apply(try agentEvent(#""kind":"failed","error":"provider exploded""#))
        guard case .error(let errorRow) = try XCTUnwrap(transcript.entries.last) else {
            return XCTFail("expected error row")
        }
        XCTAssertEqual(errorRow.message, "provider exploded")

        transcript.apply(try agentEvent(#""kind":"turn_finished","turn":1,"outcome":"failed""#))
        XCTAssertNil(transcript.subagents)
        XCTAssertEqual(transcript.turn.last_outcome, "failed")
        XCTAssertTrue(transcript.retryable)
        // Failed outcomes rely on the Failed event's error row, not a notice.
        let afterFinish = transcript.entries.count
        transcript.apply(try agentEvent(#""kind":"idle","reason":"turn_complete""#))
        XCTAssertEqual(transcript.entries.count, afterFinish)
    }

    func testServerShutdownIdleIsReported() throws {
        var transcript = ChatTranscript()
        let effects = transcript.apply(try agentEvent(#""kind":"idle","reason":"shutdown""#))
        XCTAssertTrue(effects.serverShutdown)
        XCTAssertFalse(transcript.active)
    }

    func testUnknownAndUnsupportedInputsAreTolerated() throws {
        var transcript = ChatTranscript()
        let before = transcript.revision
        transcript.apply(.unknown(type: "future"))
        transcript.apply(try agentEvent(#""kind":"future_event","x":1"#))
        transcript.apply(try decodeEvent(#"{"type":"item","data":{"kind":"future_record","data":{}}}"#))
        transcript.apply(try decodeEvent(#"{"type":"item","data":{"kind":"custom","data":{"kind":"mystery","data":{}}}}"#))
        transcript.apply(try decodeEvent(#"{"type":"item","data":{"kind":"message","data":{"role":"future_role","stuff":1}}}"#))
        XCTAssertTrue(transcript.entries.isEmpty)
        XCTAssertGreaterThan(transcript.revision, before)
        XCTAssertEqual(transcript.revision, before + 5)
    }

    func testRetryableRules() {
        XCTAssertFalse(ChatTurnOutcome.isRetryable(nil))
        XCTAssertFalse(ChatTurnOutcome.isRetryable("completed"))
        XCTAssertTrue(ChatTurnOutcome.isRetryable("cancelled"))
        XCTAssertTrue(ChatTurnOutcome.isRetryable("failed"))
        XCTAssertTrue(ChatTurnOutcome.isRetryable("interrupted"))
        XCTAssertNil(ChatTurnOutcome.label("completed"))
        XCTAssertEqual(ChatTurnOutcome.label("cancelled"), "Cancelled")

        var transcript = ChatTranscript()
        transcript.turn = WireTurnStatus(active: 2, last_outcome: "cancelled")
        XCTAssertFalse(transcript.retryable)
        transcript.turn = WireTurnStatus(active: nil, last_outcome: "cancelled")
        XCTAssertTrue(transcript.retryable)
        transcript.active = true
        XCTAssertFalse(transcript.retryable)
    }

    func testModelDetailsLookup() {
        let details = WireModelDetails(context: 128000, tools: true, image: true, efforts: ["low", "high"])
        let providers = [WireProviderInfo(id: "anthropic", models: ["claude"], details: ["claude": details])]
        var transcript = ChatTranscript()
        transcript.options = WireSessionOptions(provider: "anthropic", model: "claude")
        XCTAssertEqual(transcript.modelDetails(in: providers), details)
        transcript.options.model = "other"
        XCTAssertNil(transcript.modelDetails(in: providers))
        XCTAssertNil(transcript.modelDetails(in: nil))
    }

    func testPlainTextExport() throws {
        var transcript = ChatTranscript()
        transcript.apply(try agentEvent(#""kind":"committed","content":{"role":"user","parts":[{"kind":"text","text":"Fix it"}]}"#))
        transcript.apply(try agentEvent(#""kind":"committed","content":{"role":"assistant","parts":[{"kind":"reasoning","text":"Hmm"},{"kind":"text","text":"On it."}]}"#))
        transcript.apply(try agentEvent(#""kind":"tool_requested","call":{"id":"c1","name":"bash","arguments":{"command":"ls"}}"#))
        transcript.apply(try agentEvent(#""kind":"tool_finished","id":"c1","tool":"bash","status":"ok","output":{"text":"a.txt"}"#))
        transcript.apply(try agentEvent(#""kind":"failed","error":"boom""#))
        let text = transcript.plainText(title: "Thread")
        XCTAssertTrue(text.contains("# Thread"))
        XCTAssertTrue(text.contains("You: Fix it"))
        XCTAssertTrue(text.contains("On it."))
        XCTAssertTrue(text.contains("[Thinking]\nHmm"))
        XCTAssertTrue(text.contains("[Tool bash: Done] ls"))
        XCTAssertTrue(text.contains("a.txt"))
        XCTAssertTrue(text.contains("[Error] boom"))
    }
}

// MARK: - Markdown

final class ChatMarkdownTests: XCTestCase {
    func testHeadingsParagraphsAndRules() {
        XCTAssertEqual(MarkdownParser.parse(""), [])
        XCTAssertEqual(
            MarkdownParser.parse("# Title\n\nSome **bold** text."),
            [.heading(level: 1, text: "Title"), .paragraph("Some **bold** text.")])
        XCTAssertEqual(
            MarkdownParser.parse("## Sub ##\n### Three\n#### Four\n##### Five\n###### Six\n####### Seven"),
            [
                .heading(level: 2, text: "Sub"),
                .heading(level: 3, text: "Three"),
                .heading(level: 4, text: "Four"),
                .heading(level: 5, text: "Five"),
                .heading(level: 6, text: "Six"),
                .paragraph("####### Seven"),
            ])
        XCTAssertEqual(MarkdownParser.parse("#hashtag"), [.paragraph("#hashtag")])
        XCTAssertEqual(MarkdownParser.parse("---\n\n***\n\n_ _ _"), [.rule, .rule, .rule])
        XCTAssertEqual(MarkdownParser.parse("**bold**"), [.paragraph("**bold**")])
    }

    func testParagraphBreaks() {
        XCTAssertEqual(MarkdownParser.parse("line one\nline two"), [.paragraph("line one line two")])
        XCTAssertEqual(MarkdownParser.parse("line one  \nline two"), [.paragraph("line one\nline two")])
        XCTAssertEqual(MarkdownParser.parse("line one\\\nline two"), [.paragraph("line one\nline two")])
        XCTAssertEqual(
            MarkdownParser.parse("first paragraph\n\nsecond paragraph"),
            [.paragraph("first paragraph"), .paragraph("second paragraph")])
        XCTAssertEqual(
            MarkdownParser.parse("before\n# Heading\nafter"),
            [.paragraph("before"), .heading(level: 1, text: "Heading"), .paragraph("after")])
    }

    func testFencedCodeBlocks() {
        XCTAssertEqual(
            MarkdownParser.parse("```swift\nlet x = 1\nprint(x)\n```"),
            [.code(language: "swift", code: "let x = 1\nprint(x)")])
        XCTAssertEqual(
            MarkdownParser.parse("~~~\nplain text\n~~~"),
            [.code(language: nil, code: "plain text")])
        XCTAssertEqual(
            MarkdownParser.parse("```py extra info\nprint(1)\n```"),
            [.code(language: "py", code: "print(1)")])
        // An unclosed fence runs to the end of the message.
        XCTAssertEqual(
            MarkdownParser.parse("Here:\n```json\n{\"a\": 1}"),
            [.paragraph("Here:"), .code(language: "json", code: "{\"a\": 1}")])
        // Inner backtick lines shorter than the fence stay code.
        XCTAssertEqual(
            MarkdownParser.parse("````\n```\ninner\n```\n````"),
            [.code(language: nil, code: "```\ninner\n```")])
        XCTAssertEqual(
            MarkdownParser.parse("text ```inline``` here"),
            [.paragraph("text ```inline``` here")])
        XCTAssertEqual(
            MarkdownParser.parse("```swift\nlet a = 1\n```\nAfter"),
            [.code(language: "swift", code: "let a = 1"), .paragraph("After")])
    }

    func testLists() {
        XCTAssertEqual(
            MarkdownParser.parse("- one\n- two\n  continued\n- three"),
            [.list([
                MarkdownListItem(indent: 0, ordered: false, number: nil, text: "one"),
                MarkdownListItem(indent: 0, ordered: false, number: nil, text: "two continued"),
                MarkdownListItem(indent: 0, ordered: false, number: nil, text: "three"),
            ])])
        XCTAssertEqual(
            MarkdownParser.parse("1. first\n2. second\n10. tenth"),
            [.list([
                MarkdownListItem(indent: 0, ordered: true, number: 1, text: "first"),
                MarkdownListItem(indent: 0, ordered: true, number: 2, text: "second"),
                MarkdownListItem(indent: 0, ordered: true, number: 10, text: "tenth"),
            ])])
        XCTAssertEqual(
            MarkdownParser.parse("1) paren\n* star\n+ plus"),
            [.list([
                MarkdownListItem(indent: 0, ordered: true, number: 1, text: "paren"),
                MarkdownListItem(indent: 0, ordered: false, number: nil, text: "star"),
                MarkdownListItem(indent: 0, ordered: false, number: nil, text: "plus"),
            ])])
        XCTAssertEqual(
            MarkdownParser.parse("10. ten\n    - sub\n        - deeper"),
            [.list([
                MarkdownListItem(indent: 0, ordered: true, number: 10, text: "ten"),
                MarkdownListItem(indent: 2, ordered: false, number: nil, text: "sub"),
                MarkdownListItem(indent: 4, ordered: false, number: nil, text: "deeper"),
            ])])
        XCTAssertEqual(MarkdownParser.parse("-not a list"), [.paragraph("-not a list")])
        XCTAssertEqual(
            MarkdownParser.parse("- one\n\nafter"),
            [
                .list([MarkdownListItem(indent: 0, ordered: false, number: nil, text: "one")]),
                .paragraph("after"),
            ])
        XCTAssertEqual(
            MarkdownParser.parse("- item\n  ```code``` line"),
            [.list([MarkdownListItem(indent: 0, ordered: false, number: nil, text: "item ```code``` line")])])
    }

    func testQuotes() {
        XCTAssertEqual(
            MarkdownParser.parse("> one\n> two\n\nafter"),
            [.quote("one\ntwo"), .paragraph("after")])
        XCTAssertEqual(MarkdownParser.parse("> quoted **bold**"), [.quote("quoted **bold**")])
        XCTAssertEqual(MarkdownParser.parse(">no space"), [.quote("no space")])
    }

    func testTables() {
        XCTAssertEqual(
            MarkdownParser.parse("| Name | Value |\n| --- | :---: |\n| a | 1 |\n| b | 2 |\nafter"),
            [
                .table(headers: ["Name", "Value"], rows: [["a", "1"], ["b", "2"]]),
                .paragraph("after"),
            ])
        XCTAssertEqual(
            MarkdownParser.parse("A | B\n---|---\n1 | 2"),
            [.table(headers: ["A", "B"], rows: [["1", "2"]])])
        XCTAssertEqual(
            MarkdownParser.parse("| a \\| b | c |\n|---|---|\n| 1 | 2 |"),
            [.table(headers: ["a | b", "c"], rows: [["1", "2"]])])
        // Missing cells are kept short; the renderer pads them.
        XCTAssertEqual(
            MarkdownParser.parse("| A | B |\n|---|---|\n| 1 |"),
            [.table(headers: ["A", "B"], rows: [["1"]])])
    }

    func testMixedDocumentAndCRLF() {
        let source = "Intro\r\n\r\n## Plan\r\n\r\n1. Read\r\n2. Write\r\n\r\n```sh\r\nls\r\n```\r\n\r\n> Note\r\n\r\n---\r\n\r\nDone."
        XCTAssertEqual(
            MarkdownParser.parse(source),
            [
                .paragraph("Intro"),
                .heading(level: 2, text: "Plan"),
                .list([
                    MarkdownListItem(indent: 0, ordered: true, number: 1, text: "Read"),
                    MarkdownListItem(indent: 0, ordered: true, number: 2, text: "Write"),
                ]),
                .code(language: "sh", code: "ls"),
                .quote("Note"),
                .rule,
                .paragraph("Done."),
            ])
    }
}

// MARK: - Support

final class ChatSupportTests: XCTestCase {
    func testTokenCountFormatting() {
        XCTAssertNil(ChatFormat.tokenCount(nil))
        XCTAssertNil(ChatFormat.tokenCount(0))
        XCTAssertEqual(ChatFormat.tokenCount(950), "950 tokens")
        XCTAssertEqual(ChatFormat.tokenCount(1500), "1.5k tokens")
        XCTAssertEqual(ChatFormat.tokenCount(64000), "64k tokens")
        XCTAssertEqual(ChatFormat.tokenCount(200000), "200k tokens")
        XCTAssertEqual(ChatFormat.tokenCount(1_000_000), "1M tokens")
        XCTAssertEqual(ChatFormat.tokenCount(1_500_000), "1.5M tokens")
    }

    func testRelativeTimeFormatting() {
        let now = Date(timeIntervalSince1970: 10_000)
        XCTAssertEqual(ChatFormat.relativeTime(since: now.addingTimeInterval(-2), now: now), "just now")
        XCTAssertEqual(ChatFormat.relativeTime(since: now.addingTimeInterval(-30), now: now), "30s ago")
        XCTAssertEqual(ChatFormat.relativeTime(since: now.addingTimeInterval(-120), now: now), "2m ago")
        XCTAssertEqual(ChatFormat.relativeTime(since: now.addingTimeInterval(-7200), now: now), "2h ago")
    }

    func testDetectMediaTypeFromMagicBytes() {
        XCTAssertEqual(ImagePrep.detectMediaType(Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0])), "image/png")
        XCTAssertEqual(ImagePrep.detectMediaType(Data([0xFF, 0xD8, 0xFF, 0xE0])), "image/jpeg")
        XCTAssertEqual(ImagePrep.detectMediaType(Data("GIF89a".utf8)), "image/gif")
        XCTAssertEqual(ImagePrep.detectMediaType(Data("GIF87a".utf8)), "image/gif")
        XCTAssertEqual(ImagePrep.detectMediaType(Data("RIFF\u{0}\u{0}\u{0}\u{0}WEBPVP8 ".utf8)), "image/webp")
        XCTAssertNil(ImagePrep.detectMediaType(Data("hello".utf8)))
        XCTAssertNil(ImagePrep.detectMediaType(Data()))
    }

    func testImagePrepPassesThroughSmallPNGAndTranscodesOtherFormats() throws {
        let png = try makeImageData(type: .png, width: 8, height: 8)
        let passthrough = try XCTUnwrap(ImagePrep.prepare(data: png, name: "tiny.png"))
        XCTAssertEqual(passthrough.mediaType, "image/png")
        XCTAssertEqual(passthrough.name, "tiny.png")
        XCTAssertEqual(passthrough.data, png)

        // Formats providers don't take (here TIFF) are converted to JPEG.
        let tiff = try makeImageData(type: .tiff, width: 8, height: 8)
        let converted = try XCTUnwrap(ImagePrep.prepare(data: tiff, name: "scan.tiff"))
        XCTAssertEqual(converted.mediaType, "image/jpeg")
        XCTAssertEqual(converted.name, "scan.jpg")
        XCTAssertEqual(ImagePrep.detectMediaType(converted.data), "image/jpeg")
        XCTAssertFalse(converted.data.isEmpty)

        XCTAssertNil(ImagePrep.prepare(data: Data("not an image".utf8), name: "x.png"))
        XCTAssertNil(ImagePrep.prepare(data: Data(), name: nil))
    }

    func testChatUserMessagePartsAndEmptiness() {
        XCTAssertTrue(ChatUserMessage().isEmpty)
        XCTAssertTrue(ChatUserMessage(text: "   \n ").isEmpty)
        XCTAssertFalse(ChatUserMessage(text: "hi").isEmpty)

        let attachment = ChatAttachment(name: "a.pdf", mediaType: "application/pdf", data: Data([1, 2, 3]))
        let lone = ChatUserMessage(text: nil, attachments: [attachment])
        XCTAssertFalse(lone.isEmpty)
        XCTAssertEqual(lone.parts, [.attachment(attachment.wire)])

        let mixed = ChatUserMessage(text: "see file", attachments: [attachment])
        XCTAssertEqual(
            mixed.parts,
            [.text("see file"), .attachment(attachment.wire)])
    }

    func testAttachmentWireRoundTrip() {
        let original = ChatAttachment(name: "doc.pdf", mediaType: "application/pdf", data: Data([0, 1, 254, 255]), pages: 3)
        let wire = original.wire
        XCTAssertEqual(wire.name, "doc.pdf")
        XCTAssertEqual(wire.pages, 3)
        XCTAssertEqual(wire.media_type, "application/pdf")
        XCTAssertEqual(wire.data, "AAH+/w==")
        let back = ChatAttachment(wire: wire)
        XCTAssertEqual(back, original)
        XCTAssertEqual(back.displayName, "doc.pdf")
        XCTAssertTrue(back.isPDF)
        XCTAssertFalse(back.isImage)

        let unnamed = ChatAttachment(name: nil, mediaType: "image/png", data: Data([1]))
        XCTAssertEqual(unnamed.displayName, "Image")
        XCTAssertNil(unnamed.wire.name)
    }

    func testToolPresentationAndOutputInfo() {
        XCTAssertEqual(ToolPresentation.displayName("bash"), "Shell")
        XCTAssertEqual(ToolPresentation.displayName("read"), "Read")
        XCTAssertEqual(ToolPresentation.displayName("spawn_worker"), "Delegate")
        XCTAssertEqual(ToolPresentation.displayName("list_messages"), "List Messages")
        XCTAssertEqual(ToolPresentation.displayName(""), "Tool")
        XCTAssertEqual(ToolPresentation.symbol("bash"), "terminal")
        XCTAssertEqual(ToolPresentation.symbol("grep"), "magnifyingglass")
        XCTAssertEqual(ToolPresentation.symbol("mystery"), "wrench.and.screwdriver")

        let output = ToolOutputInfo(
            WireToolOutput(
                text: "line one\nline two",
                annotation: "12 of 100 lines",
                written: ["a.txt"],
                diff: WireDiff(path: "a.txt", before: "a\nb", after: "a\nb\nc"),
                attachments: [WireAttachment(name: nil, pages: nil, media_type: "image/png", data: "AAH+/w==")],
                truncated: WireTruncation(original_bytes: 100, original_lines: nil),
                exit_code: 2,
                duration: 1.5))
        XCTAssertEqual(output.text, "line one\nline two")
        XCTAssertEqual(output.annotation, "12 of 100 lines")
        XCTAssertEqual(output.written, ["a.txt"])
        XCTAssertEqual(output.diff?.path, "a.txt")
        XCTAssertEqual(output.attachments.count, 1)
        XCTAssertEqual(output.attachments[0].data, Data([0, 1, 254, 255]))
        XCTAssertEqual(output.exitCode, 2)
        XCTAssertEqual(output.durationLabel, "1.5 s")

        let tool = ToolEntry(callID: "c1", name: "bash", arguments: .object(["command": .string("ls")]), status: .ok, output: output)
        XCTAssertEqual(tool.summaryLine, "12 of 100 lines")
        XCTAssertEqual(tool.statusLabel, "Done")
        XCTAssertFalse(tool.isRunning)

        let running = ToolEntry(callID: "c2", name: "read", arguments: .object(["path": .string("README.md")]), status: .running)
        XCTAssertEqual(running.summaryLine, "README.md")
        XCTAssertEqual(running.statusLabel, "Running")
        XCTAssertTrue(running.isRunning)

        XCTAssertEqual(ToolOutputInfo(text: "", durationSeconds: 0.25).durationLabel, "250 ms")
        XCTAssertNil(ToolOutputInfo(text: "", durationSeconds: 0).durationLabel)
        XCTAssertEqual(ToolOutputInfo(text: "", durationSeconds: 75).durationLabel, "1m 15s")

        XCTAssertEqual(ToolRunState(.denied("policy")).label, "Blocked by policy")
        XCTAssertEqual(ToolRunState(.denied("user")).label, "Denied")
        XCTAssertTrue(ToolRunState.timedOut.isFailure)
        XCTAssertFalse(ToolRunState.running.isFailure)
    }

    func testConnectionPhaseStatusText() {
        XCTAssertNil(ChatConnectionPhase.live.statusText)
        XCTAssertNil(ChatConnectionPhase.idle.statusText)
        XCTAssertEqual(ChatConnectionPhase.connecting.statusText, "Connecting…")
        XCTAssertEqual(ChatConnectionPhase.reconnecting(attempt: 1).statusText, "Reconnecting…")
        XCTAssertEqual(ChatConnectionPhase.reconnecting(attempt: 3).statusText, "Reconnecting (3)…")
        XCTAssertEqual(ChatConnectionPhase.failed("no").statusText, "Offline")
        XCTAssertTrue(ChatConnectionPhase.live.isConnected)
        XCTAssertFalse(ChatConnectionPhase.connecting.isConnected)
        XCTAssertTrue(ChatConnectionPhase.reconnecting(attempt: 2).isReconnecting)
        XCTAssertTrue(ChatConnectionPhase.connecting.isBusy)
        XCTAssertFalse(ChatConnectionPhase.live.isBusy)
    }

    func testPermissionAndApprovalOptionTables() {
        XCTAssertEqual(ChatPermissionOption.all.count, 3)
        XCTAssertEqual(ChatApprovalOption.all.count, 3)
        XCTAssertEqual(ChatPermissionOption.label("read_only"), "Read-only")
        XCTAssertEqual(ChatPermissionOption.label("mystery"), "mystery")
        XCTAssertEqual(ChatApprovalOption.label("auto_review"), "Auto-review")
        XCTAssertEqual(ChatApprovalOption.label("yolo"), "YOLO")
        XCTAssertEqual(ChatApprovalOption.label("ask"), "Ask")
        XCTAssertEqual(ChatLimits.maxInputBytes, 8 * 1024 * 1024)
    }
}
