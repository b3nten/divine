import CoreGraphics
import XCTest
@testable import Celeste

// Scoped tests for the pure chat timeline engine: hidden coordination tools,
// assistant part flattening, work-burst grouping and counts, spacing rhythm,
// minimap markers, ANSI SGR parsing and unified diff extraction.

final class ChatTimelineTests: XCTestCase {
    // MARK: - Helpers

    private func makeTool(
        _ name: String,
        arguments: JSONValue = .null,
        status: ToolRunState = .ok,
        callID: String? = nil,
        output: ToolOutputInfo? = nil,
        review: ToolReviewInfo? = nil,
        approvalID: UInt64? = nil
    ) -> ToolEntry {
        ToolEntry(
            callID: callID ?? "\(name)-call",
            name: name,
            arguments: arguments,
            status: status,
            output: output,
            review: review,
            approvalID: approvalID)
    }

    private func user(_ text: String = "hello", id: String = "u1") -> ChatEntry {
        .user(UserBubble(id: id, text: text, attachments: []))
    }

    private func assistant(
        _ id: String = "a1",
        parts: [AssistantPartRow],
        interrupted: Bool = false,
        usage: WireUsage? = nil
    ) -> ChatEntry {
        .assistant(AssistantBubble(id: id, parts: parts, interrupted: interrupted, usage: usage))
    }

    private func reasoning(_ text: String, id: String = "a1") -> ChatEntry {
        assistant(id, parts: [.reasoning(text)])
    }

    private func burst(_ segment: TranscriptSegment, file: StaticString = #filePath, line: UInt = #line) throws -> WorkBurst {
        guard case .burst(let burst) = segment else {
            XCTFail("expected a burst, got \(segment)", file: file, line: line)
            throw XCTSkip("not a burst")
        }
        return burst
    }

    private func notice(_ label: String = "Notice", body: String = "") -> NoticeRow {
        NoticeRow(
            id: "n-\(label)",
            notice: WireNotice(kind: "custom", title: label, body: body),
            presentation: NoticePresentation(label: label, body: body, expandedByDefault: false))
    }

    // MARK: - Hidden tools

    func testHiddenToolHidesSuccessfulCoordinationCallsOnly() {
        for name in [
            "list_agents", "list_workers", "inspect_agent", "inspect_worker",
            "wait_agent", "wait_worker",
        ] {
            XCTAssertTrue(ChatTimeline.hiddenTool(name: name, failed: false), name)
            XCTAssertFalse(ChatTimeline.hiddenTool(name: name, failed: true), name)
        }
        for name in ["bash", "read", "edit", "spawn_agent", "send_worker", "close_agent", ""] {
            XCTAssertFalse(ChatTimeline.hiddenTool(name: name, failed: false), name)
            XCTAssertFalse(ChatTimeline.hiddenTool(name: name, failed: true), name)
        }
    }

    func testHiddenCoordinationToolInTheMiddleDoesNotSplitBurst() {
        let entries: [ChatEntry] = [
            .tool(makeTool("edit", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
            .tool(makeTool("list_workers", callID: "c2")),
            .tool(makeTool("wait_agent", callID: "c3")),
            .tool(makeTool("write", arguments: .object(["file_path": .string("b.swift")]), callID: "c4")),
        ]
        // Hidden tools are dropped during flattening.
        XCTAssertEqual(ChatTimeline.flatten(entries).count, 2)

        let segments = ChatTimeline.build(from: entries)
        XCTAssertEqual(segments.count, 1)
        let work = try! burst(segments[0])
        XCTAssertEqual(work.id, "burst:t:c1")
        XCTAssertEqual(work.items.count, 2)
        XCTAssertEqual(work.edits, 2)
        XCTAssertEqual(work.otherTools, 0)
        XCTAssertEqual(work.failed, 0)
        XCTAssertFalse(work.active)
        XCTAssertEqual(work.touchedPaths, ["a.swift", "b.swift"])
    }

    func testFailedCoordinationToolStaysVisibleAndCounts() {
        let entries: [ChatEntry] = [
            .tool(makeTool("edit", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
            .tool(makeTool("list_workers", status: .failed, callID: "c2")),
        ]
        let segments = ChatTimeline.build(from: entries)
        XCTAssertEqual(segments.count, 1)
        let work = try! burst(segments[0])
        XCTAssertEqual(work.edits, 1)
        XCTAssertEqual(work.otherTools, 1)
        XCTAssertEqual(work.failed, 1)
        XCTAssertFalse(work.active)
    }

    // MARK: - Flattening assistant bubbles

    func testFlattenSplitsAssistantPartsAndAttachesMetadataToFinalText() {
        let usage = WireUsage(input_tokens: 120, output_tokens: 45, cached_input_tokens: 80, reasoning_tokens: 12)
        let bubble = AssistantBubble(
            id: "a1",
            parts: [.reasoning("plan"), .text("first"), .text("second")],
            interrupted: true,
            usage: usage)
        let items = ChatTimeline.flatten([.assistant(bubble)])
        XCTAssertEqual(items.count, 2)
        XCTAssertEqual(
            items[0],
            .reasoning(ReasoningItem(id: "a1-r-0", text: "plan", interrupted: false)))
        XCTAssertEqual(
            items[1],
            .assistantText(
                AssistantTextItem(
                    id: "a1-t-1",
                    text: "first\n\nsecond",
                    stopReason: "interrupted",
                    usage: usage,
                    interrupted: true)))
    }

    func testFlattenAttachesInterruptedToTrailingReasoningWhenNoTrailingText() {
        let usage = WireUsage(input_tokens: 10, output_tokens: 5)
        let bubble = AssistantBubble(
            id: "a2",
            parts: [.text("answer"), .reasoning("still thinking")],
            interrupted: true,
            usage: usage)
        let items = ChatTimeline.flatten([.assistant(bubble)])
        XCTAssertEqual(items.count, 2)
        guard case .assistantText(let text) = items[0] else { return XCTFail("expected text") }
        XCTAssertEqual(text.id, "a2-t-0")
        XCTAssertEqual(text.usage, usage)
        XCTAssertFalse(text.interrupted)
        XCTAssertEqual(
            items[1],
            .reasoning(ReasoningItem(id: "a2-r-1", text: "still thinking", interrupted: true)))
    }

    func testReasoningJoinsAdjacentToolsWhileTextStaysSingle() {
        let entries: [ChatEntry] = [
            .tool(makeTool("edit", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
            .tool(makeTool("read", arguments: .object(["path": .string("a.swift")]), callID: "c2")),
            assistant("a1", parts: [.reasoning("verify"), .text("All set.")]),
        ]
        let segments = ChatTimeline.build(from: entries)
        XCTAssertEqual(segments.count, 2)
        let work = try! burst(segments[0])
        XCTAssertEqual(work.items.count, 3)
        XCTAssertEqual(work.edits, 1)
        XCTAssertEqual(work.reads, 1)
        XCTAssertEqual(work.thoughts, 1)
        XCTAssertEqual(work.id, "burst:t:c1")
        guard case .single(.assistantText(let text)) = segments[1] else {
            return XCTFail("expected assistant text single")
        }
        XCTAssertEqual(text.id, "a1-t-1")
        XCTAssertEqual(text.text, "All set.")
    }

    // MARK: - Grouping

    func testLoneWorkItemsStaySingleAndTwoContiguousItemsBurst() {
        let singleTool: [ChatEntry] = [
            .tool(makeTool("read", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
        ]
        let loneSegments = ChatTimeline.build(from: singleTool)
        XCTAssertEqual(loneSegments.count, 1)
        guard case .single(.tool) = loneSegments[0] else {
            return XCTFail("a lone tool must stay single")
        }

        let twoTools: [ChatEntry] = [
            .tool(makeTool("read", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
            .tool(makeTool("read", arguments: .object(["path": .string("b.swift")]), callID: "c2")),
        ]
        let burstSegments = ChatTimeline.build(from: twoTools)
        XCTAssertEqual(burstSegments.count, 1)
        let work = try! burst(burstSegments[0])
        XCTAssertEqual(work.reads, 2)
        XCTAssertEqual(work.stepCount, 2)

        // Two thoughts alone also form a burst.
        let thoughts = ChatTimeline.build(from: [
            assistant("a1", parts: [.reasoning("first")]),
            assistant("a2", parts: [.reasoning("second")]),
        ])
        XCTAssertEqual(thoughts.count, 1)
        let thoughtBurst = try! burst(thoughts[0])
        XCTAssertEqual(thoughtBurst.thoughts, 2)
        XCTAssertEqual(thoughtBurst.edits, 0)
        XCTAssertFalse(thoughtBurst.active)
    }

    func testBurstIDStaysStableAsMoreToolsAppend() {
        let first: [ChatEntry] = [
            .tool(makeTool("edit", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
            .tool(makeTool("read", arguments: .object(["path": .string("a.swift")]), callID: "c2")),
        ]
        let second = first + [
            .tool(makeTool("bash", arguments: .object(["command": .string("swift build")]), status: .running, callID: "c3")),
        ]
        let firstBurst = try! burst(ChatTimeline.build(from: first)[0])
        let secondBurst = try! burst(ChatTimeline.build(from: second)[0])
        XCTAssertEqual(firstBurst.id, secondBurst.id)
        XCTAssertEqual(secondBurst.id, "burst:t:c1")
        XCTAssertEqual(secondBurst.stepCount, 3)
        XCTAssertTrue(secondBurst.active)
    }

    func testEmptyReasoningIsIgnoredButKeepsRunTogether() {
        let entries: [ChatEntry] = [
            assistant("a1", parts: [.reasoning("   ")]),
            .tool(makeTool("edit", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
        ]
        // Only one visible item (the edit): the whole run stays single.
        let lone = ChatTimeline.build(from: entries)
        XCTAssertEqual(lone.count, 2)
        guard case .single(.reasoning) = lone[0], case .single(.tool) = lone[1] else {
            return XCTFail("expected two singles, got \(lone)")
        }

        // With a second visible item the empty thought stays inside the burst
        // but does not count as a thought.
        let entries2 = entries + [
            .tool(makeTool("read", arguments: .object(["path": .string("a.swift")]), callID: "c2")),
        ]
        let grouped = ChatTimeline.build(from: entries2)
        XCTAssertEqual(grouped.count, 1)
        let work = try! burst(grouped[0])
        XCTAssertEqual(work.items.count, 3)
        XCTAssertEqual(work.thoughts, 0)
        XCTAssertEqual(work.edits, 1)
        XCTAssertEqual(work.reads, 1)
        XCTAssertEqual(work.stepCount, 2)
    }

    func testNonWorkEntriesArePreservedAndBreakRuns() {
        let entries: [ChatEntry] = [
            user("hi"),
            .tool(makeTool("read", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
            .tool(makeTool("read", arguments: .object(["path": .string("b.swift")]), callID: "c2")),
            .notice(notice("Queue", body: "queued")),
            .tool(makeTool("edit", arguments: .object(["path": .string("a.swift")]), callID: "c3")),
            .tool(makeTool("edit", arguments: .object(["path": .string("b.swift")]), callID: "c4")),
            .compaction(CompactionRow(compactionID: 1, automatic: false, instructions: nil, outcome: nil)),
            .status(StatusRow(statusID: 1, state: .requested)),
            .configured(ConfiguredRow(id: "cfg1", provider: "p", model: "m", contextWindow: nil, reasoning: nil)),
            .error(ErrorRow(id: "e1", message: "boom")),
            assistant("a1", parts: [.text("Done.")]),
        ]
        let segments = ChatTimeline.build(from: entries)
        XCTAssertEqual(segments.count, 9)
        guard case .single(.user) = segments[0] else { return XCTFail("user") }
        XCTAssertEqual(segments[1].burst?.reads, 2)
        guard case .single(.notice) = segments[2] else { return XCTFail("notice") }
        XCTAssertEqual(segments[3].burst?.edits, 2)
        guard case .single(.compaction) = segments[4] else { return XCTFail("compaction") }
        guard case .single(.status) = segments[5] else { return XCTFail("status") }
        guard case .single(.configured) = segments[6] else { return XCTFail("configured") }
        guard case .single(.error) = segments[7] else { return XCTFail("error") }
        guard case .single(.assistantText) = segments[8] else { return XCTFail("assistant") }
    }

    // MARK: - Burst telemetry

    func testBurstCountsEveryCategoryFailureRunningAndThoughts() {
        let entries: [ChatEntry] = [
            assistant("a1", parts: [.reasoning("first thought"), .reasoning("   ")]),
            .tool(makeTool("edit", arguments: .object(["path": .string("a.swift")]), callID: "c1")),
            .tool(makeTool("write", arguments: .object(["file_path": .string("b.swift")]), callID: "c2")),
            .tool(makeTool("delete", arguments: .object(["target": .string("c.swift")]), callID: "c3")),
            .tool(makeTool("patch", arguments: .object(["file": .string("d.swift")]), callID: "c4")),
            .tool(makeTool("read", arguments: .object(["path": .string("e.swift")]), callID: "c5")),
            .tool(makeTool("list", callID: "c6")),
            .tool(makeTool("glob", callID: "c7")),
            .tool(makeTool("ls", callID: "c8")),
            .tool(makeTool("bash", callID: "c9")),
            .tool(makeTool("shell", callID: "c10")),
            .tool(makeTool("run", callID: "c11")),
            .tool(makeTool("grep", callID: "c12")),
            .tool(makeTool("rg", callID: "c13")),
            .tool(makeTool("search", callID: "c14")),
            .tool(makeTool("find", callID: "c15")),
            .tool(makeTool("web_search", callID: "c16")),
            .tool(makeTool("web_fetch", callID: "c17")),
            .tool(makeTool("spawn_agent", callID: "c18")),
            .tool(makeTool("read", arguments: .object(["path": .string("missing.swift")]), status: .failed, callID: "c19")),
            .tool(makeTool("bash", arguments: .object(["command": .string("sleep 1")]), status: .running, callID: "c20")),
        ]
        let segments = ChatTimeline.build(from: entries)
        XCTAssertEqual(segments.count, 1)
        let work = try! burst(segments[0])
        XCTAssertEqual(work.items.count, 22)
        XCTAssertEqual(work.edits, 4)
        XCTAssertEqual(work.reads, 5)
        XCTAssertEqual(work.commands, 4)
        XCTAssertEqual(work.searches, 6)
        XCTAssertEqual(work.otherTools, 1)
        XCTAssertEqual(work.failed, 1)
        XCTAssertEqual(work.thoughts, 1)
        XCTAssertEqual(work.running, 1)
        XCTAssertTrue(work.active)
        XCTAssertFalse(work.needsApproval)
        XCTAssertEqual(work.stepCount, 21)
        XCTAssertEqual(work.touchedPaths, ["a.swift", "b.swift", "c.swift", "d.swift"])
    }

    func testTouchedPathsAreDedupedAndCappedAtEight() {
        var entries: [ChatEntry] = []
        for index in 0..<10 {
            entries.append(
                .tool(
                    makeTool(
                        "edit",
                        arguments: .object(["path": .string("src/file\(index).swift")]),
                        callID: "c\(index)")))
        }
        // A duplicate of an already-seen path does not consume a slot.
        entries.append(
            .tool(
                makeTool(
                    "write",
                    arguments: .object(["path": .string("src/file0.swift")]),
                    callID: "dup")))
        let segments = ChatTimeline.build(from: entries)
        let work = try! burst(segments[0])
        XCTAssertEqual(work.edits, 11)
        XCTAssertEqual(work.touchedPaths, (0..<8).map { "src/file\($0).swift" })

        // `file_path`, `file` and `target` are all recognised.
        let keys: [ChatEntry] = [
            .tool(makeTool("edit", arguments: .object(["file_path": .string("one.swift")]), callID: "k1")),
            .tool(makeTool("edit", arguments: .object(["file": .string("two.swift")]), callID: "k2")),
            .tool(makeTool("edit", arguments: .object(["target": .string("three.swift")]), callID: "k3")),
        ]
        let keyBurst = try! burst(ChatTimeline.build(from: keys)[0])
        XCTAssertEqual(keyBurst.touchedPaths, ["one.swift", "two.swift", "three.swift"])
    }

    func testBurstActivityTracksRunningAndApproval() {
        let settled: [ChatEntry] = [
            .tool(makeTool("edit", callID: "c1")),
            .tool(makeTool("read", callID: "c2")),
        ]
        let settledBurst = try! burst(ChatTimeline.build(from: settled)[0])
        XCTAssertFalse(settledBurst.active)
        XCTAssertFalse(settledBurst.needsApproval)

        let running = settled + [.tool(makeTool("bash", status: .running, callID: "c3"))]
        let runningBurst = try! burst(ChatTimeline.build(from: running)[0])
        XCTAssertEqual(runningBurst.running, 1)
        XCTAssertTrue(runningBurst.active)
        XCTAssertFalse(runningBurst.needsApproval)

        let approval = settled + [
            .tool(makeTool("bash", status: .running, callID: "c3", approvalID: 7)),
        ]
        let approvalBurst = try! burst(ChatTimeline.build(from: approval)[0])
        XCTAssertTrue(approvalBurst.needsApproval)
        XCTAssertTrue(approvalBurst.active)

        let reviewing = settled + [
            .tool(
                makeTool(
                    "bash",
                    callID: "c3",
                    review: ToolReviewInfo(reviewing: true, decision: nil, reason: nil, error: nil))),
        ]
        let reviewBurst = try! burst(ChatTimeline.build(from: reviewing)[0])
        XCTAssertEqual(reviewBurst.running, 1)
        XCTAssertTrue(reviewBurst.active)
    }

    func testSummaryTitleVoice() {
        let editsAndCommands = WorkBurst.collect(items: [
            .tool(makeTool("edit", callID: "c1")),
            .tool(makeTool("edit", callID: "c2")),
            .tool(makeTool("write", callID: "c3")),
            .tool(makeTool("bash", callID: "c4")),
            .tool(makeTool("shell", callID: "c5")),
        ])
        XCTAssertEqual(editsAndCommands.summaryTitle, "Edited 3 files, ran 2 commands")

        let readsAndThoughts = WorkBurst.collect(items: [
            .reasoning(ReasoningItem(id: "r1", text: "one")),
            .reasoning(ReasoningItem(id: "r2", text: "two")),
            .tool(makeTool("read", callID: "c1")),
            .tool(makeTool("read", callID: "c2")),
            .tool(makeTool("glob", callID: "c3")),
            .tool(makeTool("ls", callID: "c4")),
        ])
        XCTAssertEqual(readsAndThoughts.summaryTitle, "Read 4 files · 2 computed")

        let active = WorkBurst.collect(items: [
            .tool(makeTool("edit", callID: "c1")),
            .tool(makeTool("read", callID: "c2")),
            .tool(makeTool("bash", status: .running, callID: "c3")),
        ])
        XCTAssertEqual(active.summaryTitle, "Working on 3 steps…")

        let approval = WorkBurst.collect(items: [
            .tool(makeTool("edit", callID: "c1")),
            .tool(makeTool("bash", status: .running, callID: "c2", approvalID: 1)),
        ])
        XCTAssertEqual(approval.summaryTitle, "Awaiting approval · 2 steps")

        let failed = WorkBurst.collect(items: [
            .tool(makeTool("edit", callID: "c1")),
            .tool(makeTool("bash", status: .failed, callID: "c2")),
        ])
        XCTAssertEqual(failed.summaryTitle, "Edited 1 file, ran 1 command, 1 failed")

        let thoughtsOnly = WorkBurst.collect(items: [
            .reasoning(ReasoningItem(id: "r1", text: "one")),
            .reasoning(ReasoningItem(id: "r2", text: "two")),
        ])
        XCTAssertEqual(thoughtsOnly.summaryTitle, "2 computed")
    }

    // MARK: - Spacing & minimap

    func testSegmentGapRules() {
        let userSeg = TranscriptSegment.single(.user(UserBubble(id: "u1", text: "hi", attachments: [])))
        let burstSeg = TranscriptSegment.burst(
            WorkBurst.collect(items: [.tool(makeTool("edit", callID: "c1")), .tool(makeTool("read", callID: "c2"))]))
        let assistantSeg = TranscriptSegment.single(.assistantText(AssistantTextItem(id: "a1-t-0", text: "hi")))
        let noticeSeg = TranscriptSegment.single(.notice(notice("Queue", body: "x")))
        let errorSeg = TranscriptSegment.single(.error(ErrorRow(id: "e1", message: "boom")))
        let toolSeg = TranscriptSegment.single(.tool(makeTool("bash", callID: "c1")))

        // Generous breathing room before a new user turn.
        XCTAssertEqual(ChatTimeline.segmentGap(previous: assistantSeg, current: userSeg), 20)
        XCTAssertEqual(ChatTimeline.segmentGap(previous: burstSeg, current: userSeg), 20)
        XCTAssertEqual(ChatTimeline.segmentGap(previous: errorSeg, current: userSeg), 20)

        // Medium gap from a work burst to the assistant reply that follows it.
        XCTAssertEqual(ChatTimeline.segmentGap(previous: burstSeg, current: assistantSeg), 12)

        // Comfortable rhythm everywhere else.
        XCTAssertEqual(ChatTimeline.segmentGap(previous: userSeg, current: burstSeg), 8)
        XCTAssertEqual(ChatTimeline.segmentGap(previous: burstSeg, current: burstSeg), 8)
        XCTAssertEqual(ChatTimeline.segmentGap(previous: assistantSeg, current: assistantSeg), 8)
        XCTAssertEqual(ChatTimeline.segmentGap(previous: noticeSeg, current: toolSeg), 8)
        XCTAssertEqual(ChatTimeline.segmentGap(previous: noticeSeg, current: burstSeg), 8)
    }

    func testMinimapMarkersCoverUserBurstErrorAndApproval() {
        let userSeg = TranscriptSegment.single(.user(UserBubble(id: "u1", text: "hello there", attachments: [])))
        let burstSeg = TranscriptSegment.burst(
            WorkBurst.collect(items: [.tool(makeTool("edit", callID: "c1")), .tool(makeTool("read", callID: "c2"))]))
        let assistantSeg = TranscriptSegment.single(.assistantText(AssistantTextItem(id: "a1-t-0", text: "hi")))
        let errorSeg = TranscriptSegment.single(.error(ErrorRow(id: "e1", message: "boom")))
        let approvalSeg = TranscriptSegment.burst(
            WorkBurst.collect(items: [
                .tool(makeTool("edit", callID: "c3")),
                .tool(makeTool("bash", status: .running, callID: "c4", approvalID: 9)),
            ]))
        let segments = [userSeg, burstSeg, assistantSeg, errorSeg, approvalSeg]
        let markers = ChatTimeline.minimapMarkers(for: segments)
        XCTAssertEqual(markers.map(\.kind), [.user, .burst, .error, .approval])
        XCTAssertEqual(markers.map(\.segmentID), [userSeg.id, burstSeg.id, errorSeg.id, approvalSeg.id])
        XCTAssertEqual(markers[0].offset, 0, accuracy: 0.0001)
        XCTAssertEqual(markers[1].offset, 0.25, accuracy: 0.0001)
        XCTAssertEqual(markers[2].offset, 0.75, accuracy: 0.0001)
        XCTAssertEqual(markers[3].offset, 1.0, accuracy: 0.0001)
        XCTAssertEqual(markers[0].preview, "You: hello there")
        XCTAssertEqual(markers[1].preview, "Edited 1 file, read 1 file")
        XCTAssertEqual(markers[2].preview, "boom")
        XCTAssertEqual(markers[3].preview, "Awaiting approval · 2 steps")

        XCTAssertEqual(ChatTimeline.minimapMarkers(for: []), [])
        let single = ChatTimeline.minimapMarkers(for: [userSeg])
        XCTAssertEqual(single.count, 1)
        XCTAssertEqual(single[0].offset, 0)
    }

    func testMinimapMarksLoneToolWaitingForApproval() {
        let userSeg = TranscriptSegment.single(.user(UserBubble(id: "u1", text: "run it", attachments: [])))
        let toolSeg = TranscriptSegment.single(
            .tool(makeTool("bash", status: .running, callID: "c1", approvalID: 3)))
        let markers = ChatTimeline.minimapMarkers(for: [userSeg, toolSeg])
        XCTAssertEqual(markers.map(\.kind), [.user, .approval])
        XCTAssertEqual(markers[1].segmentID, toolSeg.id)
        XCTAssertEqual(markers[1].preview, "Shell: approval needed")
        XCTAssertEqual(markers[1].offset, 1.0, accuracy: 0.0001)
    }

    // MARK: - ANSI SGR parsing

    func testANSIParserStripsAndStylesBasicSequences() {
        XCTAssertEqual(ANSIParser.strip("\u{1B}[32mok\u{1B}[0m done"), "ok done")
        XCTAssertEqual(ANSIParser.strip("plain text"), "plain text")

        let runs = ANSIParser.parse("\u{1B}[1;32mok\u{1B}[0m plain")
        XCTAssertEqual(
            runs,
            [
                ANSIRun(text: "ok", style: ANSIStyle(foreground: .standard(2), bold: true)),
                ANSIRun(text: " plain", style: ANSIStyle()),
            ])

        let colors = ANSIParser.parse("\u{1B}[31mred\u{1B}[92mbright\u{1B}[m")
        XCTAssertEqual(colors.count, 2)
        XCTAssertEqual(colors[0], ANSIRun(text: "red", style: ANSIStyle(foreground: .standard(1))))
        XCTAssertEqual(colors[1], ANSIRun(text: "bright", style: ANSIStyle(foreground: .bright(2))))

        let reset = ANSIParser.parse("\u{1B}[1m\u{1B}[mplain")
        XCTAssertEqual(reset, [ANSIRun(text: "plain", style: ANSIStyle())])
    }

    func testANSIParserHandlesExtendedColorsAndControlSequences() {
        let indexed = ANSIParser.parse("\u{1B}[38;5;196mhi\u{1B}[0m")
        XCTAssertEqual(indexed, [ANSIRun(text: "hi", style: ANSIStyle(foreground: .indexed(196)))])

        let rgb = ANSIParser.parse("\u{1B}[38;2;10;20;30mhi\u{1B}[0m")
        XCTAssertEqual(rgb, [ANSIRun(text: "hi", style: ANSIStyle(foreground: .rgb(10, 20, 30)))])

        let attributes = ANSIParser.parse("\u{1B}[3;4;2mhi\u{1B}[0m")
        XCTAssertEqual(
            attributes,
            [ANSIRun(text: "hi", style: ANSIStyle(bold: false, dim: true, italic: true, underline: true))])

        // Non-SGR CSI sequences and OSC titles are consumed, leaving text intact.
        XCTAssertEqual(ANSIParser.strip("a\u{1B}[Kb"), "ab")
        XCTAssertEqual(ANSIParser.strip("x\u{1B}]0;title\u{07}y"), "xy")
        XCTAssertEqual(ANSIParser.parse("a\u{1B}[Kb"), [ANSIRun(text: "ab", style: ANSIStyle())])

        // 256-color palette folding.
        XCTAssertEqual(ANSIParser.colorIndex(196), .standard(1))
        XCTAssertEqual(ANSIParser.colorIndex(46), .standard(2))
        XCTAssertEqual(ANSIParser.colorIndex(21), .standard(4))
        XCTAssertEqual(ANSIParser.colorIndex(250), .bright(7))
        XCTAssertEqual(ANSIParser.colorIndex(9), .bright(1))
    }

    // MARK: - Diff extraction

    func testDiffBuilderExtractsOldNewStringArguments() {
        let arguments = JSONValue.object([
            "path": .string("src/App.swift"),
            "old_string": .string("let a = 1\nlet b = 2\nlet c = 3"),
            "new_string": .string("let a = 1\nlet b = 42\nlet c = 3"),
        ])
        let preview = ChatDiffBuilder.preview(arguments: arguments, output: nil)
        XCTAssertEqual(preview?.path, "src/App.swift")
        XCTAssertEqual(preview?.additions, 1)
        XCTAssertEqual(preview?.deletions, 1)
        let lines = preview?.lines ?? []
        XCTAssertEqual(lines.first?.kind, .hunk)
        XCTAssertTrue(lines.contains(DiffLine(kind: .context, text: " let a = 1")))
        XCTAssertTrue(lines.contains(DiffLine(kind: .deletion, text: "-let b = 2")))
        XCTAssertTrue(lines.contains(DiffLine(kind: .addition, text: "+let b = 42")))
        XCTAssertTrue(lines.contains(DiffLine(kind: .context, text: " let c = 3")))
    }

    func testDiffBuilderParsesRawPatchAndOutputFallback() {
        let raw = "--- a/x.swift\n+++ b/x.swift\n@@ -1,2 +1,2 @@\n keep\n-old\n+new\n"
        let fromPatch = ChatDiffBuilder.preview(
            arguments: .object(["diff": .string(raw)]), output: nil)
        XCTAssertNil(fromPatch?.path)
        XCTAssertEqual(fromPatch?.additions, 1)
        XCTAssertEqual(fromPatch?.deletions, 1)
        XCTAssertEqual(fromPatch?.lines.first, DiffLine(kind: .hunk, text: "@@ -1,2 +1,2 @@"))
        XCTAssertTrue(fromPatch?.lines.contains(DiffLine(kind: .context, text: " keep")) ?? false)
        XCTAssertTrue(fromPatch?.lines.contains(DiffLine(kind: .deletion, text: "-old")) ?? false)
        XCTAssertTrue(fromPatch?.lines.contains(DiffLine(kind: .addition, text: "+new")) ?? false)

        // The `patch` key behaves the same way.
        XCTAssertEqual(
            ChatDiffBuilder.preview(arguments: .object(["patch": .string(raw)]), output: nil)?.additions,
            1)

        // Falls back to the server's before/after diff when arguments carry none.
        let output = ToolOutputInfo(
            text: "",
            diff: ToolDiffInfo(path: "b.swift", before: "one\ntwo", after: "one\nthree"))
        let fromOutput = ChatDiffBuilder.preview(arguments: .null, output: output)
        XCTAssertEqual(fromOutput?.path, "b.swift")
        XCTAssertEqual(fromOutput?.additions, 1)
        XCTAssertEqual(fromOutput?.deletions, 1)
        XCTAssertTrue(fromOutput?.lines.contains(DiffLine(kind: .deletion, text: "-two")) ?? false)
        XCTAssertTrue(fromOutput?.lines.contains(DiffLine(kind: .addition, text: "+three")) ?? false)

        // `edits` arrays combine every hunk.
        let multi = JSONValue.object([
            "path": .string("multi.swift"),
            "edits": .array([
                .object(["old_string": .string("a"), "new_string": .string("b")]),
                .object(["old_string": .string("c"), "new_string": .string("d")]),
            ]),
        ])
        let multiPreview = ChatDiffBuilder.preview(arguments: multi, output: nil)
        XCTAssertEqual(multiPreview?.path, "multi.swift")
        XCTAssertEqual(multiPreview?.additions, 2)
        XCTAssertEqual(multiPreview?.deletions, 2)
    }

    func testDiffBuilderReturnsNilForNonDiffArguments() {
        XCTAssertNil(
            ChatDiffBuilder.preview(
                arguments: .object(["command": .string("ls -la")]), output: nil))
        XCTAssertNil(
            ChatDiffBuilder.preview(
                arguments: .object(["old_string": .string("same"), "new_string": .string("same")]),
                output: nil))
        XCTAssertNil(ChatDiffBuilder.preview(arguments: .null, output: ToolOutputInfo(text: "ok")))
        XCTAssertNil(ChatDiffBuilder.preview(arguments: .object(["diff": .string("")]), output: nil))
    }

    func testUnifiedDiffTrimsContextAroundChange() {
        let old = "1\n2\n3\n4\n5\n6\n7"
        let new = "1\n2\n3\n4\nFIVE\n6\n7"
        let lines = ChatDiffBuilder.unified(old: old, new: new)
        XCTAssertEqual(
            lines,
            [
                DiffLine(kind: .hunk, text: "@@ -1,7 +1,7 @@"),
                DiffLine(kind: .hunk, text: "  ⋯"),
                DiffLine(kind: .context, text: " 3"),
                DiffLine(kind: .context, text: " 4"),
                DiffLine(kind: .deletion, text: "-5"),
                DiffLine(kind: .addition, text: "+FIVE"),
                DiffLine(kind: .context, text: " 6"),
                DiffLine(kind: .context, text: " 7"),
            ])
        XCTAssertEqual(ChatDiffBuilder.unified(old: "same", new: "same"), [])
    }

    func testAssistantHeaderSuppressionAndPathHelpers() {
        let userSeg = TranscriptSegment.single(.user(UserBubble(id: "u1", text: "hi", attachments: [])))
        let burstSeg = TranscriptSegment.burst(
            WorkBurst.collect(items: [.tool(makeTool("edit", callID: "c1")), .tool(makeTool("read", callID: "c2"))]))
        let assistantSeg = TranscriptSegment.single(.assistantText(AssistantTextItem(id: "a1-t-0", text: "hi")))
        let reasoningSeg = TranscriptSegment.single(.reasoning(ReasoningItem(id: "r1", text: "hmm")))
        let toolSeg = TranscriptSegment.single(.tool(makeTool("bash", callID: "c1")))

        XCTAssertTrue(ChatTimeline.showsAssistantHeader(previous: nil, current: assistantSeg))
        XCTAssertTrue(ChatTimeline.showsAssistantHeader(previous: userSeg, current: assistantSeg))
        XCTAssertTrue(ChatTimeline.showsAssistantHeader(previous: toolSeg, current: assistantSeg))
        XCTAssertFalse(ChatTimeline.showsAssistantHeader(previous: burstSeg, current: assistantSeg))
        XCTAssertFalse(ChatTimeline.showsAssistantHeader(previous: assistantSeg, current: assistantSeg))
        XCTAssertFalse(ChatTimeline.showsAssistantHeader(previous: reasoningSeg, current: assistantSeg))
        XCTAssertFalse(ChatTimeline.showsAssistantHeader(previous: userSeg, current: burstSeg))

        XCTAssertEqual(ChatTimeline.workspacePath("./src/App.swift"), "src/App.swift")
        XCTAssertEqual(ChatTimeline.workspacePath("/src/App.swift"), "src/App.swift")
        XCTAssertEqual(ChatTimeline.workspacePath("  src/App.swift  "), "src/App.swift")
        XCTAssertEqual(
            ChatTimeline.command(from: .object(["command": .string("swift build\n--release")])),
            "swift build --release")
        XCTAssertNil(ChatTimeline.command(from: .object(["path": .string("a")])))
        XCTAssertNil(ChatTimeline.command(from: .null))
    }

    // MARK: - Small helpers

    func testBasenameAndOneLineHelpers() {
        XCTAssertEqual(ChatTimeline.basename("Sources/App/ChatView.swift"), "ChatView.swift")
        XCTAssertEqual(ChatTimeline.basename("file.txt"), "file.txt")
        XCTAssertEqual(ChatTimeline.basename("/a/b/"), "b")
        XCTAssertEqual(ChatTimeline.oneLine("  hello\n world \t "), "hello world")
        XCTAssertNil(ChatTimeline.oneLine("   \n\t "))
        XCTAssertEqual(ChatTimeline.category(of: "edit"), .edit)
        XCTAssertEqual(ChatTimeline.category(of: "bash"), .command)
        XCTAssertEqual(ChatTimeline.category(of: "glob"), .read)
        XCTAssertEqual(ChatTimeline.category(of: "web_fetch"), .search)
        XCTAssertEqual(ChatTimeline.category(of: "spawn_agent"), .other)
        XCTAssertEqual(ChatTimeline.category(of: "search_files"), .search)
    }
}
