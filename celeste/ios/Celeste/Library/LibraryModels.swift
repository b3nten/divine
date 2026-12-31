import SwiftUI

// MARK: - Navigation

/// Every screen the library can push onto its own navigation stack.
enum LibraryRoute: Hashable {
    case workspace(Workspace)
    case registerWorkspace
    case files(Workspace)
    case git(Workspace)
    case terminal(Workspace)
    case session(Workspace, SessionInfo)
}

@MainActor
final class LibraryRouter: ObservableObject {
    @Published var path: [LibraryRoute] = []
    /// Bumped whenever the stack shrinks so screens underneath can refresh
    /// their data (a chat may have renamed, forked or promoted something).
    @Published private(set) var returnTick = 0

    func push(_ route: LibraryRoute) {
        path.append(route)
    }

    func pop() {
        guard !path.isEmpty else { return }
        path.removeLast()
    }

    func replaceTop(with route: LibraryRoute) {
        if path.isEmpty {
            path.append(route)
        } else {
            path[path.count - 1] = route
        }
    }

    func popToRoot() {
        path.removeAll()
    }

    func noteReturn() {
        returnTick &+= 1
    }
}

enum LibraryHostStatus {
    case connecting
    case connected
    case unreachable
}

// MARK: - Library (workspaces)

@MainActor
final class LibraryModel: ObservableObject {
    let remote: Remote
    let host: String

    @Published private(set) var workspaces: [Workspace] = []
    @Published private(set) var isLoading = false
    @Published private(set) var hasLoaded = false
    @Published private(set) var errorMessage: String?
    @Published private(set) var status: LibraryHostStatus = .connecting
    @Published var query = ""

    private var generation = 0

    init(remote: Remote, host: String) {
        self.remote = remote
        self.host = host
    }

    var visibleWorkspaces: [Workspace] {
        let needle = LibrarySupport.trimmed(query)
        guard !needle.isEmpty else { return workspaces }
        return workspaces.filter { workspace in
            workspace.name.localizedCaseInsensitiveContains(needle)
                || (workspace.directory?.localizedCaseInsensitiveContains(needle) ?? false)
                || String(workspace.id) == needle
        }
    }

    func loadIfNeeded() async {
        guard !hasLoaded else { return }
        await refresh()
    }

    func refresh() async {
        generation += 1
        let current = generation
        isLoading = true
        do {
            let list: [Workspace] = try await remote.get(LibraryAPI.workspaces)
            guard current == generation else { return }
            workspaces = list.sorted { lhs, rhs in
                let order = lhs.name.localizedCaseInsensitiveCompare(rhs.name)
                return order == .orderedSame ? lhs.id < rhs.id : order == .orderedAscending
            }
            errorMessage = nil
            hasLoaded = true
            status = .connected
        } catch {
            if current == generation, !LibraryErrorText.isCancellation(error) {
                errorMessage = LibraryErrorText.describe(error)
                status = .unreachable
            }
        }
        if current == generation { isLoading = false }
    }

    func dismissError() {
        errorMessage = nil
    }
}

// MARK: - Register workspace

@MainActor
final class LibraryRegisterModel: ObservableObject {
    let remote: Remote

    @Published var path = ""
    @Published private(set) var isSubmitting = false
    @Published private(set) var errorMessage: String?

    private var generation = 0

    init(remote: Remote) {
        self.remote = remote
    }

    var trimmedPath: String { LibrarySupport.trimmed(path) }

    /// Client-side hint for obviously wrong input; the server still validates
    /// existence, type and canonicalisation.
    var validationMessage: String? {
        let value = trimmedPath
        guard !value.isEmpty else { return nil }
        if value.rangeOfCharacter(from: .newlines) != nil {
            return "Paths can't contain line breaks."
        }
        if !value.hasPrefix("/") {
            return "Enter an absolute path starting with /, like /Users/you/project."
        }
        return nil
    }

    var canSubmit: Bool {
        !trimmedPath.isEmpty && validationMessage == nil && !isSubmitting
    }

    func submit() async -> Workspace? {
        guard canSubmit else { return nil }
        generation += 1
        let current = generation
        isSubmitting = true
        defer { if current == generation { isSubmitting = false } }
        do {
            let workspace: Workspace = try await remote.post(
                LibraryAPI.workspaces,
                LibraryCreateWorkspaceBody(directory: trimmedPath)
            )
            guard current == generation else { return nil }
            errorMessage = nil
            return workspace
        } catch {
            guard current == generation, !LibraryErrorText.isCancellation(error) else { return nil }
            errorMessage = LibraryErrorText.describe(error)
            return nil
        }
    }

    func clearError() {
        if errorMessage != nil { errorMessage = nil }
    }
}

// MARK: - Workspace sessions

@MainActor
final class LibraryWorkspaceModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace

    @Published private(set) var sessions: [SessionInfo] = []
    @Published private(set) var isLoading = false
    @Published private(set) var hasLoaded = false
    @Published private(set) var errorMessage: String?
    /// True when the banner came from a refresh, so the UI can offer Retry.
    @Published private(set) var errorAllowsRetry = false
    @Published private(set) var notice: LibraryNotice?
    private var generation = 0

    init(remote: Remote, workspace: Workspace) {
        self.remote = remote
        self.workspace = workspace
    }

    var isBound: Bool { LibrarySupport.isBound(workspace) }

    func refresh() async {
        generation += 1
        let current = generation
        isLoading = true
        do {
            let list: [SessionInfo] = try await remote.get(LibraryAPI.sessions(workspace.id))
            guard current == generation else { return }
            sessions = list
            errorMessage = nil
            errorAllowsRetry = false
            hasLoaded = true
        } catch {
            if current == generation, !LibraryErrorText.isCancellation(error) {
                errorMessage = LibraryErrorText.describe(error)
                errorAllowsRetry = true
            }
        }
        if current == generation { isLoading = false }
    }

    func createSession() async -> SessionInfo? {
        do {
            let created: SessionInfo = try await remote.post(
                LibraryAPI.sessions(workspace.id),
                LibraryCreateSessionBody(title: "New session")
            )
            errorMessage = nil
            if !sessions.contains(where: { $0.id == created.id }) {
                sessions.insert(created, at: 0)
            }
            return created
        } catch {
            if !LibraryErrorText.isCancellation(error) {
                errorMessage = LibraryErrorText.describe(error)
                errorAllowsRetry = false
            }
            return nil
        }
    }

    func renameSession(_ session: SessionInfo, to title: String) async {
        do {
            let updated: SessionInfo = try await remote.request(
                "PUT", LibraryAPI.sessionTitle(session.id),
                LibrarySetTitleBody(title: LibrarySupport.trimmed(title)))
            if let index = sessions.firstIndex(where: { $0.id == updated.id }) {
                sessions[index] = updated
            }
        } catch {
            if !LibraryErrorText.isCancellation(error) {
                errorMessage = LibraryErrorText.describe(error)
                errorAllowsRetry = false
            }
        }
    }

    func deleteSession(_ session: SessionInfo) async -> Bool {
        do {
            let _: LibraryIgnoredResponse = try await remote.request(
                "DELETE",
                LibraryAPI.session(session.id),
                LibraryEmptyBody()
            )
            errorMessage = nil
            errorAllowsRetry = false
            sessions.removeAll { $0.id == session.id }
            showNotice("Deleted “\(session.title)”.")
            return true
        } catch {
            if !LibraryErrorText.isCancellation(error) {
                errorMessage = LibraryErrorText.describe(error)
                errorAllowsRetry = false
            }
            return false
        }
    }

    func showNotice(_ message: String) {
        withAnimation(.snappy(duration: 0.25)) {
            notice = LibraryNotice(message: message)
        }
    }

    func dismissNotice(id: UUID) {
        guard notice?.id == id else { return }
        withAnimation(.snappy(duration: 0.25)) {
            notice = nil
        }
    }

    func dismissError() {
        errorMessage = nil
        errorAllowsRetry = false
    }
}

// MARK: - Conversation and thread switching

@MainActor
final class LibrarySessionModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace
    @Published private(set) var session: SessionInfo
    @Published private(set) var threads: [ThreadInfo] = []
    @Published private(set) var chat: ChatStore?
    @Published private(set) var isLoading = false
    private var drafts: [UInt64: ChatDraft] = [:]
    @Published var showingThreads = false
    @Published var errorMessage: String?

    init(remote: Remote, workspace: Workspace, session: SessionInfo) {
        self.remote = remote
        self.workspace = workspace
        self.session = session
    }

    func open() async {
        guard chat == nil else { return }
        await perform {
            try await reload()
            if let main = try session.mainThread(in: threads) {
                select(.attach(main))
            } else {
                try await createThread()
            }
        }
    }

    func refresh() async {
        await perform { try await reload() }
    }

    private func reload() async throws {
        async let list: [ThreadInfo] = remote.get(LibraryAPI.threads(session.id))
        async let sessions: [SessionInfo] = remote.get(LibraryAPI.sessions(workspace.id))
        let (freshThreads, freshSessions) = try await (list, sessions)
        guard let fresh = freshSessions.first(where: { $0.id == session.id }) else {
            throw RemoteError.failure("This session no longer exists.")
        }
        session = fresh
        threads = freshThreads
    }

    func updateSession(_ updated: SessionInfo) {
        if updated.id == session.id { session = updated }
    }

    func select(_ target: ThreadTarget) {
        showingThreads = false
        if case .attach(let thread) = target, chat?.threadID == thread.id { return }
        if let chat, let id = chat.threadID {
            drafts[id] = chat.unsentDraft
        }
        let next = ChatStore(remote: remote, workspace: workspace, session: session, target: target)
        if let id = next.threadID, let draft = drafts.removeValue(forKey: id) {
            next.restoreDraft(draft)
        }
        chat = next
    }

    func newThread() async {
        await perform { try await createThread() }
    }

    private func createThread() async throws {
        let preferences: Preferences = try await remote.get(LibraryAPI.preferences)
        var providers: [WireProviderInfo] = []
        if preferences.model == nil {
            providers = try await remote.get(LibraryAPI.providers)
        }
        let target = try preferences.newThread(in: workspace, providers: providers)
        try Task.checkCancellation()
        select(target)
    }

    func rename(_ id: UInt64, to title: String) async {
        await perform {
            let updated: ThreadInfo = try await remote.request(
                "PUT", LibraryAPI.threadTitle(id),
                LibrarySetTitleBody(title: LibrarySupport.trimmed(title)))
            chat?.updateTitle(from: updated)
        }
    }

    func fork(_ id: UInt64) async {
        await perform {
            let fork: ThreadInfo = try await remote.post(LibraryAPI.threadFork(id), LibraryEmptyBody())
            select(.attach(fork))
        }
    }

    func promote(_ id: UInt64) async {
        await perform {
            session = try await remote.post(LibraryAPI.threadPromote(id), LibraryEmptyBody())
            chat?.showInfo("Promoted to main thread.")
        }
    }

    func delete(_ id: UInt64) async -> Bool {
        var deleted = false
        await perform {
            // The host refuses deletion while a client is attached.
            let current = chat?.threadID == id ? chat : nil
            current?.deactivate()
            do {
                session = try await remote.request("DELETE", LibraryAPI.thread(id), LibraryEmptyBody())
                threads.removeAll { $0.id == id }
                drafts[id] = nil
                deleted = true
            } catch {
                current?.activate()
                throw error
            }
        }
        return deleted
    }

    private func perform(_ action: () async throws -> Void) async {
        guard !isLoading else { return }
        isLoading = true
        errorMessage = nil
        defer { isLoading = false }
        do {
            try await action()
        } catch {
            if !LibraryErrorText.isCancellation(error) {
                errorMessage = LibraryErrorText.describe(error)
            }
        }
    }
}

extension SessionInfo {
    func mainThread(in threads: [ThreadInfo]) throws -> ThreadInfo? {
        // Older sessions may lack a designated main. Only an empty session
        // should create a thread when opened.
        guard let main_thread_id else { return threads.first }
        guard let main = threads.first(where: { $0.id == main_thread_id }) else {
            throw RemoteError.failure("The main thread changed. Try opening the session again.")
        }
        return main
    }
}

extension Preferences {
    /// A host may have a saved model ID outside its public picker catalog.
    func newThread(in workspace: Workspace, providers: [WireProviderInfo]) throws -> ThreadTarget {
        let selected: ModelConfig
        if let model {
            selected = model
        } else if let provider = providers.first(where: { !$0.models.isEmpty }),
                  let name = provider.models.first {
            selected = ModelConfig(provider: provider.id, model: name)
        } else {
            throw RemoteError.failure("No agent models are available. Add a provider on the host, then try again.")
        }
        let options = SessionOptions(provider: selected.provider, model: selected.model,
                                     reasoning: selected.reasoning, worker: worker)
        return .create(options, permission: LibrarySupport.isBound(workspace) ? "write" : "chat", approval: "ask")
    }
}
