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
    case newThread(Workspace, SessionInfo)
    case thread(Workspace, SessionInfo, ThreadInfo)
    case chat(Workspace, SessionInfo, ThreadTarget)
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

// MARK: - Workspace dashboard (sessions)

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
    /// Session whose main conversation is being fetched for a quick jump.
    @Published private(set) var openingSessionID: UInt64?

    private var generation = 0

    init(remote: Remote, workspace: Workspace) {
        self.remote = remote
        self.workspace = workspace
    }

    var isBound: Bool { LibrarySupport.isBound(workspace) }

    func loadIfNeeded() async {
        guard !hasLoaded else { return }
        await refresh()
    }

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

    func createSession(title raw: String) async -> SessionInfo? {
        let title = LibrarySupport.trimmed(raw)
        guard !title.isEmpty else {
            errorMessage = "Enter a title for the session."
            return nil
        }
        do {
            let created: SessionInfo = try await remote.post(
                LibraryAPI.sessions(workspace.id),
                LibraryCreateSessionBody(title: title)
            )
            errorMessage = nil
            if !sessions.contains(where: { $0.id == created.id }) {
                sessions.append(created)
                sessions.sort { $0.id < $1.id }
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

    /// Fetches a session's threads so the dashboard can jump straight into its
    /// main conversation without opening the session screen first.
    func mainThreadForChat(_ session: SessionInfo) async -> ThreadInfo? {
        guard openingSessionID == nil, let mainID = session.main_thread_id else { return nil }
        openingSessionID = session.id
        defer { openingSessionID = nil }
        do {
            let threads: [ThreadInfo] = try await remote.get(LibraryAPI.threads(session.id))
            errorMessage = nil
            errorAllowsRetry = false
            guard let main = threads.first(where: { $0.id == mainID }) else {
                errorMessage = "That conversation is no longer in “\(session.title)”. Pull to refresh."
                return nil
            }
            return main
        } catch {
            if !LibraryErrorText.isCancellation(error) {
                errorMessage = LibraryErrorText.describe(error)
                errorAllowsRetry = false
            }
            return nil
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

// MARK: - Session (threads)

@MainActor
final class LibrarySessionModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace

    @Published private(set) var session: SessionInfo
    @Published private(set) var threads: [ThreadInfo] = []
    @Published private(set) var isLoading = false
    @Published private(set) var hasLoaded = false
    @Published private(set) var isMissing = false
    @Published private(set) var errorMessage: String?
    /// True when the banner came from a refresh, so the UI can offer Retry.
    @Published private(set) var errorAllowsRetry = false
    @Published private(set) var notice: LibraryNotice?

    private var generation = 0

    init(remote: Remote, workspace: Workspace, session: SessionInfo) {
        self.remote = remote
        self.workspace = workspace
        self.session = session
    }

    var mainThread: ThreadInfo? {
        guard let id = session.main_thread_id else { return nil }
        return threads.first { $0.id == id }
    }

    func isMain(_ thread: ThreadInfo) -> Bool {
        session.main_thread_id == thread.id
    }

    func thread(_ id: UInt64) -> ThreadInfo? {
        threads.first { $0.id == id }
    }

    func loadIfNeeded() async {
        guard !hasLoaded else { return }
        await refresh()
    }

    /// Reloads threads and the session record together. There is no single
    /// session GET, so the workspace's session list is the source of truth for
    /// title and main-thread changes made in chat or elsewhere.
    func refresh() async {
        generation += 1
        let current = generation
        isLoading = true
        do {
            async let threadsRequest: [ThreadInfo] = remote.get(LibraryAPI.threads(session.id))
            async let sessionsRequest: [SessionInfo] = remote.get(LibraryAPI.sessions(workspace.id))
            let (freshThreads, freshSessions) = try await (threadsRequest, sessionsRequest)
            guard current == generation else { return }
            if let fresh = freshSessions.first(where: { $0.id == session.id }) {
                session = fresh
                threads = freshThreads.sorted { $0.id < $1.id }
                isMissing = false
            } else {
                isMissing = true
            }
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

    // MARK: Actions

    func renameSession(to raw: String) async -> Bool {
        let title = LibrarySupport.trimmed(raw)
        guard !title.isEmpty else {
            errorMessage = "Enter a title for the session."
            return false
        }
        do {
            let updated: SessionInfo = try await remote.request(
                "PUT",
                LibraryAPI.sessionTitle(session.id),
                LibrarySetTitleBody(title: title)
            )
            errorMessage = nil
            errorAllowsRetry = false
            session = updated
            showNotice("Session renamed.")
            return true
        } catch {
            fail(error)
            return false
        }
    }

    func renameThread(_ id: UInt64, to raw: String) async -> Bool {
        let title = LibrarySupport.trimmed(raw)
        guard !title.isEmpty else {
            errorMessage = "Enter a title for the thread."
            return false
        }
        do {
            let updated: ThreadInfo = try await remote.request(
                "PUT",
                LibraryAPI.threadTitle(id),
                LibrarySetTitleBody(title: title)
            )
            errorMessage = nil
            errorAllowsRetry = false
            replace(updated)
            showNotice("Thread renamed.")
            return true
        } catch {
            fail(error)
            return false
        }
    }

    func forkThread(_ id: UInt64) async {
        do {
            let fork: ThreadInfo = try await remote.post(LibraryAPI.threadFork(id), LibraryEmptyBody())
            errorMessage = nil
            errorAllowsRetry = false
            if !threads.contains(where: { $0.id == fork.id }) {
                threads.append(fork)
                threads.sort { $0.id < $1.id }
            }
            showNotice("Forked as “\(fork.title)”.")
        } catch {
            fail(error)
        }
    }

    func promoteThread(_ id: UInt64) async {
        let title = thread(id)?.title ?? "Thread #\(id)"
        do {
            let updated: SessionInfo = try await remote.post(LibraryAPI.threadPromote(id), LibraryEmptyBody())
            errorMessage = nil
            errorAllowsRetry = false
            session = updated
            showNotice("“\(title)” is now the main thread.")
        } catch {
            fail(error)
        }
    }

    func deleteThread(_ id: UInt64) async -> Bool {
        do {
            let updated: SessionInfo = try await remote.request(
                "DELETE",
                LibraryAPI.thread(id),
                LibraryEmptyBody()
            )
            errorMessage = nil
            errorAllowsRetry = false
            session = updated
            threads.removeAll { $0.id == id }
            showNotice("Thread deleted.")
            return true
        } catch {
            fail(error)
            return false
        }
    }

    /// Deletes the whole session. The caller pops back to the workspace.
    func deleteSession() async -> Bool {
        do {
            let _: LibraryIgnoredResponse = try await remote.request(
                "DELETE",
                LibraryAPI.session(session.id),
                LibraryEmptyBody()
            )
            errorMessage = nil
            errorAllowsRetry = false
            return true
        } catch {
            fail(error)
            return false
        }
    }

    private func replace(_ thread: ThreadInfo) {
        if let index = threads.firstIndex(where: { $0.id == thread.id }) {
            threads[index] = thread
        } else {
            threads.append(thread)
            threads.sort { $0.id < $1.id }
        }
    }

    private func fail(_ error: Error) {
        guard !LibraryErrorText.isCancellation(error) else { return }
        errorMessage = LibraryErrorText.describe(error)
        errorAllowsRetry = false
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

// MARK: - Thread detail

@MainActor
final class LibraryThreadModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace

    @Published private(set) var session: SessionInfo
    @Published private(set) var thread: ThreadInfo?
    @Published private(set) var isLoading = false
    @Published private(set) var hasLoaded = false
    @Published private(set) var isMissing = false
    @Published private(set) var errorMessage: String?
    /// True when the banner came from a refresh, so the UI can offer Retry.
    @Published private(set) var errorAllowsRetry = false
    @Published private(set) var notice: LibraryNotice?

    let threadID: UInt64
    private var generation = 0
    private var policyGeneration = 0

    init(remote: Remote, workspace: Workspace, session: SessionInfo, thread: ThreadInfo) {
        self.remote = remote
        self.workspace = workspace
        self.session = session
        self.thread = thread
        self.threadID = thread.id
    }

    var isMain: Bool { session.main_thread_id == threadID }

    var isFork: Bool { thread?.parent_thread_id != nil }

    func loadIfNeeded() async {
        guard !hasLoaded else { return }
        await refresh()
    }

    func refresh() async {
        generation += 1
        let current = generation
        isLoading = true
        do {
            async let threadsRequest: [ThreadInfo] = remote.get(LibraryAPI.threads(session.id))
            async let sessionsRequest: [SessionInfo] = remote.get(LibraryAPI.sessions(workspace.id))
            let (freshThreads, freshSessions) = try await (threadsRequest, sessionsRequest)
            guard current == generation else { return }
            if let freshSession = freshSessions.first(where: { $0.id == session.id }) {
                session = freshSession
            }
            if let fresh = freshThreads.first(where: { $0.id == threadID }) {
                thread = fresh
                isMissing = false
            } else {
                isMissing = true
            }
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

    // MARK: Actions

    func rename(to raw: String) async -> Bool {
        let title = LibrarySupport.trimmed(raw)
        guard !title.isEmpty else {
            errorMessage = "Enter a title for the thread."
            return false
        }
        do {
            let updated: ThreadInfo = try await remote.request(
                "PUT",
                LibraryAPI.threadTitle(threadID),
                LibrarySetTitleBody(title: title)
            )
            errorMessage = nil
            errorAllowsRetry = false
            thread = updated
            showNotice("Thread renamed.")
            return true
        } catch {
            fail(error)
            return false
        }
    }

    /// Creates a fork and returns it so the caller can open the new branch.
    func fork() async -> ThreadInfo? {
        do {
            let forked: ThreadInfo = try await remote.post(LibraryAPI.threadFork(threadID), LibraryEmptyBody())
            errorMessage = nil
            errorAllowsRetry = false
            return forked
        } catch {
            fail(error)
            return nil
        }
    }

    func promote() async -> Bool {
        do {
            let updated: SessionInfo = try await remote.post(LibraryAPI.threadPromote(threadID), LibraryEmptyBody())
            errorMessage = nil
            errorAllowsRetry = false
            session = updated
            showNotice("Promoted to the session's main thread.")
            return true
        } catch {
            fail(error)
            return false
        }
    }

    func delete() async -> Bool {
        do {
            let updated: SessionInfo = try await remote.request(
                "DELETE",
                LibraryAPI.thread(threadID),
                LibraryEmptyBody()
            )
            errorMessage = nil
            errorAllowsRetry = false
            session = updated
            return true
        } catch {
            fail(error)
            return false
        }
    }

    func setPermission(_ raw: String) async {
        await updatePolicy(permission: raw, approval: nil)
    }

    func setApproval(_ raw: String) async {
        await updatePolicy(permission: nil, approval: raw)
    }

    private func updatePolicy(permission: String?, approval: String?) async {
        policyGeneration += 1
        let current = policyGeneration
        do {
            let updated: ThreadInfo = try await remote.request(
                "PATCH",
                LibraryAPI.thread(threadID),
                LibraryUpdateThreadBody(permission: permission, approval: approval)
            )
            // Ignore a reply that a newer change has already superseded.
            guard current == policyGeneration else { return }
            errorMessage = nil
            errorAllowsRetry = false
            thread = updated
        } catch {
            guard current == policyGeneration else { return }
            // The pickers read from `thread`, so a failed change snaps back.
            fail(error)
        }
    }

    private func fail(_ error: Error) {
        guard !LibraryErrorText.isCancellation(error) else { return }
        errorMessage = LibraryErrorText.describe(error)
        errorAllowsRetry = false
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

// MARK: - New thread composer

@MainActor
final class LibraryComposerModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace
    let session: SessionInfo

    @Published private(set) var providers: [ProviderInfo] = []
    @Published private(set) var defaultModel: ModelConfig?
    @Published private(set) var isLoading = false
    @Published private(set) var hasLoaded = false
    @Published private(set) var loadError: String?
    @Published private(set) var errorMessage: String?
    @Published private(set) var notice: LibraryNotice?
    @Published private(set) var preferenceNote: String?
    @Published private(set) var isSavingDefault = false

    @Published var provider = ""
    @Published var model = ""
    @Published var reasoning: String? = nil
    @Published var permission: String
    @Published var approval: String = LibraryApproval.ask.rawValue

    private var generation = 0

    init(remote: Remote, workspace: Workspace, session: SessionInfo) {
        self.remote = remote
        self.workspace = workspace
        self.session = session
        // Safe defaults: nothing is auto-approved, and an unbound workspace
        // starts in Chat because it has no folder for tools to work in.
        self.permission = LibrarySupport.isBound(workspace)
            ? LibraryPermission.write.rawValue
            : LibraryPermission.chat.rawValue
    }

    var isBound: Bool { LibrarySupport.isBound(workspace) }

    var usableProviders: [ProviderInfo] {
        providers.filter { !$0.models.isEmpty }
    }

    var models: [String] {
        usableProviders.first { $0.id == provider }?.models ?? []
    }

    var hasModels: Bool {
        usableProviders.contains { !$0.models.isEmpty }
    }

    var reasoningChoices: [LibraryReasoningChoice] {
        LibrarySupport.reasoningChoices(including: reasoning)
    }

    var canStart: Bool {
        hasLoaded && loadError == nil && !provider.isEmpty && !model.isEmpty && !isLoading
    }

    var options: SessionOptions? {
        guard canStart else { return nil }
        return SessionOptions(provider: provider, model: model, reasoning: reasoning, worker: nil)
    }

    var isDefaultSelection: Bool {
        guard let defaultModel else { return false }
        return defaultModel.provider == provider
            && defaultModel.model == model
            && defaultModel.reasoning == reasoning
    }

    var permissionNote: String? {
        guard !isBound else { return nil }
        return "This workspace isn't bound to a folder, so Chat is the safest choice."
    }

    // MARK: Loading

    func loadIfNeeded() async {
        guard !hasLoaded else { return }
        await load(preserveSelection: false)
    }

    func reload() async {
        await load(preserveSelection: hasLoaded)
    }

    private nonisolated static func fetchPreferences(_ remote: Remote) async -> Preferences? {
        try? await remote.get(LibraryAPI.preferences)
    }

    private func load(preserveSelection: Bool) async {
        generation += 1
        let current = generation
        isLoading = true
        loadError = nil
        async let providersRequest: [ProviderInfo] = remote.get(LibraryAPI.providers)
        async let preferencesRequest: Preferences? = Self.fetchPreferences(remote)
        do {
            let (freshProviders, freshPreferences) = try await (providersRequest, preferencesRequest)
            guard current == generation else { return }
            let usable = freshProviders.filter { !$0.models.isEmpty }
            providers = usable
            if let freshPreferences {
                defaultModel = freshPreferences.model
            }
            hasLoaded = true
            loadError = nil
            preferenceNote = nil
            if freshPreferences == nil {
                preferenceNote = "Couldn't load your preferences. Using the first available model."
            }
            if preserveSelection,
               usable.contains(where: { $0.id == provider && $0.models.contains(model) }) {
                // Keep the person's choice across a manual refresh.
            } else {
                applyDefaults(providers: usable, preferred: freshPreferences?.model)
            }
        } catch {
            if current == generation, !LibraryErrorText.isCancellation(error) {
                let message = LibraryErrorText.describe(error)
                if hasLoaded {
                    errorMessage = message
                } else {
                    loadError = message
                }
            }
        }
        if current == generation { isLoading = false }
    }

    private func applyDefaults(providers: [ProviderInfo], preferred: ModelConfig?) {
        guard let first = providers.first else {
            provider = ""
            model = ""
            reasoning = nil
            return
        }
        if let preferred {
            if let match = providers.first(where: { $0.id == preferred.provider && $0.models.contains(preferred.model) }) {
                provider = match.id
                model = preferred.model
                reasoning = preferred.reasoning
                return
            }
            preferenceNote = "Your default model, \(LibraryProvider.displayName(preferred.provider)) · \(preferred.model), isn't available on this host. Pick another below."
        }
        provider = first.id
        model = first.models[0]
        reasoning = nil
    }

    // MARK: Selection

    func selectProvider(_ id: String) {
        guard id != provider, let info = usableProviders.first(where: { $0.id == id }) else { return }
        provider = id
        if !info.models.contains(model) {
            model = info.models.first ?? ""
        }
    }

    func selectModel(_ name: String) {
        guard models.contains(name) else { return }
        model = name
    }

    // MARK: Preferences

    func makeDefault() async {
        guard canStart, !isSavingDefault else { return }
        let config = ModelConfig(provider: provider, model: model, reasoning: reasoning)
        isSavingDefault = true
        defer { isSavingDefault = false }
        do {
            let updated: Preferences = try await remote.request(
                "PATCH",
                LibraryAPI.preferences,
                LibraryPreferenceUpdate(setting: "model", value: config)
            )
            errorMessage = nil
            defaultModel = updated.model ?? config
            preferenceNote = nil
            showNotice("Saved as your default model.")
        } catch {
            guard !LibraryErrorText.isCancellation(error) else { return }
            errorMessage = LibraryErrorText.describe(error)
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
    }
}
