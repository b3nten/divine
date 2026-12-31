import CoreGraphics
import Foundation

// Pure timeline projection and work-burst grouping, inspired by
// `bed/celeste/timeline.rs`. Flattens `ChatEntry` rows into `TimelineItem`s,
// folds contiguous runs of reasoning and tool work into `WorkBurst`s, computes
// the vertical rhythm between segments, derives minimap markers, and supplies
// pure helpers for ANSI terminal output and unified diffs. Free of SwiftUI so
// every rule can be unit-tested.

// MARK: - Timeline items

struct ReasoningItem: Equatable, Identifiable, Sendable {
    var id: String
    var text: String
    var interrupted: Bool = false
}

struct AssistantTextItem: Equatable, Identifiable, Sendable {
    var id: String
    var text: String
    var stopReason: String? = nil
    var usage: WireUsage? = nil
    var interrupted: Bool = false
}

enum TimelineItem: Equatable, Identifiable, Sendable {
    case user(UserBubble)
    case assistantText(AssistantTextItem)
    case reasoning(ReasoningItem)
    case tool(ToolEntry)
    case notice(NoticeRow)
    case compaction(CompactionRow)
    case status(StatusRow)
    case configured(ConfiguredRow)
    case error(ErrorRow)

    var id: String {
        switch self {
        case .user(let bubble): bubble.id
        case .assistantText(let item): item.id
        case .reasoning(let item): item.id
        case .tool(let tool): tool.id
        case .notice(let row): row.id
        case .compaction(let row): row.id
        case .status(let row): row.id
        case .configured(let row): row.id
        case .error(let row): row.id
        }
    }

    /// Whether this item is tool/reasoning work that can fold into a burst.
    var isWork: Bool {
        switch self {
        case .reasoning, .tool: true
        default: false
        }
    }
}

// MARK: - Work bursts

/// A contiguous run of reasoning and tool items that the transcript folds into
/// a single work summary.
struct WorkBurst: Equatable, Identifiable, Sendable {
    /// Stable ID anchored on the first item's ID so collapse/expand state never
    /// resets as more tools append to an active burst.
    var id: String
    var items: [TimelineItem]
    /// `edit`, `multi_edit`, `write`, `delete` and `patch` calls.
    var edits: Int
    /// `read`, `list`, `glob`, `ls` and `view_image` calls.
    var reads: Int
    /// `bash`, `shell` and `run` calls.
    var commands: Int
    /// `grep`, `rg`, `search`, `find`, `web_search` and `web_fetch` calls.
    var searches: Int
    /// Any other visible tool calls.
    var otherTools: Int
    /// Visible tools that failed.
    var failed: Int
    /// Reasoning rows with non-empty text.
    var thoughts: Int
    /// Visible tools that have not finished yet.
    var running: Int
    /// Deduplicated target paths from edit-like calls, in first-seen order,
    /// capped at eight.
    var touchedPaths: [String]
    /// Whether work is still running or waiting for an approval.
    var active: Bool
    /// Whether any tool in the burst is waiting for the user's approval.
    var needsApproval: Bool

    /// Number of visible work items (tools plus thoughts).
    var stepCount: Int {
        edits + reads + commands + searches + otherTools + thoughts
    }

    /// Terse one-line summary in bEd's crisp summary voice, e.g.
    /// "Edited 3 files, ran 2 commands", "Read 4 files · 2 computed", or
    /// "Working on 3 steps…".
    var summaryTitle: String {
        let steps = stepCount
        if needsApproval {
            return "Awaiting approval · \(steps) \(steps == 1 ? "step" : "steps")"
        }
        if active {
            return "Working on \(steps) \(steps == 1 ? "step" : "steps")…"
        }
        var clauses: [String] = []
        if edits > 0 { clauses.append("edited \(edits) \(edits == 1 ? "file" : "files")") }
        if commands > 0 { clauses.append("ran \(commands) \(commands == 1 ? "command" : "commands")") }
        if reads > 0 { clauses.append("read \(reads) \(reads == 1 ? "file" : "files")") }
        if searches > 0 { clauses.append("\(searches) \(searches == 1 ? "search" : "searches")") }
        if otherTools > 0 { clauses.append("\(otherTools) \(otherTools == 1 ? "tool" : "tools")") }
        if failed > 0 { clauses.append("\(failed) failed") }
        var tail: [String] = []
        if thoughts > 0 { tail.append("\(thoughts) computed") }
        let head = Self.capitalizedFirst(clauses.joined(separator: ", "))
        if head.isEmpty { return tail.joined(separator: " · ") }
        if tail.isEmpty { return head }
        return head + " · " + tail.joined(separator: " · ")
    }

    private static func capitalizedFirst(_ text: String) -> String {
        guard let first = text.first else { return text }
        return first.uppercased() + text.dropFirst()
    }

    static func collect(items: [TimelineItem]) -> WorkBurst {
        var edits = 0
        var reads = 0
        var commands = 0
        var searches = 0
        var otherTools = 0
        var failed = 0
        var thoughts = 0
        var running = 0
        var touchedPaths: [String] = []
        var needsApproval = false

        for item in items {
            switch item {
            case .tool(let tool):
                if tool.status.isFailure { failed += 1 }
                let isRunning = tool.status.isActive || tool.review?.reviewing == true
                if isRunning { running += 1 }
                if tool.approvalID != nil { needsApproval = true }
                switch ChatTimeline.category(of: tool.name) {
                case .edit:
                    edits += 1
                    if touchedPaths.count < 8,
                       let path = ChatTimeline.touchedPath(of: tool),
                       !touchedPaths.contains(path) {
                        touchedPaths.append(path)
                    }
                case .read:
                    reads += 1
                case .command:
                    commands += 1
                case .search:
                    searches += 1
                case .other:
                    otherTools += 1
                }
            case .reasoning(let row):
                if !row.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    thoughts += 1
                }
            default:
                break
            }
        }

        let anchor = items.first?.id ?? "empty"
        return WorkBurst(
            id: "burst:\(anchor)",
            items: items,
            edits: edits,
            reads: reads,
            commands: commands,
            searches: searches,
            otherTools: otherTools,
            failed: failed,
            thoughts: thoughts,
            running: running,
            touchedPaths: touchedPaths,
            active: running > 0 || needsApproval,
            needsApproval: needsApproval)
    }
}

// MARK: - Transcript segments

enum TranscriptSegment: Equatable, Identifiable, Sendable {
    case single(TimelineItem)
    case burst(WorkBurst)

    var id: String {
        switch self {
        case .single(let item): item.id
        case .burst(let burst): burst.id
        }
    }

    var burst: WorkBurst? {
        if case .burst(let burst) = self { return burst }
        return nil
    }
}

// MARK: - Minimap markers

enum MinimapMarkerKind: String, Equatable, Sendable {
    case user
    case burst
    case approval
    case error
}

/// One colored tick on the transcript's right-edge minimap rail. `offset` is a
/// normalized vertical position in `0...1`.
struct MinimapMarker: Equatable, Identifiable, Sendable {
    var id: String
    var kind: MinimapMarkerKind
    var offset: CGFloat
    var segmentID: String
    var preview: String
}

// MARK: - Timeline projection

enum ToolCategory: String, Equatable, Sendable {
    case edit
    case read
    case command
    case search
    case other
}

enum ChatTimeline {
    // MARK: Hidden coordination tools

    /// Coordination calls are hidden when they succeeded; a failure stays
    /// visible. Mirrors `celeste_client::display::hidden_tool`.
    static func hiddenTool(name: String, failed: Bool) -> Bool {
        guard !failed else { return false }
        switch name {
        case "list_agents", "list_workers", "inspect_agent", "inspect_worker",
             "wait_agent", "wait_worker":
            return true
        default:
            return false
        }
    }

    // MARK: Build

    /// Projects transcript entries into standalone rows and grouped work bursts.
    static func build(from entries: [ChatEntry]) -> [TranscriptSegment] {
        group(items: flatten(entries))
    }

    /// Flattens entries into timeline items, splitting assistant bubbles into
    /// ordered reasoning and text items and dropping hidden coordination tools.
    static func flatten(_ entries: [ChatEntry]) -> [TimelineItem] {
        var items: [TimelineItem] = []
        for entry in entries {
            switch entry {
            case .user(let bubble):
                items.append(.user(bubble))
            case .assistant(let bubble):
                items.append(contentsOf: flattenAssistant(bubble))
            case .tool(let tool):
                if !hiddenTool(name: tool.name, failed: tool.status.isFailure) {
                    items.append(.tool(tool))
                }
            case .notice(let row):
                items.append(.notice(row))
            case .compaction(let row):
                items.append(.compaction(row))
            case .status(let row):
                items.append(.status(row))
            case .configured(let row):
                items.append(.configured(row))
            case .error(let row):
                items.append(.error(row))
            }
        }
        return items
    }

    private static func flattenAssistant(_ bubble: AssistantBubble) -> [TimelineItem] {
        var result: [TimelineItem] = []
        let parts = bubble.parts
        let lastIndex = parts.count - 1
        let finalPartIsText: Bool = {
            if case .text? = parts.last { return true }
            return false
        }()
        var index = 0
        while index < parts.count {
            switch parts[index] {
            case .reasoning(let text):
                result.append(
                    .reasoning(
                        ReasoningItem(
                            id: "\(bubble.id)-r-\(index)",
                            text: text,
                            interrupted: bubble.interrupted && index == lastIndex)))
                index += 1
            case .text:
                let start = index
                var chunks: [String] = []
                while index < parts.count, case .text(let text) = parts[index] {
                    chunks.append(text)
                    index += 1
                }
                result.append(
                    .assistantText(
                        AssistantTextItem(
                            id: "\(bubble.id)-t-\(start)",
                            text: chunks.joined(separator: "\n\n"),
                            stopReason: bubble.interrupted ? "interrupted" : nil,
                            usage: nil,
                            interrupted: bubble.interrupted && finalPartIsText)))
            }
        }
        // Attach stop reason, usage and interrupted state to the final text
        // item so metadata displays once cleanly at the bottom of the reply.
        if let lastTextIndex = result.lastIndex(where: { item -> Bool in
            if case .assistantText = item { return true }
            return false
        }) {
            if case .assistantText(var item) = result[lastTextIndex] {
                item.stopReason = bubble.interrupted ? "interrupted" : nil
                item.usage = bubble.usage
                item.interrupted = bubble.interrupted && finalPartIsText
                result[lastTextIndex] = .assistantText(item)
            }
        }
        return result
    }

    /// Groups contiguous runs of work items into bursts when at least two
    /// visible work items are present; a lone tool or thought stays single.
    static func group(items: [TimelineItem]) -> [TranscriptSegment] {
        var segments: [TranscriptSegment] = []
        var index = 0
        while index < items.count {
            if !items[index].isWork {
                segments.append(.single(items[index]))
                index += 1
                continue
            }
            let start = index
            while index < items.count, items[index].isWork {
                index += 1
            }
            let run = Array(items[start..<index])
            let burst = WorkBurst.collect(items: run)
            let visible = burst.edits + burst.reads + burst.commands
                + burst.searches + burst.otherTools + burst.thoughts
            if visible >= 2 {
                segments.append(.burst(burst))
            } else {
                for item in run { segments.append(.single(item)) }
            }
        }
        return segments
    }

    // MARK: Spacing

    /// Vertical rhythm between consecutive transcript segments: comfortable
    /// `8pt` between work rows, bursts and notices, `12pt` from a work burst
    /// to the assistant reply that follows it, and `20pt` before a new user
    /// turn.
    static func segmentGap(previous: TranscriptSegment, current: TranscriptSegment) -> CGFloat {
        if case .single(.user) = current { return 20 }
        if case .burst = previous, case .single(.assistantText) = current { return 12 }
        return 8
    }

    // MARK: Minimap

    /// Derives normalized `0...1` minimap ticks for user turns, work bursts,
    /// pending approvals and errors.
    static func minimapMarkers(for segments: [TranscriptSegment]) -> [MinimapMarker] {
        guard !segments.isEmpty else { return [] }
        let denominator = CGFloat(max(1, segments.count - 1))
        var markers: [MinimapMarker] = []
        for (index, segment) in segments.enumerated() {
            let offset: CGFloat = segments.count == 1 ? 0 : CGFloat(index) / denominator
            switch segment {
            case .single(.user(let bubble)):
                let preview = oneLine(bubble.text).map { "You: \($0)" } ?? "You"
                markers.append(
                    MinimapMarker(
                        id: "m-\(segment.id)",
                        kind: .user,
                        offset: offset,
                        segmentID: segment.id,
                        preview: preview))
            case .single(.error(let row)):
                markers.append(
                    MinimapMarker(
                        id: "m-\(segment.id)",
                        kind: .error,
                        offset: offset,
                        segmentID: segment.id,
                        preview: oneLine(row.message) ?? "Error"))
            case .single(.tool(let tool)) where tool.approvalID != nil:
                markers.append(
                    MinimapMarker(
                        id: "m-\(segment.id)",
                        kind: .approval,
                        offset: offset,
                        segmentID: segment.id,
                        preview: "\(tool.title): approval needed"))
            case .burst(let burst):
                markers.append(
                    MinimapMarker(
                        id: "m-\(segment.id)",
                        kind: burst.needsApproval ? .approval : .burst,
                        offset: offset,
                        segmentID: segment.id,
                        preview: burst.summaryTitle))
            default:
                break
            }
        }
        return markers
    }

    // MARK: Row presentation helpers

    /// Whether an assistant text block should show the `CELESTE` header. The
    /// header is suppressed when the block continues Celeste's own turn right
    /// after a work burst, another reply block or a lone thought row.
    static func showsAssistantHeader(previous: TranscriptSegment?, current: TranscriptSegment) -> Bool {
        guard case .single(.assistantText) = current else { return false }
        guard let previous else { return true }
        switch previous {
        case .burst:
            return false
        case .single(.assistantText), .single(.reasoning):
            return false
        default:
            return true
        }
    }

    /// Normalizes a tool-supplied path into a workspace-relative path.
    static func workspacePath(_ raw: String) -> String {
        var path = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while path.hasPrefix("./") { path.removeFirst(2) }
        while path.hasPrefix("/") { path.removeFirst() }
        return path
    }

    /// A one-line command preview for shell-like tool arguments.
    static func command(from arguments: JSONValue) -> String? {
        guard case .object(let object) = arguments else { return nil }
        for key in ["command", "cmd"] {
            if case .string(let raw)? = object[key], let line = oneLine(raw) { return line }
        }
        return nil
    }

    // MARK: Tool classification & paths

    static func category(of name: String) -> ToolCategory {
        switch name {
        case "edit", "multi_edit", "write", "delete", "patch":
            return .edit
        case "bash", "shell", "run":
            return .command
        case "read", "list", "glob", "ls", "view_image":
            return .read
        case "grep", "rg", "search", "find", "web_search", "web_fetch":
            return .search
        default:
            let lower = name.lowercased()
            if lower == "ripgrep" || lower.contains("search") || lower.contains("grep")
                || lower.contains("find") {
                return .search
            }
            return .other
        }
    }

    /// The target path carried by a tool's arguments, checking the common
    /// keys in order and collapsing whitespace to a single line.
    static func path(from arguments: JSONValue) -> String? {
        guard case .object(let object) = arguments else { return nil }
        for key in ["path", "file", "file_path", "target"] {
            if case .string(let raw)? = object[key], let value = oneLine(raw) {
                return value
            }
        }
        return nil
    }

    /// The path an edit-like tool call touched, falling back to the output's
    /// diff path or first written file for replayed transcripts.
    static func touchedPath(of tool: ToolEntry) -> String? {
        guard category(of: tool.name) == .edit else { return nil }
        if let path = path(from: tool.arguments) { return path }
        if let diffPath = tool.output?.diff?.path, let value = oneLine(diffPath) {
            return value
        }
        if let written = tool.output?.written.first, let value = oneLine(written) {
            return value
        }
        return nil
    }

    /// Collapses runs of whitespace into single spaces; `nil` when empty.
    static func oneLine(_ text: String) -> String? {
        let collapsed = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return collapsed.isEmpty ? nil : collapsed
    }

    /// The final path component, used for compact file chips.
    static func basename(_ path: String) -> String {
        let trimmed = path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let slash = trimmed.lastIndex(of: "/") else {
            return trimmed.isEmpty ? path : trimmed
        }
        let name = String(trimmed[trimmed.index(after: slash)...])
        return name.isEmpty ? path : name
    }
}

// MARK: - ANSI SGR parsing

enum ANSIColor: Equatable, Sendable {
    /// 0...7: black, red, green, yellow, blue, magenta, cyan, white.
    case standard(Int)
    /// 0...7 bright variants.
    case bright(Int)
    /// 256-color palette index (`38;5;n`).
    case indexed(Int)
    /// 24-bit truecolor (`38;2;r;g;b`).
    case rgb(Int, Int, Int)
}

struct ANSIStyle: Equatable, Sendable {
    var foreground: ANSIColor? = nil
    var bold: Bool = false
    var dim: Bool = false
    var italic: Bool = false
    var underline: Bool = false
}

struct ANSIRun: Equatable, Sendable {
    var text: String
    var style: ANSIStyle
}

enum ANSIParser {
    /// Strips ANSI escape sequences, keeping only the visible text.
    static func strip(_ text: String) -> String {
        guard text.utf8.contains(0x1B) else { return text }
        return parse(text).map(\.text).joined()
    }

    /// Splits `text` into styled runs by interpreting CSI SGR sequences
    /// (`ESC [ ... m`). Other CSI and OSC sequences are consumed and ignored.
    static func parse(_ text: String) -> [ANSIRun] {
        guard text.utf8.contains(0x1B) else {
            return text.isEmpty ? [] : [ANSIRun(text: text, style: ANSIStyle())]
        }
        let scalars = Array(text.unicodeScalars)
        var runs: [ANSIRun] = []
        var current = ANSIStyle()
        var buffer = String()
        var index = 0

        func flush() {
            guard !buffer.isEmpty else { return }
            runs.append(ANSIRun(text: buffer, style: current))
            buffer.removeAll(keepingCapacity: true)
        }

        while index < scalars.count {
            let scalar = scalars[index]
            if scalar.value == 0x1B {
                guard index + 1 < scalars.count else {
                    index += 1
                    continue
                }
                let next = scalars[index + 1]
                if next.value == 0x5B { // '['
                    // CSI: parameter bytes 0x30...0x3F, intermediates 0x20...0x2F,
                    // final byte 0x40...0x7E.
                    var cursor = index + 2
                    while cursor < scalars.count, (0x30...0x3F).contains(scalars[cursor].value) {
                        cursor += 1
                    }
                    while cursor < scalars.count, (0x20...0x2F).contains(scalars[cursor].value) {
                        cursor += 1
                    }
                    if cursor < scalars.count {
                        let final = scalars[cursor]
                        var params = ""
                        var paramIndex = index + 2
                        while paramIndex < cursor {
                            params.unicodeScalars.append(scalars[paramIndex])
                            paramIndex += 1
                        }
                        if final.value == 0x6D { // 'm'
                            flush()
                            applySGR(params, to: &current)
                        }
                        index = cursor + 1
                    } else {
                        index = scalars.count
                    }
                } else if next.value == 0x5D { // ']' — OSC
                    var cursor = index + 2
                    while cursor < scalars.count {
                        if scalars[cursor].value == 0x07 { // BEL
                            cursor += 1
                            break
                        }
                        if scalars[cursor].value == 0x1B,
                           cursor + 1 < scalars.count,
                           scalars[cursor + 1].value == 0x5C { // ST: ESC '\'
                            cursor += 2
                            break
                        }
                        cursor += 1
                    }
                    index = cursor
                } else {
                    // Two-character escape sequence.
                    index += 2
                }
            } else {
                buffer.unicodeScalars.append(scalar)
                index += 1
            }
        }
        flush()
        return runs
    }

    /// Maps a 256-color palette index onto the closest basic/bright ANSI color
    /// for the angelcore palette.
    static func colorIndex(_ value: Int) -> ANSIColor {
        let clamped = max(0, min(255, value))
        if clamped < 8 { return .standard(clamped) }
        if clamped < 16 { return .bright(clamped - 8) }
        if clamped >= 232 {
            if clamped >= 248 { return .bright(7) }
            if clamped >= 240 { return .standard(7) }
            return .bright(0)
        }
        let cube = clamped - 16
        let r = cube / 36
        let g = (cube / 6) % 6
        let b = cube % 6
        let high = max(r, max(g, b))
        let low = min(r, min(g, b))
        if high == low {
            return high >= 4 ? .bright(7) : .standard(0)
        }
        if r >= g, r >= b {
            return g >= b + 2 ? .bright(3) : .standard(1)
        }
        if g >= r, g >= b {
            return b >= r + 2 ? .bright(6) : .standard(2)
        }
        return r >= g + 2 ? .bright(5) : .standard(4)
    }

    private static func applySGR(_ params: String, to style: inout ANSIStyle) {
        var numbers: [Int] = []
        let tokens = params.split(separator: ";", omittingEmptySubsequences: false)
        for token in tokens {
            for piece in token.split(separator: ":", omittingEmptySubsequences: false) {
                numbers.append(Int(piece) ?? 0)
            }
        }
        if numbers.isEmpty { numbers = [0] }

        var index = 0
        while index < numbers.count {
            let code = numbers[index]
            switch code {
            case 0:
                style = ANSIStyle()
            case 1:
                style.bold = true
            case 2:
                style.dim = true
            case 3:
                style.italic = true
            case 4:
                style.underline = true
            case 22:
                style.bold = false
                style.dim = false
            case 23:
                style.italic = false
            case 24:
                style.underline = false
            case 30...37:
                style.foreground = .standard(code - 30)
            case 39:
                style.foreground = nil
            case 90...97:
                style.foreground = .bright(code - 90)
            case 38:
                if index + 1 < numbers.count, numbers[index + 1] == 5, index + 2 < numbers.count {
                    style.foreground = .indexed(max(0, min(255, numbers[index + 2])))
                    index += 2
                } else if index + 1 < numbers.count, numbers[index + 1] == 2,
                          index + 4 < numbers.count {
                    style.foreground = .rgb(
                        max(0, min(255, numbers[index + 2])),
                        max(0, min(255, numbers[index + 3])),
                        max(0, min(255, numbers[index + 4])))
                    index += 4
                }
            case 48:
                // Background colors are ignored: transcript panels own the fill.
                if index + 1 < numbers.count, numbers[index + 1] == 5, index + 2 < numbers.count {
                    index += 2
                } else if index + 1 < numbers.count, numbers[index + 1] == 2,
                          index + 4 < numbers.count {
                    index += 4
                }
            case 40...47, 49, 100...107:
                break
            default:
                break
            }
            index += 1
        }
    }
}

// MARK: - Unified diff extraction

struct DiffLine: Equatable, Sendable {
    enum Kind: Equatable, Sendable {
        case hunk
        case context
        case addition
        case deletion
    }

    var kind: Kind
    /// The full line including its `+`, `-`, ` ` or `@@` prefix.
    var text: String
}

struct ToolDiffPreview: Equatable, Sendable {
    var path: String?
    var lines: [DiffLine]
    var additions: Int
    var deletions: Int
}

enum ChatDiffBuilder {
    /// Extracts a displayable diff from tool arguments (`old_string` +
    /// `new_string`, an `edits` array, or a raw `diff`/`patch` string), falling
    /// back to the output's before/after pair.
    static func preview(arguments: JSONValue, output: ToolOutputInfo?) -> ToolDiffPreview? {
        if let preview = argumentDiff(arguments) { return preview }
        if let diff = output?.diff {
            return beforeAfterDiff(path: diff.path, before: diff.before, after: diff.after)
        }
        return nil
    }

    /// Extracts a diff carried directly by tool arguments, or `nil`.
    static func argumentDiff(_ arguments: JSONValue) -> ToolDiffPreview? {
        if case .string(let raw) = arguments {
            return looksLikeUnifiedDiff(raw) ? parseUnifiedPreview(raw, path: nil) : nil
        }
        guard case .object(let object) = arguments else { return nil }
        let path = ["path", "file_path", "file", "target"].lazy.compactMap { key -> String? in
            if case .string(let value)? = object[key] { return ChatTimeline.oneLine(value) }
            return nil
        }.first

        let old = stringValue(object["old_string"]) ?? stringValue(object["old_str"])
        let new = stringValue(object["new_string"]) ?? stringValue(object["new_str"])
        if let old, let new {
            return beforeAfterDiff(path: path, before: old, after: new)
        }

        if case .array(let edits)? = object["edits"] {
            var combined: [DiffLine] = []
            for edit in edits {
                guard case .object(let item) = edit,
                      let old = stringValue(item["old_string"]) ?? stringValue(item["old_str"]),
                      let new = stringValue(item["new_string"]) ?? stringValue(item["new_str"])
                else { continue }
                combined.append(contentsOf: unified(old: old, new: new))
            }
            if !combined.isEmpty {
                return makePreview(path: path, lines: combined)
            }
        }

        if let raw = stringValue(object["diff"]) ?? stringValue(object["patch"]), !raw.isEmpty {
            return parseUnifiedPreview(raw, path: path)
        }
        return nil
    }

    /// Builds a unified diff from a before/after pair.
    static func beforeAfterDiff(path: String?, before: String, after: String) -> ToolDiffPreview? {
        let lines = unified(old: before, new: after)
        guard !lines.isEmpty else { return nil }
        return makePreview(path: path.flatMap(ChatTimeline.oneLine), lines: lines)
    }

    /// Parses an existing unified diff string (`---`/`+++`/`@@`/`+`/`-`).
    static func parseUnified(_ raw: String) -> [DiffLine] {
        let normalized = raw
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
        let lines = normalized.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        var result: [DiffLine] = []
        for line in lines {
            if line.hasPrefix("+++") || line.hasPrefix("---")
                || line.hasPrefix("diff --git") || line.hasPrefix("index ") {
                continue
            }
            if line.hasPrefix("@@") {
                result.append(DiffLine(kind: .hunk, text: line))
            } else if line.hasPrefix("+") {
                result.append(DiffLine(kind: .addition, text: line))
            } else if line.hasPrefix("-") {
                result.append(DiffLine(kind: .deletion, text: line))
            } else if line.hasPrefix(" ") {
                result.append(DiffLine(kind: .context, text: line))
            } else if line.isEmpty {
                continue
            } else if line.hasPrefix("\\") {
                continue
            } else {
                result.append(DiffLine(kind: .context, text: " " + line))
            }
        }
        return result
    }

    /// Builds unified diff lines from a before/after pair, trimming shared
    /// prefix/suffix context and using an LCS table for the middle.
    static func unified(old: String, new: String) -> [DiffLine] {
        let oldLines = splitLines(old)
        let newLines = splitLines(new)
        if oldLines == newLines { return [] }

        var prefix = 0
        while prefix < oldLines.count, prefix < newLines.count, oldLines[prefix] == newLines[prefix] {
            prefix += 1
        }
        var suffix = 0
        while suffix < oldLines.count - prefix, suffix < newLines.count - prefix,
              oldLines[oldLines.count - 1 - suffix] == newLines[newLines.count - 1 - suffix] {
            suffix += 1
        }

        var lines: [DiffLine] = []
        let oldStart = oldLines.isEmpty ? 0 : 1
        let newStart = newLines.isEmpty ? 0 : 1
        lines.append(
            DiffLine(
                kind: .hunk,
                text: "@@ -\(oldStart),\(oldLines.count) +\(newStart),\(newLines.count) @@"))

        let contextLimit = 2
        if prefix > 0 {
            let start = max(0, prefix - contextLimit)
            if start > 0 {
                lines.append(DiffLine(kind: .hunk, text: "  ⋯"))
            }
            for line in oldLines[start..<prefix] {
                lines.append(DiffLine(kind: .context, text: " " + line))
            }
        }

        let oldMid = Array(oldLines[prefix..<(oldLines.count - suffix)])
        let newMid = Array(newLines[prefix..<(newLines.count - suffix)])
        lines.append(contentsOf: middleDiff(old: oldMid, new: newMid))

        if suffix > 0 {
            let suffixStart = oldLines.count - suffix
            let end = min(oldLines.count, suffixStart + contextLimit)
            for line in oldLines[suffixStart..<end] {
                lines.append(DiffLine(kind: .context, text: " " + line))
            }
            if end < oldLines.count {
                lines.append(DiffLine(kind: .hunk, text: "  ⋯"))
            }
        }
        return lines
    }

    // MARK: Internals

    private static func stringValue(_ value: JSONValue?) -> String? {
        guard case .string(let text)? = value else { return nil }
        return text
    }

    private static func looksLikeUnifiedDiff(_ raw: String) -> Bool {
        raw.contains("@@ ") || raw.hasPrefix("--- ") || raw.hasPrefix("diff --git")
    }

    private static func parseUnifiedPreview(_ raw: String, path: String?) -> ToolDiffPreview? {
        let lines = parseUnified(raw)
        guard !lines.isEmpty else { return nil }
        return makePreview(path: path, lines: lines)
    }

    private static func makePreview(path: String?, lines: [DiffLine]) -> ToolDiffPreview {
        ToolDiffPreview(
            path: path,
            lines: lines,
            additions: lines.filter { $0.kind == .addition }.count,
            deletions: lines.filter { $0.kind == .deletion }.count)
    }

    private static func splitLines(_ text: String) -> [String] {
        if text.isEmpty { return [] }
        return text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
    }

    private static func middleDiff(old: [String], new: [String]) -> [DiffLine] {
        if old.isEmpty {
            return new.map { DiffLine(kind: .addition, text: "+" + $0) }
        }
        if new.isEmpty {
            return old.map { DiffLine(kind: .deletion, text: "-" + $0) }
        }
        // Guard against quadratic blow-ups on very large files.
        if old.count * new.count > 40_000 {
            return old.map { DiffLine(kind: .deletion, text: "-" + $0) }
                + new.map { DiffLine(kind: .addition, text: "+" + $0) }
        }
        let m = old.count
        let n = new.count
        var table = Array(repeating: Array(repeating: 0, count: n + 1), count: m + 1)
        for i in stride(from: m - 1, through: 0, by: -1) {
            for j in stride(from: n - 1, through: 0, by: -1) {
                table[i][j] = old[i] == new[j]
                    ? table[i + 1][j + 1] + 1
                    : max(table[i + 1][j], table[i][j + 1])
            }
        }
        var result: [DiffLine] = []
        var i = 0
        var j = 0
        while i < m, j < n {
            if old[i] == new[j] {
                result.append(DiffLine(kind: .context, text: " " + old[i]))
                i += 1
                j += 1
            } else if table[i + 1][j] >= table[i][j + 1] {
                result.append(DiffLine(kind: .deletion, text: "-" + old[i]))
                i += 1
            } else {
                result.append(DiffLine(kind: .addition, text: "+" + new[j]))
                j += 1
            }
        }
        while i < m {
            result.append(DiffLine(kind: .deletion, text: "-" + old[i]))
            i += 1
        }
        while j < n {
            result.append(DiffLine(kind: .addition, text: "+" + new[j]))
            j += 1
        }
        return result
    }
}
