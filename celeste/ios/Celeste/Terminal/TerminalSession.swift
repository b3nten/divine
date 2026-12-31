import Combine
import Foundation

enum TerminalPhase: Equatable {
    case idle
    case connecting
    case live
    case exited(TerminalExit)
    case failed(String)
    case ended(String)

    var isLive: Bool { self == .live }
    var isBusy: Bool { self == .connecting }
}

/// Owns one remote shell: the WebSocket, ordered input queue, PTY resizing,
/// heartbeat and the emulator. UI state is main-actor isolated; teardown
/// cancels every task and closes the socket so the server hangs up the shell.
@MainActor
final class TerminalSession: ObservableObject {
    let remote: Remote
    let workspace: Workspace

    @Published private(set) var phase: TerminalPhase = .idle
    @Published private(set) var shell: String?
    @Published private(set) var cwd: String?
    @Published private(set) var title: String = ""
    @Published var stickyControl = false
    @Published var stickyOption = false

    /// Updated on the main actor; the UIKit surface subscribes directly so
    /// output chunks do not invalidate the SwiftUI view hierarchy.
    let displayChanged = PassthroughSubject<Void, Never>()
    let scrollToBottomRequests = PassthroughSubject<Void, Never>()
    let focusKeyboardRequests = PassthroughSubject<Void, Never>()
    let dismissKeyboardRequests = PassthroughSubject<Void, Never>()

    private(set) var emulator: TerminalEmulator
    private(set) var cols: Int
    private(set) var rows: Int

    private struct Outgoing {
        let text: String
        let inputBytes: Int
    }

    private var socket: URLSessionWebSocketTask?
    private var receiveTask: Task<Void, Never>?
    private var sendTask: Task<Void, Never>?
    private var heartbeatTask: Task<Void, Never>?
    private var resizeTask: Task<Void, Never>?
    private var generation = 0
    private var isActive = false
    private var outbox: [Outgoing] = []
    private var queuedInputBytes = 0
    private var lastSentSize: (cols: Int, rows: Int)?

    private let maxQueuedInputBytes = 512 * 1024
    private let heartbeatInterval: UInt64 = 20_000_000_000
    private let resizeDelay: UInt64 = 60_000_000

    init(remote: Remote, workspace: Workspace, cols: Int = 80, rows: Int = 24) {
        self.remote = remote
        self.workspace = workspace
        let size = TerminalSize(cols: cols, rows: rows)
        self.cols = size.cols
        self.rows = size.rows
        emulator = TerminalEmulator(cols: size.cols, rows: size.rows)
    }

    deinit {
        receiveTask?.cancel()
        sendTask?.cancel()
        heartbeatTask?.cancel()
        resizeTask?.cancel()
        socket?.cancel(with: .goingAway, reason: nil)
    }

    // MARK: Derived state

    var size: TerminalSize { TerminalSize(cols: cols, rows: rows) }

    var subtitle: String {
        if !title.isEmpty { return title }
        guard let shell, !shell.isEmpty else { return workspace.name }
        let name = (shell as NSString).lastPathComponent
        guard let cwd, !cwd.isEmpty else { return name }
        return "\(name) · \(Self.shortDirectory(cwd))"
    }

    func screenText() -> String { emulator.screenText() }

    // MARK: Lifecycle

    func activate() {
        isActive = true
        guard phase == .idle else { return }
        connect()
    }

    func deactivate() {
        isActive = false
        generation += 1
        phase = .idle
        shell = nil
        cwd = nil
        title = ""
        clearStickyModifiers()
        dismissKeyboardRequests.send()
        teardownSocket()
    }

    /// Called when Celeste leaves the foreground. A host shell should not stay
    /// alive behind a suspended app, so close it and let the server reap it.
    func handleBackground() {
        guard isActive else { return }
        switch phase {
        case .connecting, .live:
            generation += 1
            phase = .ended("Session closed when Celeste went to the background.")
            clearStickyModifiers()
            teardownSocket()
            dismissKeyboardRequests.send()
        default:
            break
        }
    }

    func reconnect() {
        guard isActive else { return }
        connect()
    }

    private func connect() {
        guard isActive else { return }
        generation += 1
        let gen = generation
        teardownSocket()
        clearStickyModifiers()
        emulator = TerminalEmulator(cols: cols, rows: rows)
        shell = nil
        cwd = nil
        title = ""
        lastSentSize = nil
        phase = .connecting

        let task = remote.socket(TerminalWire.path(workspaceID: workspace.id, size: size))
        socket = task
        task.resume()
        displayChanged.send()

        receiveTask = Task { [weak self] in
            await self?.receiveLoop(task: task, generation: gen)
        }
    }

    private func teardownSocket() {
        resizeTask?.cancel()
        resizeTask = nil
        heartbeatTask?.cancel()
        heartbeatTask = nil
        receiveTask?.cancel()
        receiveTask = nil
        sendTask?.cancel()
        sendTask = nil
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
        outbox.removeAll(keepingCapacity: true)
        queuedInputBytes = 0
        lastSentSize = nil
    }

    // MARK: Receive path

    private func receiveLoop(task: URLSessionWebSocketTask, generation gen: Int) async {
        do {
            while !Task.isCancelled {
                let message = try await task.receive()
                guard gen == generation, !Task.isCancelled else { return }
                let text: String
                switch message {
                case .string(let value):
                    text = value
                case .data(let value):
                    text = String(decoding: value, as: UTF8.self)
                @unknown default:
                    continue
                }

                let decoded: TerminalServerMessage
                do {
                    decoded = try TerminalWire.decode(text)
                } catch {
                    finish(
                        .failed("Unexpected reply from your Mac. Check that the app and Celeste are up to date."),
                        generation: gen)
                    return
                }
                guard handle(decoded, task: task, generation: gen) else { return }
            }
        } catch {
            guard gen == generation, !Task.isCancelled else { return }
            if phase == .live || phase == .connecting {
                finish(.ended(Self.connectionMessage(for: error)), generation: gen)
            }
        }
    }

    private func handle(
        _ message: TerminalServerMessage,
        task: URLSessionWebSocketTask,
        generation gen: Int
    ) -> Bool {
        guard gen == generation else { return false }
        switch message {
        case .ready(let ready):
            guard phase == .connecting else { return true }
            shell = ready.shell
            cwd = ready.cwd
            lastSentSize = (cols: ready.cols, rows: ready.rows)
            phase = .live
            startHeartbeat(task: task, generation: gen)
            if ready.cols != cols || ready.rows != rows {
                scheduleResize(immediate: true)
            }
            focusKeyboardRequests.send()
            return true

        case .output(let data):
            guard phase == .live else { return true }
            let previousTitle = emulator.title
            let previousDirectory = emulator.workingDirectory
            emulator.feed(data)
            if emulator.title != previousTitle, emulator.title != title {
                title = emulator.title
            }
            if emulator.workingDirectory != previousDirectory,
               let directory = emulator.workingDirectory {
                cwd = directory
            }
            let replies = emulator.takeResponses()
            if !replies.isEmpty { enqueueInput(replies) }
            displayChanged.send()
            return true

        case .exit(let exit):
            finish(.exited(exit), generation: gen)
            return false

        case .error(let message):
            finish(.failed(message), generation: gen)
            return false
        }
    }

    private func finish(_ newPhase: TerminalPhase, generation gen: Int) {
        guard gen == generation else { return }
        phase = newPhase
        clearStickyModifiers()
        dismissKeyboardRequests.send()
        teardownSocket()
        displayChanged.send()
    }

    private func startHeartbeat(task: URLSessionWebSocketTask, generation gen: Int) {
        heartbeatTask?.cancel()
        heartbeatTask = Task { [weak self, weak task] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: self?.heartbeatInterval ?? 20_000_000_000)
                guard !Task.isCancelled, let self, let task,
                      self.generation == gen, self.phase == .live
                else { return }
                do {
                    try await self.ping(task)
                } catch {
                    guard !Task.isCancelled, self.generation == gen else { return }
                    self.finish(
                        .ended("The connection to your Mac stopped responding."),
                        generation: gen)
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

    private func handleConnectionLoss(_ error: Error, generation gen: Int) {
        guard gen == generation, phase == .live || phase == .connecting else { return }
        finish(.ended(Self.connectionMessage(for: error)), generation: gen)
    }

    // MARK: Sending path

    private func enqueueInput(_ data: Data) {
        guard phase == .live, socket != nil, !data.isEmpty else { return }
        let chunks = TerminalWire.inputChunks(for: data)
        guard queuedInputBytes + data.count <= maxQueuedInputBytes else { return }
        for chunk in chunks {
            enqueue(.input(chunk), inputBytes: chunk.count)
        }
    }

    private func enqueue(_ message: TerminalClientMessage, inputBytes: Int = 0) {
        guard phase == .live, socket != nil else { return }
        guard let text = try? TerminalWire.encode(message) else { return }
        outbox.append(Outgoing(text: text, inputBytes: inputBytes))
        pumpOutbox()
    }

    private func pumpOutbox() {
        guard sendTask == nil, let socket, !outbox.isEmpty else { return }
        let gen = generation
        sendTask = Task { [weak self] in
            await self?.runSendLoop(socket: socket, generation: gen)
        }
    }

    private func runSendLoop(socket: URLSessionWebSocketTask, generation gen: Int) async {
        while !Task.isCancelled {
            guard gen == generation, self.socket === socket, !outbox.isEmpty else { break }
            let item = outbox.removeFirst()
            queuedInputBytes = max(0, queuedInputBytes - item.inputBytes)
            do {
                try await socket.send(.string(item.text))
            } catch {
                guard gen == generation, !Task.isCancelled else { break }
                handleConnectionLoss(error, generation: gen)
                break
            }
            // A little pacing keeps a large paste from overrunning the
            // server's bounded PTY input backlog while the shell drains it.
            if outbox.count > 2 {
                try? await Task.sleep(nanoseconds: 4_000_000)
            }
        }
        if gen == generation {
            sendTask = nil
            pumpOutbox()
        }
    }

    // MARK: Resize

    func updateSize(cols newCols: Int, rows newRows: Int) {
        let size = TerminalSize(cols: newCols, rows: newRows)
        guard size.cols != cols || size.rows != rows else { return }
        cols = size.cols
        rows = size.rows
        if emulator.cols != cols || emulator.rows != rows {
            emulator.resize(cols: cols, rows: rows)
            displayChanged.send()
        }
        if phase == .live { scheduleResize() }
    }

    private func scheduleResize(immediate: Bool = false) {
        resizeTask?.cancel()
        resizeTask = nil
        if immediate {
            sendResizeIfNeeded()
            return
        }
        resizeTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: self?.resizeDelay ?? 60_000_000)
            guard !Task.isCancelled else { return }
            self?.sendResizeIfNeeded()
        }
    }

    private func sendResizeIfNeeded() {
        guard phase == .live, socket != nil else { return }
        if let last = lastSentSize, last.cols == cols, last.rows == rows { return }
        lastSentSize = (cols: cols, rows: rows)
        enqueue(.resize(cols: cols, rows: rows))
    }

    // MARK: Input

    private var stickyModifiers: TerminalModifiers {
        var modifiers: TerminalModifiers = []
        if stickyControl { modifiers.insert(.control) }
        if stickyOption { modifiers.insert(.option) }
        return modifiers
    }

    func toggleStickyControl() {
        guard phase == .live else { return }
        stickyControl.toggle()
    }

    func toggleStickyOption() {
        guard phase == .live else { return }
        stickyOption.toggle()
    }

    func clearStickyModifiers() {
        if stickyControl { stickyControl = false }
        if stickyOption { stickyOption = false }
    }

    /// Text typed on the software keyboard (or inserted by the system).
    func sendText(_ text: String) {
        guard phase == .live, !text.isEmpty else { return }
        let modifiers = stickyModifiers
        clearStickyModifiers()
        enqueueInput(TerminalInput.text(text, modifiers: modifiers))
    }

    /// A key-bar tap: Escape, Tab, arrows and so on, with sticky modifiers.
    func pressKey(_ key: TerminalKey) {
        guard phase == .live else { return }
        let modifiers = stickyModifiers
        clearStickyModifiers()
        enqueueInput(
            TerminalInput.key(
                key,
                modifiers: modifiers,
                applicationCursor: emulator.applicationCursorKeys))
    }

    /// A hardware key with its own modifiers, merged with any sticky ones.
    func sendHardwareText(_ text: String, modifiers: TerminalModifiers = []) {
        guard phase == .live, !text.isEmpty else { return }
        var combined = modifiers
        combined.formUnion(stickyModifiers)
        clearStickyModifiers()
        enqueueInput(TerminalInput.text(text, modifiers: combined))
    }

    func sendHardwareKey(_ key: TerminalKey, modifiers: TerminalModifiers = []) {
        guard phase == .live else { return }
        var combined = modifiers
        combined.formUnion(stickyModifiers)
        clearStickyModifiers()
        enqueueInput(
            TerminalInput.key(
                key,
                modifiers: combined,
                applicationCursor: emulator.applicationCursorKeys))
    }

    /// The dedicated ^C key on the accessory bar.
    func sendInterrupt() {
        guard phase == .live else { return }
        clearStickyModifiers()
        enqueueInput(Data([0x03]))
    }

    /// Clipboard text, bounded and wrapped for bracketed paste when enabled.
    func paste(_ text: String) {
        guard phase == .live, !text.isEmpty else { return }
        let bounded = TerminalInput.boundedPasteText(text)
        let data = TerminalInput.paste(bounded, bracketed: emulator.bracketedPasteMode)
        enqueueInput(data)
    }

    // MARK: UI requests

    func requestScrollToBottom() { scrollToBottomRequests.send() }
    func requestKeyboardFocus() { focusKeyboardRequests.send() }
    func requestDismissKeyboard() { dismissKeyboardRequests.send() }

    // MARK: Helpers

    private static func shortDirectory(_ path: String) -> String {
        let parts = path.split(separator: "/").map(String.init)
        guard parts.count > 2 else { return path }
        return "…/" + parts.suffix(2).joined(separator: "/")
    }

    private static func connectionMessage(for error: Error) -> String {
        if let urlError = error as? URLError {
            switch urlError.code {
            case .notConnectedToInternet:
                return "No connection to your Mac. Check Tailscale and try again."
            case .cannotConnectToHost, .cannotFindHost, .dnsLookupFailed:
                return "Couldn't reach your Mac. Make sure celeste remote up is running."
            case .badServerResponse, .userAuthenticationRequired:
                return "Your Mac refused the connection. Run celeste remote up and pair again."
            case .timedOut:
                return "Your Mac didn't respond in time."
            case .networkConnectionLost:
                return "The connection to your Mac was interrupted."
            case .secureConnectionFailed, .serverCertificateHasBadDate,
                 .serverCertificateHasUnknownRoot, .serverCertificateNotYetValid,
                 .serverCertificateUntrusted:
                return "Couldn't establish a trusted connection to your Mac."
            default:
                return "The connection to your Mac was interrupted."
            }
        }
        return "The connection to your Mac was interrupted."
    }
}
