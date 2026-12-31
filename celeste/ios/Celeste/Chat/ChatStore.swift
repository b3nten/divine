import Combine
import Foundation
#if canImport(UIKit)
import UIKit
#endif

struct ChatDraft {
    let text: String
    let attachments: [StagedAttachment]
}

/// Isolated observable holder for the composer text so typing never invalidates
/// `ChatView`, the transcript, or floating Liquid Glass chrome on each keystroke.
@MainActor
final class ChatDraftState: ObservableObject {
    @Published var text: String = ""
}

/// Drives one live thread: owns the web socket, reconnect loop, outgoing
/// commands, composer draft and staged attachments. All UI state lives on the
/// main actor; the pure reducer in `ChatTranscript` does the event folding.
@MainActor
final class ChatStore: ObservableObject {
    let remote: Remote
    let workspace: Workspace
    @Published private(set) var session: SessionInfo
    private let target: ThreadTarget

    @Published private(set) var transcript = ChatTranscript()
    @Published private(set) var timelineSegments: [TranscriptSegment] = []
    @Published private(set) var timelineMarkers: [MinimapMarker] = []
    /// Increments each time a fresh snapshot finishes loading so `ChatView`
    /// resets its tail window and settles cleanly to the bottom.
    @Published private(set) var snapshotGeneration: Int = 0
    @Published private(set) var phase: ChatConnectionPhase = .idle
    @Published private(set) var threadID: UInt64?
    @Published private(set) var title: String
    let draftState = ChatDraftState()
    var draft: String {
        get { draftState.text }
        set { draftState.text = newValue }
    }
    @Published private(set) var staged: [StagedAttachment] = []
    @Published private(set) var isPreparingAttachments = false
    @Published private(set) var banner: ChatBanner?
    @Published private(set) var providers: [WireProviderInfo]?
    @Published private(set) var providersLoading = false
    @Published private(set) var providersError: String?
    @Published private(set) var statusInFlight = false

    private var socket: URLSessionWebSocketTask?
    private var receiveTask: Task<Void, Never>?
    private var heartbeatTask: Task<Void, Never>?
    private var reconnectTask: Task<Void, Never>?
    private var bannerTask: Task<Void, Never>?
    private var generation = 0
    private var isActive = false
    private var reconnectAttempt = 0

    init(remote: Remote, workspace: Workspace, session: SessionInfo, target: ThreadTarget) {
        self.remote = remote
        self.workspace = workspace
        self.session = session
        self.target = target
        switch target {
        case .attach(let thread):
            threadID = thread.id
            title = thread.title
            transcript.threadID = thread.id
            transcript.options = WireSessionOptions(thread.options)
            transcript.permission = thread.permission
            transcript.approvalMode = thread.approval
        case .create(let options, let permission, let approval):
            threadID = nil
            title = session.main_thread_id == nil ? session.title : "New thread"
            transcript.options = WireSessionOptions(options)
            transcript.permission = permission
            transcript.approvalMode = approval
        }
    }

    var unsentDraft: ChatDraft? {
        guard !draft.isEmpty || !staged.isEmpty else { return nil }
        return ChatDraft(text: draft, attachments: staged)
    }

    func restoreDraft(_ saved: ChatDraft) {
        draft = saved.text
        staged = saved.attachments
    }

    // MARK: Derived UI state

    var isConnected: Bool { phase.isConnected }
    var isActiveTurn: Bool { transcript.active }

    var canSend: Bool {
        guard phase.isConnected, !isPreparingAttachments else { return false }
        let hasText = !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return hasText || !staged.isEmpty
    }

    var canCancel: Bool { phase.isConnected && transcript.active && !transcript.cancelling }
    var canRetry: Bool { phase.isConnected && transcript.retryable }
    var canUseThreadTools: Bool { phase.isConnected && threadID != nil }
    var canRequestStatus: Bool { canUseThreadTools && !statusInFlight }

    var subtitle: String {
        let base = transcript.modelLabel
        if let status = phase.statusText { return "\(base) · \(status)" }
        return base
    }

    var modelDetail: WireModelDetails? {
        transcript.modelDetails(in: providers)
    }

    var catalogModelLabel: String {
        let provider = transcript.options.provider
        let model = transcript.options.model
        if provider.isEmpty && model.isEmpty { return "Celeste" }
        if provider.isEmpty { return model }
        if model.isEmpty { return provider }
        return "\(provider) · \(model)"
    }

    // MARK: Lifecycle

    func activate() {
        if isActive {
            if !phase.isConnected && !phase.isBusy { connect() }
            return
        }
        isActive = true
        connect()
    }

    func deactivate() {
        isActive = false
        reconnectTask?.cancel()
        reconnectTask = nil
        bannerTask?.cancel()
        bannerTask = nil
        tearDownSocket()
        generation += 1
        phase = .idle
    }

    func manualReconnect() {
        reconnectAttempt = 0
        if isActive {
            connect()
        } else {
            activate()
        }
    }

    // MARK: Connection

    private var openPayload: ChatOpen {
        if let threadID { return .attach(id: threadID) }
        switch target {
        case .attach(let thread):
            return .attach(id: thread.id)
        case .create(let options, let permission, let approval):
            return .create(
                sessionID: session.id,
                options: WireSessionOptions(options),
                permission: permission,
                approval: approval)
        }
    }

    private func connect() {
        guard isActive else { return }
        reconnectTask?.cancel()
        reconnectTask = nil
        tearDownSocket()
        generation += 1
        let gen = generation
        if !phase.isReconnecting { phase = .connecting }
        let task = remote.socket("/v3/live")
        socket = task
        task.resume()
        receiveTask = Task { [weak self] in
            await self?.runSession(task: task, generation: gen)
        }
    }

    private func tearDownSocket() {
        heartbeatTask?.cancel()
        heartbeatTask = nil
        receiveTask?.cancel()
        receiveTask = nil
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
    }

    private func failSession(_ message: String) {
        tearDownSocket()
        phase = .failed(message)
        showError(message)
    }

    private func handleDisconnect(error: Error?, generation gen: Int) {
        guard gen == generation else { return }
        if let chat = error as? ChatError, chat.isServerRefusal {
            failSession(chat.errorDescription ?? "The server refused the thread.")
            return
        }
        guard isActive else {
            tearDownSocket()
            phase = .idle
            return
        }
        // Reattaching is safe to retry. Replaying Create after a missed
        // acknowledgement can create an unlimited number of duplicate threads.
        guard threadID != nil else {
            failSession("Lost connection while creating the thread. Check the session before trying again.")
            return
        }
        tearDownSocket()
        scheduleReconnect()
    }

    private func scheduleReconnect() {
        guard isActive else {
            phase = .idle
            return
        }
        reconnectTask?.cancel()
        generation += 1
        let gen = generation
        reconnectAttempt += 1
        let attempt = reconnectAttempt
        let delay = min(8.0, 0.4 * pow(2.0, Double(attempt - 1)))
        phase = .reconnecting(attempt: attempt)
        reconnectTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
            guard !Task.isCancelled, let self else { return }
            guard self.isActive, self.generation == gen else { return }
            self.connect()
        }
    }

    private enum SnapshotLoadResult: Sendable {
        case loaded(
            threadID: UInt64,
            transcript: ChatTranscript,
            segments: [TranscriptSegment],
            markers: [MinimapMarker],
            assembler: ChatFrameAssembler
        )
        case refused(String)
    }

    private nonisolated static func nextRecord(
        _ task: URLSessionWebSocketTask,
        _ assembler: inout ChatFrameAssembler
    ) async throws -> Data {
        while true {
            let message = try await task.receive()
            if let record = try assembler.ingest(message) { return record }
        }
    }

    /// Receives and decodes the entire initial snapshot, folds `ChatTranscript`,
    /// and projects `ChatTimeline` + tail Markdown completely off `@MainActor`
    /// so large threads never hitch navigation transitions or scrolling.
    private nonisolated static func fetchInitialSnapshot(
        task: URLSessionWebSocketTask,
        openText: String,
        isDark: Bool
    ) async throws -> SnapshotLoadResult {
        try await task.send(.string(openText))

        var assembler = ChatFrameAssembler()
        let decoder = JSONDecoder()

        let startRecord = try await nextRecord(task, &assembler)
        let start: WireSnapshotStart
        switch try decoder.decode(WireSnapshot.self, from: startRecord) {
        case .start(let value):
            start = value
        case .error(let message):
            return .refused(message)
        case .end:
            throw ChatError.protocolError("Snapshot ended before it started.")
        }

        var items: [WireServerItem] = []
        items.reserveCapacity(min(max(0, start.count), 10_000))
        if start.count > 0 {
            for _ in 0..<start.count {
                try Task.checkCancellation()
                let data = try await nextRecord(task, &assembler)
                items.append(try decoder.decode(WireServerItem.self, from: data))
            }
        }
        let endRecord = try await nextRecord(task, &assembler)
        guard case .end = try decoder.decode(WireSnapshot.self, from: endRecord) else {
            throw ChatError.protocolError("Snapshot did not end cleanly.")
        }
        try Task.checkCancellation()

        var built = ChatTranscript()
        built.loadSnapshot(start: start, items: items)
        let segments = ChatTimeline.build(from: built.entries)
        let markers = ChatTimeline.minimapMarkers(for: segments)
        ChatInlineMarkdown.prewarm(segments: Array(segments.suffix(25)), isDark: isDark)
        return .loaded(
            threadID: start.id,
            transcript: built,
            segments: segments,
            markers: markers,
            assembler: assembler
        )
    }

    /// Receives and decodes the next live server event off `@MainActor`.
    private nonisolated static func receiveNextEvent(
        task: URLSessionWebSocketTask,
        assembler: ChatFrameAssembler
    ) async throws -> (WireServerEvent?, ChatFrameAssembler) {
        var nextAssembler = assembler
        let data = try await nextRecord(task, &nextAssembler)
        let decoder = JSONDecoder()
        let event = try? decoder.decode(WireServerEvent.self, from: data)
        return (event, nextAssembler)
    }

    private func runSession(task: URLSessionWebSocketTask, generation gen: Int) async {
        do {
            let openText = try ChatWire.encode(openPayload)
            #if canImport(UIKit)
            let isDark = UITraitCollection.current.userInterfaceStyle != .light
            #else
            let isDark = true
            #endif
            let snapshotTask = Task.detached(priority: .userInitiated) {
                try await Self.fetchInitialSnapshot(task: task, openText: openText, isDark: isDark)
            }
            let result = try await withTaskCancellationHandler {
                try await snapshotTask.value
            } onCancel: {
                snapshotTask.cancel()
            }

            guard gen == generation, !Task.isCancelled else { return }

            var assembler: ChatFrameAssembler
            switch result {
            case .refused(let message):
                failSession(message)
                return
            case .loaded(let id, let builtTranscript, let segments, let markers, let nextAssembler):
                threadID = id
                transcript = builtTranscript
                timelineSegments = segments
                timelineMarkers = markers
                snapshotGeneration &+= 1
                phase = .live
                reconnectAttempt = 0
                if let banner, banner.kind == .connection || banner.kind == .error {
                    self.banner = nil
                }
                assembler = nextAssembler
            }

            startHeartbeat(task: task, generation: gen)

            while !Task.isCancelled {
                let currentAssembler = assembler
                let receiveEventTask = Task.detached(priority: .userInitiated) {
                    try await Self.receiveNextEvent(task: task, assembler: currentAssembler)
                }
                let (decodedEvent, nextAssembler) = try await withTaskCancellationHandler {
                    try await receiveEventTask.value
                } onCancel: {
                    receiveEventTask.cancel()
                }
                assembler = nextAssembler
                guard let event = decodedEvent else {
                    // A single event this build doesn't understand should not
                    // tear down the stream; the snapshot on reconnect is
                    // authoritative anyway.
                    continue
                }
                guard gen == generation, !Task.isCancelled else { return }
                if case .sessionUpdated(let updated) = event, updated.id == session.id {
                    session = SessionInfo(id: updated.id, workspace_id: updated.workspace_id,
                                          main_thread_id: updated.main_thread_id, title: updated.title)
                }
                let previousEntriesRev = transcript.entriesRevision
                let effects = transcript.apply(event)
                if transcript.entriesRevision != previousEntriesRev {
                    let segments = ChatTimeline.build(from: transcript.entries)
                    timelineSegments = segments
                    timelineMarkers = ChatTimeline.minimapMarkers(for: segments)
                }
                if let newTitle = effects.title, !newTitle.isEmpty {
                    title = newTitle
                }
                if effects.serverShutdown {
                    handleDisconnect(error: nil, generation: gen)
                    return
                }
            }
        } catch {
            guard gen == generation, !Task.isCancelled else { return }
            handleDisconnect(error: error, generation: gen)
        }
    }

    private func startHeartbeat(task: URLSessionWebSocketTask, generation gen: Int) {
        heartbeatTask?.cancel()
        heartbeatTask = Task { [weak self, weak task] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 20_000_000_000)
                guard !Task.isCancelled, let self, let task, self.generation == gen else { return }
                do {
                    try await self.ping(task)
                } catch {
                    guard !Task.isCancelled, self.generation == gen else { return }
                    self.handleDisconnect(error: error, generation: gen)
                    return
                }
            }
        }
    }

    private func ping(_ task: URLSessionWebSocketTask) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            task.sendPing { error in
                if let error {
                    continuation.resume(throwing: error)
                } else {
                    continuation.resume()
                }
            }
        }
    }

    // MARK: Sending commands

    private func sendCommand(_ command: ChatClientCommand) async throws {
        guard let socket, phase.isConnected else { throw ChatError.offline }
        let text = try ChatWire.encode(command)
        try await socket.send(.string(text))
    }

    /// Sends the composer contents. While a turn is running, `Say` queues the
    /// message on the server; `interject` steers the running turn instead.
    func send(interject: Bool = false) async {
        guard !isPreparingAttachments else {
            showInfo("Still preparing attachments…")
            return
        }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let attachments = staged.map(\.attachment)
        let message = ChatUserMessage(text: text.isEmpty ? nil : text, attachments: attachments)
        guard !message.isEmpty else { return }
        guard phase.isConnected else {
            showError("Still connecting to Celeste…")
            return
        }
        let sentDraft = draft
        let sentIDs = Set(staged.map(\.id))
        do {
            try await sendCommand(interject ? .interject(message) : .say(message))
            if draft == sentDraft { draft = "" }
            staged.removeAll { sentIDs.contains($0.id) }
        } catch {
            showError("Couldn't send: \(ChatError.describe(error))")
        }
    }

    func cancel() {
        guard phase.isConnected, transcript.active, !transcript.cancelling else { return }
        transcript.cancelling = true
        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.sendCommand(.cancel(scope: "turn"))
            } catch {
                self.transcript.cancelling = false
                self.showError("Couldn't stop: \(ChatError.describe(error))")
            }
        }
    }

    func decide(id: UInt64, allow: Bool) {
        guard phase.isConnected else {
            showError("Not connected to Celeste. Try again in a moment.")
            return
        }
        transcript.setApprovalDeciding(id: id, allow: allow)
        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.sendCommand(.decide(id: id, allow: allow))
            } catch {
                self.transcript.clearApprovalDeciding(id: id)
                self.showError("Couldn't send your decision: \(ChatError.describe(error))")
            }
        }
    }

    func retry() {
        guard phase.isConnected else {
            showError("Still connecting to Celeste…")
            return
        }
        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.sendCommand(.retry)
            } catch {
                self.showError("Couldn't retry: \(ChatError.describe(error))")
            }
        }
    }

    func compact(instructions: String) {
        guard phase.isConnected else {
            showError("Still connecting to Celeste…")
            return
        }
        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.sendCommand(.compact(instructions: instructions))
            } catch {
                self.showError("Couldn't compact: \(ChatError.describe(error))")
            }
        }
    }

    func dropQueued(id: UInt64) {
        guard phase.isConnected else {
            showError("Still connecting to Celeste…")
            return
        }
        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.sendCommand(.dropQueued(id: id))
            } catch {
                self.showError("Couldn't remove queued message: \(ChatError.describe(error))")
            }
        }
    }

    // MARK: Thread policy and extras

    func updateTitle(from thread: ThreadInfo) {
        if thread.id == threadID { title = thread.title }
    }

    func changeModel(_ config: ModelConfig) async throws {
        guard canUseThreadTools else { throw ChatError.offline }
        let _: LibraryIgnoredResponse = try await remote.post(
            "/v3/models/validate", ["provider": config.provider, "model": config.model])
        let settings = ChatSettingsChange(
            model: "\(config.provider):\(config.model)",
            reasoning: config.reasoning.flatMap(ReasoningLevel.init(wireString:)))
        // The configured event is authoritative. During a turn it can arrive later.
        try await sendCommand(.configure(settings))
        if isActiveTurn { showInfo("Model change queued for the next turn.") }
    }

    func changeWorker(_ config: ModelConfig?) async throws {
        guard let id = threadID, canUseThreadTools else { throw ChatError.offline }
        let updated: WireThreadInfo = try await remote.request(
            "PUT", "/v3/threads/\(id)/worker", ["worker": config])
        transcript.applyThreadUpdate(updated)
    }

    func stopWorker(_ name: String) async throws {
        guard let id = threadID, canUseThreadTools else { throw ChatError.offline }
        let _: LibraryIgnoredResponse = try await remote.post("/v3/threads/\(id)/workers/stop", name)
    }

    func setPermission(_ value: String) {
        guard let id = threadID, value != transcript.permission else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                let updated: WireThreadInfo = try await self.remote.request(
                    "PATCH", "/v3/threads/\(id)", ChatUpdateThread(permission: value, approval: nil))
                self.transcript.applyThreadUpdate(updated)
                if !updated.title.isEmpty { self.title = updated.title }
            } catch {
                self.showError("Couldn't change permission: \(ChatError.describe(error))")
            }
        }
    }

    func setApproval(_ value: String) {
        guard let id = threadID, value != transcript.approvalMode else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                let updated: WireThreadInfo = try await self.remote.request(
                    "PATCH", "/v3/threads/\(id)", ChatUpdateThread(permission: nil, approval: value))
                self.transcript.applyThreadUpdate(updated)
                if !updated.title.isEmpty { self.title = updated.title }
            } catch {
                self.showError("Couldn't change approval mode: \(ChatError.describe(error))")
            }
        }
    }

    func requestStatus() {
        guard let id = threadID, !statusInFlight else { return }
        guard phase.isConnected else {
            showError("Still connecting to Celeste…")
            return
        }
        statusInFlight = true
        Task { [weak self] in
            guard let self else { return }
            defer { self.statusInFlight = false }
            do {
                let _: WireStatusReport = try await self.remote.post(
                    "/v3/threads/\(id)/status", ChatEmptyBody())
            } catch {
                self.showError("Status report failed: \(ChatError.describe(error))")
            }
        }
    }

    func loadProvidersIfNeeded() async {
        if providers != nil || providersLoading { return }
        providersLoading = true
        providersError = nil
        defer { providersLoading = false }
        do {
            let list: [WireProviderInfo] = try await remote.get("/v3/providers")
            providers = list
        } catch {
            providersError = ChatError.describe(error)
        }
    }

    func copyTranscript() {
        let text = transcript.plainText(title: title)
        guard !text.isEmpty else {
            showInfo("Nothing to copy yet.")
            return
        }
        ChatPasteboard.copy(text)
        showInfo("Conversation copied.")
    }

    // MARK: Attachments

    func beginPreparingAttachments() {
        isPreparingAttachments = true
    }

    func endPreparingAttachments() {
        isPreparingAttachments = false
    }

    func addImageData(_ data: Data, name: String? = nil) {
        guard let attachment = ImagePrep.prepare(data: data, name: name) else {
            showError("That image couldn't be prepared for sending.")
            return
        }
        appendStaged(attachment)
    }

    func addFileURLs(_ urls: [URL]) async {
        guard !urls.isEmpty else { return }
        isPreparingAttachments = true
        defer { isPreparingAttachments = false }
        for url in urls {
            do {
                let attachment = try await Task.detached(priority: .userInitiated) {
                    try AttachmentLoader.load(url: url)
                }.value
                appendStaged(attachment)
            } catch {
                showError(ChatError.describe(error))
            }
        }
    }

    private func appendStaged(_ attachment: ChatAttachment) {
        guard staged.count < ChatLimits.maxAttachments else {
            showError("You can attach up to \(ChatLimits.maxAttachments) files to one message.")
            return
        }
        let current = staged.reduce(0) { $0 + $1.attachment.byteCount }
        guard current + attachment.byteCount <= ChatLimits.maxInputBytes else {
            showError("Attachments can total at most 8 MB per message.")
            return
        }
        staged.append(StagedAttachment(attachment: attachment))
    }

    func removeStaged(_ id: UUID) {
        staged.removeAll { $0.id == id }
    }

    // MARK: Banners

    func showError(_ message: String) {
        bannerTask?.cancel()
        bannerTask = nil
        banner = .error(message)
    }

    func showInfo(_ message: String) {
        let next = ChatBanner.info(message)
        bannerTask?.cancel()
        banner = next
        bannerTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 2_800_000_000)
            guard !Task.isCancelled, let self, self.banner?.id == next.id else { return }
            self.banner = nil
        }
    }

    func dismissBanner() {
        bannerTask?.cancel()
        bannerTask = nil
        banner = nil
    }
}
