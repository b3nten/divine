import Foundation

// The transcript reducer: a pure value type that folds snapshot history and
// live server events into rows a SwiftUI list can render. Keeping it free of
// SwiftUI and networking makes every protocol transition testable.

// MARK: - Presentation helpers

enum ToolPresentation {
    static func displayName(_ name: String) -> String {
        switch name {
        case "bash": return "Shell"
        case "read": return "Read"
        case "write": return "Write"
        case "edit", "multi_edit": return "Edit"
        case "glob": return "Find Files"
        case "grep": return "Search"
        case "ls": return "List"
        case "web_search": return "Web Search"
        case "web_fetch", "fetch": return "Fetch"
        case "spawn_agent", "spawn_worker": return "Delegate"
        case "send_agent", "send_worker": return "Follow Up"
        case "wait_agent", "wait_worker": return "Wait for Worker"
        case "close_agent", "close_worker": return "Close Worker"
        case "list_agents", "list_workers": return "Workers"
        case "inspect_agent", "inspect_worker": return "Inspect Worker"
        default:
            if name.isEmpty { return "Tool" }
            return name
                .split(whereSeparator: { $0 == "_" || $0 == "-" || $0 == " " })
                .map { $0.prefix(1).uppercased() + $0.dropFirst() }
                .joined(separator: " ")
        }
    }

    static func symbol(_ name: String) -> String {
        switch name {
        case "bash": "terminal"
        case "read": "doc.text"
        case "write": "square.and.pencil"
        case "edit", "multi_edit": "pencil.line"
        case "glob": "folder"
        case "grep": "magnifyingglass"
        case "ls": "list.bullet"
        case "web_search": "globe"
        case "web_fetch", "fetch": "arrow.down.circle"
        case "spawn_agent", "spawn_worker": "person.2"
        case "send_agent", "send_worker": "paperplane"
        case "wait_agent", "wait_worker": "hourglass"
        case "close_agent", "close_worker": "xmark.circle"
        case "list_agents", "list_workers": "person.3"
        case "inspect_agent", "inspect_worker": "eye"
        default: "wrench.and.screwdriver"
        }
    }
}

enum ChatPermissionOption {
    static let all: [(value: String, label: String, symbol: String, detail: String)] = [
        ("write", "Write", "pencil", "Read, edit and run commands in the workspace."),
        ("read_only", "Read-only", "eye", "Inspect files without changing them."),
        ("chat", "Chat", "bubble.left.and.bubble.right", "Talk with the model, without workspace tools."),
    ]

    static func label(_ value: String) -> String {
        all.first { $0.value == value }?.label ?? value
    }

    static func symbol(_ value: String) -> String {
        all.first { $0.value == value }?.symbol ?? "pencil"
    }
}

enum ChatApprovalOption {
    static let all: [(value: String, label: String, symbol: String, detail: String)] = [
        ("ask", "Ask", "hand.raised", "Ask before every tool call."),
        ("auto_review", "Auto-review", "checkmark.shield", "Let a reviewer allow safe calls; ask when unsure."),
        ("yolo", "YOLO", "bolt.fill", "Run tools without asking."),
    ]

    static func label(_ value: String) -> String {
        all.first { $0.value == value }?.label ?? value
    }

    static func symbol(_ value: String) -> String {
        all.first { $0.value == value }?.symbol ?? "hand.raised"
    }
}

enum ChatTurnOutcome {
    static func isRetryable(_ outcome: String?) -> Bool {
        guard let outcome else { return false }
        return ["cancelled", "failed", "interrupted"].contains(outcome)
    }

    static func label(_ outcome: String?) -> String? {
        switch outcome {
        case "completed": nil
        case "cancelled": "Cancelled"
        case "failed": "Failed"
        case "interrupted": "Interrupted"
        case let other?: other.isEmpty ? nil : other.capitalized
        case nil: nil
        }
    }
}

// MARK: - Row models

struct UserBubble: Equatable, Identifiable, Sendable {
    var id: String
    var text: String
    var attachments: [ChatAttachment]
}

enum AssistantPartRow: Equatable, Sendable {
    case text(String)
    case reasoning(String)
}

struct AssistantBubble: Equatable, Identifiable, Sendable {
    var id: String
    var parts: [AssistantPartRow]
    var interrupted: Bool = false
    var usage: WireUsage? = nil
}

struct NoticeRow: Equatable, Identifiable, Sendable {
    var id: String
    var notice: WireNotice
    var presentation: NoticePresentation
}

struct CompactionRow: Equatable, Identifiable, Sendable {
    var compactionID: UInt64
    var automatic: Bool
    var instructions: String?
    var outcome: WireCompactionOutcome?

    var id: String { "c:\(compactionID)" }
    var isRunning: Bool { outcome == nil }
}

enum StatusState: Equatable, Sendable {
    case requested
    case received(WireStatusReport)
    case failed(String)
}

struct StatusRow: Equatable, Identifiable, Sendable {
    var statusID: UInt64
    var state: StatusState

    var id: String { "s:\(statusID)" }
}

struct ConfiguredRow: Equatable, Identifiable, Sendable {
    var id: String
    var provider: String
    var model: String
    var contextWindow: UInt32?
    var reasoning: ReasoningLevel?
}

struct ErrorRow: Equatable, Identifiable, Sendable {
    var id: String
    var message: String
}

enum ToolRunState: Equatable, Sendable {
    case pending
    case running
    case ok
    case invalidArguments
    case failed
    case timedOut
    case cancelled
    case denied(String)

    init(_ status: WireToolStatus) {
        switch status {
        case .ok: self = .ok
        case .invalidArguments: self = .invalidArguments
        case .failed: self = .failed
        case .timedOut: self = .timedOut
        case .cancelled: self = .cancelled
        case .denied(let by): self = .denied(by)
        }
    }

    var isActive: Bool { self == .pending || self == .running }
    var isFailure: Bool {
        switch self {
        case .pending, .running, .ok: false
        default: true
        }
    }

    var label: String {
        switch self {
        case .pending: "Queued"
        case .running: "Running"
        case .ok: "Done"
        case .invalidArguments: "Invalid arguments"
        case .failed: "Failed"
        case .timedOut: "Timed out"
        case .cancelled: "Cancelled"
        case .denied(let by): by == "user" ? "Denied" : "Blocked by policy"
        }
    }
}

struct ToolDiffInfo: Equatable, Sendable {
    var path: String
    var before: String
    var after: String
}

struct ToolOutputInfo: Equatable, Sendable {
    var text: String
    var annotation: String?
    var written: [String]
    var diff: ToolDiffInfo?
    var attachments: [ChatAttachment]
    var truncated: WireTruncation?
    var exitCode: Int32?
    var durationSeconds: Double?

    init(_ wire: WireToolOutput) {
        text = wire.text
        annotation = wire.annotation
        written = wire.written
        diff = wire.diff.map { ToolDiffInfo(path: $0.path, before: $0.before, after: $0.after) }
        attachments = wire.attachments.map(ChatAttachment.init(wire:))
        truncated = wire.truncated
        exitCode = wire.exit_code
        durationSeconds = wire.duration
    }

    init(
        text: String,
        annotation: String? = nil,
        written: [String] = [],
        diff: ToolDiffInfo? = nil,
        attachments: [ChatAttachment] = [],
        truncated: WireTruncation? = nil,
        exitCode: Int32? = nil,
        durationSeconds: Double? = nil
    ) {
        self.text = text
        self.annotation = annotation
        self.written = written
        self.diff = diff
        self.attachments = attachments
        self.truncated = truncated
        self.exitCode = exitCode
        self.durationSeconds = durationSeconds
    }

    var durationLabel: String? {
        guard let seconds = durationSeconds, seconds > 0 else { return nil }
        if seconds < 1 { return "\(Int((seconds * 1000).rounded())) ms" }
        if seconds < 60 { return String(format: "%.1f s", seconds) }
        let minutes = Int(seconds) / 60
        let remainder = Int(seconds) % 60
        return "\(minutes)m \(remainder)s"
    }
}

struct ToolReviewInfo: Equatable, Sendable {
    var reviewing: Bool
    var decision: String?
    var reason: String?
    var error: String?
}

struct ToolEntry: Equatable, Identifiable, Sendable {
    var callID: String
    var name: String
    var arguments: JSONValue = .null
    var status: ToolRunState = .pending
    var output: ToolOutputInfo? = nil
    var review: ToolReviewInfo? = nil
    var approvalID: UInt64? = nil

    var id: String { "t:\(callID)" }

    var title: String { ToolPresentation.displayName(name) }
    var symbol: String { ToolPresentation.symbol(name) }

    /// The second line of the collapsed row: annotation, argument hint, or the
    /// first line of output once it exists.
    var summaryLine: String? {
        if let annotation = output?.annotation, !annotation.isEmpty { return annotation }
        if let summary = arguments.argumentSummary, !summary.isEmpty { return summary }
        if let first = output?.text.split(whereSeparator: \.isNewline).first {
            let line = first.trimmingCharacters(in: .whitespaces)
            if !line.isEmpty { return String(line.prefix(160)) }
        }
        return nil
    }

    var statusLabel: String {
        if approvalID != nil { return "Needs approval" }
        if review?.reviewing == true { return "Reviewing" }
        return status.label
    }

    var isRunning: Bool {
        status.isActive || review?.reviewing == true || approvalID != nil
    }
}

struct ChatApproval: Equatable, Identifiable, Sendable {
    var id: UInt64
    var call: WireToolCall
    var subagent: String?
    var reason: String?
    /// Set while a decision is in flight so the buttons disable.
    var deciding: Bool? = nil
}

enum ChatEntry: Equatable, Identifiable, Sendable {
    case user(UserBubble)
    case assistant(AssistantBubble)
    case tool(ToolEntry)
    case notice(NoticeRow)
    case compaction(CompactionRow)
    case status(StatusRow)
    case configured(ConfiguredRow)
    case error(ErrorRow)

    var id: String {
        switch self {
        case .user(let bubble): bubble.id
        case .assistant(let bubble): bubble.id
        case .tool(let tool): tool.id
        case .notice(let notice): notice.id
        case .compaction(let compaction): compaction.id
        case .status(let status): status.id
        case .configured(let configured): configured.id
        case .error(let error): error.id
        }
    }

    var toolCallID: String? {
        if case .tool(let tool) = self { return tool.callID }
        return nil
    }

    var compactionID: UInt64? {
        if case .compaction(let compaction) = self { return compaction.compactionID }
        return nil
    }

    var statusID: UInt64? {
        if case .status(let status) = self { return status.statusID }
        return nil
    }
}

struct ToolDraft: Equatable, Identifiable, Sendable {
    var id: String
    var name: String
    var arguments: JSONValue = .null

    var title: String { ToolPresentation.displayName(name) }
    var symbol: String { ToolPresentation.symbol(name) }
}

struct ChatLiveState: Equatable, Sendable {
    var turnID: UInt64? = nil
    var reasoningRequested: Bool = false
    var reasoning: String = ""
    var text: String = ""
    var toolDrafts: [ToolDraft] = []
    var startedAt: Date? = nil

    var hasContent: Bool { !reasoning.isEmpty || !text.isEmpty || !toolDrafts.isEmpty }
}

struct SubagentSnapshot: Equatable, Sendable {
    var running: Int
    var waiting: Bool
    var instances: [WireSubagentInstance]
}

struct ChatApplyEffects: Equatable, Sendable {
    var serverShutdown: Bool = false
    var title: String? = nil
}

// MARK: - Transcript

struct ChatTranscript: Equatable, Sendable {
    var threadID: UInt64? = nil
    var entries: [ChatEntry] = [] {
        didSet { entriesRevision &+= 1 }
    }
    var live = ChatLiveState()
    var queue: [WirePendingMessage] = []
    var approvals: [ChatApproval] = []
    var active: Bool = false
    var turn = WireTurnStatus()
    var options = WireSessionOptions(provider: "", model: "")
    var permission: String = "write"
    var approvalMode: String = "ask"
    var subagents: SubagentSnapshot? = nil
    var cancelling: Bool = false
    var revision: Int = 0
    /// Increments only when `entries` mutates (not on live streaming token
    /// deltas), so timeline projection can skip rebuilding during streaming.
    private(set) var entriesRevision: Int = 0

    private var nextID: Int = 1

    // MARK: Derived state

    var isEmpty: Bool { entries.isEmpty && !live.hasContent }

    var retryable: Bool {
        turn.active == nil && !active && ChatTurnOutcome.isRetryable(turn.last_outcome)
    }

    var isThinking: Bool { active && !live.hasContent }

    var modelLabel: String { options.modelLabel }

    var pendingApprovalCount: Int { approvals.count }

    var hasPendingApproval: Bool { !approvals.isEmpty }

    func approval(for tool: ToolEntry) -> ChatApproval? {
        guard let id = tool.approvalID else { return nil }
        return approvals.first { $0.id == id }
    }

    func modelDetails(in providers: [WireProviderInfo]?) -> WireModelDetails? {
        guard let providers else { return nil }
        guard let provider = providers.first(where: { $0.id == options.provider }) else { return nil }
        return provider.details[options.model]
    }

    // MARK: Snapshot

    /// Replace everything with a fresh snapshot. `start.active` and the
    /// preview events that follow `end` rebuild an in-flight turn.
    mutating func loadSnapshot(start: WireSnapshotStart, items: [WireServerItem], now: Date = Date()) {
        self = ChatTranscript()
        threadID = start.id
        options = start.options
        permission = start.permission
        approvalMode = start.approval
        active = start.active
        turn = start.turn
        queue = start.pending
        live.turnID = start.turn.active
        live.startedAt = start.active ? now : nil
        for item in items {
            applyItemContents(item)
        }
        revision += 1
    }

    // MARK: Item application

    mutating func applyItem(_ item: WireServerItem) {
        applyItemContents(item)
        revision += 1
    }

    private mutating func applyItemContents(_ item: WireServerItem) {
        switch item {
        case .message(let message):
            appendMessage(message)
        case .compaction(let record):
            applyCompaction(record)
        case .configured(let configured):
            appendConfigured(
                provider: configured.provider,
                model: configured.model,
                contextWindow: configured.context_window,
                reasoning: configured.reasoning)
        case .custom(.status(let record)):
            applyStatus(record)
        case .custom(.unknown), .unknown:
            break
        }
    }

    // MARK: Event application

    @discardableResult
    mutating func apply(_ event: WireServerEvent, now: Date = Date()) -> ChatApplyEffects {
        var effects = ChatApplyEffects()
        switch event {
        case .agent(let agent):
            applyAgentEvent(agent.kind, now: now, effects: &effects)
        case .workerWarning(let message):
            appendNotice(kind: "worker", title: "Worker warning", body: message, expanded: true)
        case .item(let item):
            applyItemContents(item)
        case .approval(let approval):
            applyApproval(approval)
        case .review(let review):
            applyReview(review)
        case .settled(let id):
            settle(id)
        case .sessionUpdated:
            break
        case .threadUpdated(let thread):
            // Updates are broadcast to every live thread in the session, so
            // ignore changes that belong to a sibling or child thread.
            if threadID == nil || thread.id == threadID {
                applyThreadUpdate(thread)
                effects.title = thread.title
            }
        case .unknown:
            break
        }
        revision += 1
        return effects
    }

    private mutating func applyAgentEvent(
        _ kind: WireEventKind,
        now: Date,
        effects: inout ChatApplyEffects
    ) {
        switch kind {
        case .turnStarted(let turnID):
            active = true
            cancelling = false
            turn.active = turnID
            turn.last_outcome = nil
            subagents = nil
            live = ChatLiveState(turnID: turnID, startedAt: now)

        case .reasoningRequested:
            live.reasoningRequested = true
            if live.startedAt == nil { live.startedAt = now }

        case .delta(let delta):
            switch delta {
            case .text(let text):
                live.text += text
            case .reasoning(let text):
                live.reasoning += text
            case .toolCallStarted(let id, let name):
                if let index = live.toolDrafts.firstIndex(where: { $0.id == id }) {
                    live.toolDrafts[index].name = name
                } else {
                    live.toolDrafts.append(ToolDraft(id: id, name: name))
                }
            case .toolCallArguments(let id, let arguments):
                if let index = live.toolDrafts.firstIndex(where: { $0.id == id }) {
                    live.toolDrafts[index].arguments = arguments
                } else {
                    live.toolDrafts.append(ToolDraft(id: id, name: "", arguments: arguments))
                }
            case .unknown:
                break
            }
            if live.startedAt == nil { live.startedAt = now }

        case .committed(let content):
            appendMessage(content)
            live.reasoning = ""
            live.text = ""
            live.toolDrafts = []
            live.reasoningRequested = false

        case .queueUpdated(let pending):
            queue = pending

        case .queueDropRejected(_, let reason):
            appendNotice(
                kind: "queue", title: "Queue",
                body: reason.isEmpty ? "That message was already sent." : "Couldn't remove message: \(reason)",
                expanded: true)

        case .steerRejected(let reason):
            appendNotice(kind: "steer", title: "Steer", body: reason, expanded: true)

        case .retryRejected(let reason):
            if reason.contains("nothing to retry") { turn.last_outcome = nil }
            appendNotice(kind: "retry", title: "Retry", body: reason, expanded: true)

        case .turnFinished(let turnID, let outcome):
            if turn.active == turnID || turn.active == nil { turn.active = nil }
            turn.last_outcome = outcome
            active = false
            cancelling = false
            subagents = nil
            let folded = foldLiveDraft(interrupted: outcome != "completed")
            if !folded && outcome != "completed" && outcome != "failed" {
                let label = outcome == "cancelled" ? "Response cancelled"
                    : outcome == "interrupted" ? "Turn interrupted" : "Turn ended"
                appendNotice(kind: "turn", title: label, body: "", expanded: false)
            }

        case .compactionStarted(let id, let automatic, let instructions):
            active = true
            cancelling = false
            applyCompaction(.started(id: id, automatic: automatic, instructions: instructions))
            if live.startedAt == nil { live.startedAt = now }

        case .compactionEnded(let id, let outcome):
            applyCompaction(.ended(id: id, outcome: outcome))

        case .toolRequested(let call):
            upsertTool(call, state: .running)

        case .toolFinished(let result):
            upsertToolResult(result)

        case .configured(let model, let provider, let contextWindow, let reasoning):
            options.provider = provider
            options.model = model
            options.context_window = contextWindow
            options.reasoning = reasoning
            appendConfigured(
                provider: provider, model: model, contextWindow: contextWindow, reasoning: reasoning)

        case .configureFailed(let reason):
            appendNotice(kind: "model", title: "Model", body: reason, expanded: true)

        case .subagentActivity(let running, let waiting, let instances):
            subagents = instances.isEmpty
                ? nil
                : SubagentSnapshot(running: running, waiting: waiting, instances: instances)

        case .childSpawned, .childSaid:
            break

        case .childStopped(_, let error):
            if let error, !error.isEmpty {
                appendNotice(kind: "subagent.error", title: "Worker stopped", body: error, expanded: true)
            }

        case .failed(let error):
            let id = nextEntryID("e")
            entries.append(.error(ErrorRow(id: id, message: error)))

        case .idle(let reason):
            active = false
            cancelling = false
            subagents = nil
            if live.hasContent { _ = foldLiveDraft(interrupted: true) }
            live = ChatLiveState()
            if reason == "shutdown" { effects.serverShutdown = true }

        case .unknown:
            break
        }
    }

    // MARK: Approvals

    private mutating func applyApproval(_ approval: WireApproval) {
        upsertTool(approval.call, state: .running, approvalID: approval.id)
        if let index = approvals.firstIndex(where: { $0.id == approval.id }) {
            approvals[index].call = approval.call
            approvals[index].subagent = approval.subagent
            approvals[index].reason = approval.reason
            approvals[index].deciding = nil
        } else {
            approvals.append(
                ChatApproval(
                    id: approval.id,
                    call: approval.call,
                    subagent: approval.subagent,
                    reason: approval.reason))
        }
    }

    private mutating func settle(_ id: UInt64) {
        approvals.removeAll { $0.id == id }
        for index in entries.indices {
            guard case .tool(var tool) = entries[index], tool.approvalID == id else { continue }
            tool.approvalID = nil
            entries[index] = .tool(tool)
        }
    }

    mutating func setApprovalDeciding(id: UInt64, allow: Bool) {
        guard let index = approvals.firstIndex(where: { $0.id == id }) else { return }
        approvals[index].deciding = allow
        revision += 1
    }

    mutating func clearApprovalDeciding(id: UInt64) {
        guard let index = approvals.firstIndex(where: { $0.id == id }), approvals[index].deciding != nil else { return }
        approvals[index].deciding = nil
        revision += 1
    }

    mutating func applyThreadUpdate(_ thread: WireThreadInfo) {
        options = thread.options
        if let permission = thread.permission { self.permission = permission }
        if let approval = thread.approval { approvalMode = approval }
        revision += 1
    }

    // MARK: Messages

    private mutating func appendMessage(_ message: WireMessage) {
        switch message {
        case .system, .unknown:
            break
        case .user(let text, let attachments):
            let id = nextEntryID("u")
            entries.append(.user(UserBubble(id: id, text: text, attachments: attachments)))
        case .assistant(let assistant):
            appendAssistant(assistant)
        case .tool(let results):
            for result in results { upsertToolResult(result) }
        case .notice(let notice):
            let id = nextEntryID("n")
            entries.append(.notice(NoticeRow(id: id, notice: notice, presentation: notice.presentation)))
        }
    }

    private mutating func appendAssistant(_ assistant: WireAssistantMessage) {
        var parts: [AssistantPartRow] = []
        var calls: [WireToolCall] = []
        for part in assistant.parts {
            switch part {
            case .text(let text):
                if !text.isEmpty { parts.append(.text(text)) }
            case .reasoning(let text):
                if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    parts.append(.reasoning(text))
                }
            case .toolCall(let call):
                calls.append(call)
            case .signature, .unknown:
                break
            }
        }
        if !parts.isEmpty {
            let id = nextEntryID("a")
            entries.append(.assistant(AssistantBubble(id: id, parts: parts, usage: assistant.usage)))
        }
        for call in calls { upsertTool(call) }
    }

    /// Folds uncommitted streaming text into a finished bubble so a cancelled
    /// or interrupted turn doesn't lose what had already arrived.
    private mutating func foldLiveDraft(interrupted: Bool) -> Bool {
        var parts: [AssistantPartRow] = []
        if !live.reasoning.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            parts.append(.reasoning(live.reasoning))
        }
        if !live.text.isEmpty {
            parts.append(.text(live.text))
        }
        let folded = !parts.isEmpty
        if folded {
            let id = nextEntryID("a")
            entries.append(
                .assistant(AssistantBubble(id: id, parts: parts, interrupted: interrupted)))
        }
        live = ChatLiveState()
        return folded
    }

    private mutating func appendNotice(kind: String, title: String?, body: String, expanded: Bool) {
        let notice = WireNotice(kind: kind, title: title, body: body)
        let presentation = NoticePresentation(
            label: title ?? "Notice",
            body: body.trimmingCharacters(in: .whitespacesAndNewlines),
            expandedByDefault: expanded)
        let id = nextEntryID("n")
        entries.append(.notice(NoticeRow(id: id, notice: notice, presentation: presentation)))
    }

    private mutating func appendConfigured(
        provider: String,
        model: String,
        contextWindow: UInt32?,
        reasoning: ReasoningLevel?
    ) {
        let id = nextEntryID("cfg")
        entries.append(
            .configured(
                ConfiguredRow(
                    id: id,
                    provider: provider,
                    model: model,
                    contextWindow: contextWindow,
                    reasoning: reasoning)))
    }

    // MARK: Tools

    private mutating func upsertTool(
        _ call: WireToolCall,
        state: ToolRunState? = nil,
        approvalID: UInt64? = nil
    ) {
        if let index = entries.firstIndex(where: { $0.toolCallID == call.id }) {
            guard case .tool(var tool) = entries[index] else { return }
            if !call.name.isEmpty { tool.name = call.name }
            if call.arguments != .null { tool.arguments = call.arguments }
            if let state {
                // A late Committed or ToolRequested must never move a running or
                // finished tool backwards.
                if tool.status.isActive {
                    if state.isActive {
                        tool.status = (tool.status == .running || state == .running) ? .running : .pending
                    } else {
                        tool.status = state
                    }
                }
            }
            if let approvalID { tool.approvalID = approvalID }
            entries[index] = .tool(tool)
        } else {
            entries.append(
                .tool(
                    ToolEntry(
                        callID: call.id,
                        name: call.name,
                        arguments: call.arguments,
                        status: state ?? .pending,
                        approvalID: approvalID)))
        }
    }

    private mutating func upsertToolResult(_ result: WireToolResult) {
        let state = ToolRunState(result.status)
        let output = ToolOutputInfo(result.output)
        if let index = entries.firstIndex(where: { $0.toolCallID == result.id }) {
            guard case .tool(var tool) = entries[index] else { return }
            if !result.tool.isEmpty { tool.name = result.tool }
            tool.status = state
            tool.output = output
            tool.approvalID = nil
            if var review = tool.review {
                review.reviewing = false
                tool.review = review
            }
            entries[index] = .tool(tool)
        } else {
            entries.append(
                .tool(
                    ToolEntry(
                        callID: result.id,
                        name: result.tool,
                        arguments: .null,
                        status: state,
                        output: output)))
        }
    }

    private mutating func applyReview(_ review: WireReviewEvent) {
        let callID = review.callID
        guard !callID.isEmpty,
              let index = entries.firstIndex(where: { $0.toolCallID == callID }),
              case .tool(var tool) = entries[index]
        else { return }
        switch review {
        case .started:
            tool.review = ToolReviewInfo(reviewing: true, decision: nil, reason: nil, error: nil)
        case .finished(_, _, let decision, let reason):
            tool.review = ToolReviewInfo(
                reviewing: false,
                decision: decision,
                reason: reason.isEmpty ? nil : reason,
                error: nil)
        case .failed(_, _, let error):
            tool.review = ToolReviewInfo(reviewing: false, decision: nil, reason: nil, error: error)
        case .unknown:
            return
        }
        entries[index] = .tool(tool)
    }

    // MARK: Compaction and status

    private mutating func applyCompaction(_ record: WireCompactionRecord) {
        switch record {
        case .started(let id, let automatic, let instructions):
            if let index = entries.firstIndex(where: { $0.compactionID == id }) {
                guard case .compaction(var row) = entries[index] else { return }
                row.automatic = automatic
                row.instructions = instructions
                entries[index] = .compaction(row)
            } else {
                entries.append(
                    .compaction(
                        CompactionRow(
                            compactionID: id,
                            automatic: automatic,
                            instructions: instructions,
                            outcome: nil)))
            }
        case .ended(let id, let outcome):
            if let index = entries.firstIndex(where: { $0.compactionID == id }) {
                guard case .compaction(var row) = entries[index] else { return }
                row.outcome = outcome
                entries[index] = .compaction(row)
            } else {
                entries.append(
                    .compaction(
                        CompactionRow(
                            compactionID: id,
                            automatic: false,
                            instructions: nil,
                            outcome: outcome)))
            }
        case .unknown:
            break
        }
    }

    private mutating func applyStatus(_ record: WireStatusRecord) {
        switch record {
        case .requested(let id):
            upsertStatus(id: id, state: .requested)
        case .received(let id, let report):
            upsertStatus(id: id, state: .received(report))
        case .failed(let id, let error):
            upsertStatus(id: id, state: .failed(error))
        case .unknown:
            break
        }
    }

    private mutating func upsertStatus(id: UInt64, state: StatusState) {
        if let index = entries.firstIndex(where: { $0.statusID == id }) {
            entries[index] = .status(StatusRow(statusID: id, state: state))
        } else {
            entries.append(.status(StatusRow(statusID: id, state: state)))
        }
    }

    // MARK: Identifiers

    private mutating func nextEntryID(_ prefix: String) -> String {
        let id = "\(prefix)\(nextID)"
        nextID += 1
        return id
    }

    // MARK: Export

    /// Plain-text rendering for "Copy Conversation".
    func plainText(title: String) -> String {
        var lines: [String] = []
        if !title.isEmpty {
            lines.append("# \(title)")
            lines.append("")
        }
        for entry in entries {
            switch entry {
            case .user(let bubble):
                if !bubble.text.isEmpty { lines.append("You: \(bubble.text)") }
                if !bubble.attachments.isEmpty {
                    lines.append("[Attachments: \(bubble.attachments.map(\.displayName).joined(separator: ", "))]")
                }
            case .assistant(let bubble):
                for part in bubble.parts {
                    switch part {
                    case .text(let text): lines.append(text)
                    case .reasoning(let text): lines.append("[Thinking]\n\(text)")
                    }
                }
                if bubble.interrupted { lines.append("[Interrupted]") }
            case .tool(let tool):
                var line = "[Tool \(tool.name): \(tool.status.label)]"
                if let summary = tool.summaryLine { line += " \(summary)" }
                lines.append(line)
                if let text = tool.output?.text, !text.isEmpty { lines.append(text) }
            case .notice(let notice):
                let body = notice.presentation.body
                lines.append(body.isEmpty ? "[\(notice.presentation.label)]" : "[\(notice.presentation.label)] \(body)")
            case .compaction(let compaction):
                if case .completed(let summary, _, _)? = compaction.outcome {
                    lines.append("[Compacted] \(summary)")
                } else {
                    lines.append("[Compaction]")
                }
            case .status(let status):
                switch status.state {
                case .requested: lines.append("[Status requested]")
                case .failed(let error): lines.append("[Status failed] \(error)")
                case .received(let report): lines.append("[Status] \(report.summary)")
                }
            case .configured(let configured):
                lines.append("[Model: \(configured.provider):\(configured.model)]")
            case .error(let error):
                lines.append("[Error] \(error.message)")
            }
            lines.append("")
        }
        if !live.text.isEmpty {
            lines.append(live.text)
            lines.append("")
        }
        return lines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
