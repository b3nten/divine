import Combine
import Foundation

enum GitError {
    /// `RemoteError` is a `LocalizedError` that carries the server's JSON
    /// error string, so prefer that; otherwise fall back to a readable
    /// description for URL, file-system or unexpected errors.
    static func describe(_ error: Error) -> String {
        if let localized = error as? LocalizedError,
           let description = localized.errorDescription, !description.isEmpty {
            return description
        }
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain || nsError.domain == NSCocoaErrorDomain
            || nsError.domain == NSPOSIXErrorDomain {
            return nsError.localizedDescription
        }
        let described = String(describing: error)
        return described.isEmpty ? "Something went wrong." : described
    }

    static func isCancellation(_ error: Error) -> Bool {
        if error is CancellationError { return true }
        if let urlError = error as? URLError, urlError.code == .cancelled { return true }
        return Task.isCancelled
    }
}

@MainActor
final class GitModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace

    @Published private(set) var report: GitStatusReport?
    @Published private(set) var isLoading = false
    @Published private(set) var isMutating = false
    @Published private(set) var errorMessage: String?
    @Published var alertMessage: String?

    private var loaded = false
    private var generation = 0

    init(remote: Remote, workspace: Workspace) {
        self.remote = remote
        self.workspace = workspace
    }

    var repo: GitRepoStatus? { report?.repo }
    var isRepo: Bool { report?.is_repo == true }
    var files: [GitFileStatus] { report?.files ?? [] }
    var stagedFiles: [GitFileStatus] { files.filter { $0.staged != nil } }
    var unstagedFiles: [GitFileStatus] { files.filter { !$0.conflicted && $0.unstaged != nil } }
    var conflictedFiles: [GitFileStatus] { files.filter(\.conflicted) }
    var isClean: Bool { isRepo && files.isEmpty }
    var isBusy: Bool { isLoading || isMutating }

    func loadIfNeeded() async {
        guard !loaded else { return }
        await load()
    }

    func load() async {
        generation += 1
        let current = generation
        if report == nil { isLoading = true }
        do {
            let status: GitStatusReport = try await remote.get(GitAPI.status(workspace))
            guard current == generation else { return }
            report = status
            errorMessage = nil
            loaded = true
        } catch {
            guard current == generation else { return }
            if !GitError.isCancellation(error) {
                errorMessage = GitError.describe(error)
            }
        }
        if current == generation {
            isLoading = false
        }
    }

    func stage(paths: [String], all: Bool = false) async {
        guard !isMutating, all || !paths.isEmpty else { return }
        isMutating = true
        defer { isMutating = false }
        do {
            let status: GitStatusReport = try await remote.post(
                GitAPI.stage(workspace),
                GitPathsRequest(paths: all ? [] : paths, all: all)
            )
            apply(status)
        } catch {
            await handleFailure(error)
        }
    }

    func unstage(paths: [String], all: Bool = false) async {
        guard !isMutating, all || !paths.isEmpty else { return }
        isMutating = true
        defer { isMutating = false }
        do {
            let status: GitStatusReport = try await remote.post(
                GitAPI.unstage(workspace),
                GitPathsRequest(paths: all ? [] : paths, all: all)
            )
            apply(status)
        } catch {
            await handleFailure(error)
        }
    }

    func discard(paths: [String]) async {
        guard !isMutating, !paths.isEmpty else { return }
        isMutating = true
        defer { isMutating = false }
        do {
            let status: GitStatusReport = try await remote.post(
                GitAPI.discard(workspace),
                GitPathsRequest(paths: paths, all: false)
            )
            apply(status)
        } catch {
            await handleFailure(error)
        }
    }

    func initialize() async {
        guard !isMutating else { return }
        isMutating = true
        defer { isMutating = false }
        do {
            let status: GitStatusReport = try await remote.post(
                GitAPI.initialize(workspace),
                GitEmptyRequest()
            )
            apply(status)
        } catch {
            await handleFailure(error)
        }
    }

    func copyBranchName() {
        guard let branch = repo?.branch else { return }
        GitPasteboard.copy(branch)
    }

    private func apply(_ status: GitStatusReport) {
        generation += 1
        report = status
        errorMessage = nil
        loaded = true
        isLoading = false
    }

    /// Surface the failure, then refresh so the list reflects the real state
    /// (a rejected action may have been raced by an outside change).
    private func handleFailure(_ error: Error) async {
        if GitError.isCancellation(error) { return }
        alertMessage = GitError.describe(error)
        await load()
    }
}

@MainActor
final class GitDiffModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace
    let path: String
    let origPath: String?
    let scope: String
    let commit: String?
    let initialStatus: String

    @Published private(set) var diff: GitDiffResponse?
    @Published private(set) var isLoading = false
    @Published private(set) var errorMessage: String?

    private var loaded = false

    init(
        remote: Remote,
        workspace: Workspace,
        path: String,
        origPath: String? = nil,
        scope: String,
        commit: String? = nil,
        status: String
    ) {
        self.remote = remote
        self.workspace = workspace
        self.path = path
        self.origPath = origPath
        self.scope = scope
        self.commit = commit
        self.initialStatus = status
    }

    var title: String { (path as NSString).lastPathComponent }

    var subtitle: String {
        if let origPath, !origPath.isEmpty, origPath != path {
            return "\(origPath) → \(path)"
        }
        return path
    }

    var scopeLabel: String {
        switch scope {
        case "staged": return "Staged"
        case "commit": return commit.map { "Commit \($0.prefix(7))" } ?? "Commit"
        case "untracked": return "Untracked"
        default: return "Unstaged"
        }
    }

    func loadIfNeeded() async {
        guard !loaded else { return }
        await load()
    }

    func load() async {
        if diff == nil { isLoading = true }
        do {
            let response: GitDiffResponse = try await remote.get(
                GitAPI.diff(workspace, path: path, scope: scope, commit: commit)
            )
            diff = response
            errorMessage = nil
            loaded = true
        } catch {
            if !GitError.isCancellation(error) {
                errorMessage = GitError.describe(error)
            }
        }
        isLoading = false
    }
}

@MainActor
final class GitCommitModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace

    @Published var message = ""
    @Published var amend = false
    @Published private(set) var report: GitStatusReport?
    @Published private(set) var isLoading = false
    @Published private(set) var isSubmitting = false
    @Published private(set) var isStagingAll = false
    @Published private(set) var errorMessage: String?
    @Published var alertMessage: String?

    private var loaded = false

    init(remote: Remote, workspace: Workspace) {
        self.remote = remote
        self.workspace = workspace
    }

    var repo: GitRepoStatus? { report?.repo }
    var stagedFiles: [GitFileStatus] { report?.files.filter { $0.staged != nil } ?? [] }
    var unstagedCount: Int { (repo?.unstaged ?? 0) + (repo?.untracked ?? 0) }
    var trimmedMessage: String { message.trimmingCharacters(in: .whitespacesAndNewlines) }

    var canCommit: Bool {
        guard !isSubmitting, !isStagingAll, !trimmedMessage.isEmpty else { return false }
        if amend { return repo?.unborn == false }
        return !stagedFiles.isEmpty
    }

    var stagedAdditions: Int {
        stagedFiles.reduce(0) { $0 + ($1.staged_stat?.additions ?? 0) }
    }

    var stagedDeletions: Int {
        stagedFiles.reduce(0) { $0 + ($1.staged_stat?.deletions ?? 0) }
    }

    func loadIfNeeded() async {
        guard !loaded else { return }
        await load()
    }

    func load() async {
        if report == nil { isLoading = true }
        do {
            let status: GitStatusReport = try await remote.get(GitAPI.status(workspace))
            report = status
            errorMessage = nil
            loaded = true
        } catch {
            if !GitError.isCancellation(error) {
                errorMessage = GitError.describe(error)
            }
        }
        isLoading = false
    }

    func stageAll() async {
        guard !isStagingAll, !isSubmitting else { return }
        isStagingAll = true
        defer { isStagingAll = false }
        do {
            let status: GitStatusReport = try await remote.post(
                GitAPI.stage(workspace),
                GitPathsRequest(paths: [], all: true)
            )
            report = status
            errorMessage = nil
        } catch {
            if GitError.isCancellation(error) { return }
            alertMessage = GitError.describe(error)
        }
    }

    /// Returns true once the commit exists; the caller pops the screen.
    func commit() async -> Bool {
        guard canCommit else { return false }
        let text = message
        isSubmitting = true
        defer { isSubmitting = false }
        do {
            let result: GitCommitResult = try await remote.post(
                GitAPI.commit(workspace),
                GitCommitRequest(message: text, amend: amend)
            )
            report = result.status
            message = ""
            amend = false
            return true
        } catch {
            if GitError.isCancellation(error) { return false }
            alertMessage = GitError.describe(error)
            await load()
            return false
        }
    }
}

@MainActor
final class GitHistoryModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace
    let pageSize = 30

    @Published private(set) var commits: [GitCommit] = []
    @Published private(set) var hasMore = false
    @Published private(set) var isLoading = true
    @Published private(set) var isLoadingMore = false
    @Published private(set) var errorMessage: String?

    private var loaded = false
    private var generation = 0

    init(remote: Remote, workspace: Workspace) {
        self.remote = remote
        self.workspace = workspace
    }

    func loadIfNeeded() async {
        guard !loaded else { return }
        await load()
    }

    func load() async {
        generation += 1
        let current = generation
        if commits.isEmpty { isLoading = true }
        do {
            let page: GitLogResponse = try await remote.get(
                GitAPI.log(workspace, limit: pageSize, skip: 0)
            )
            guard current == generation else { return }
            commits = page.commits
            hasMore = page.has_more
            errorMessage = nil
            loaded = true
        } catch {
            guard current == generation else { return }
            if !GitError.isCancellation(error) {
                errorMessage = GitError.describe(error)
            }
        }
        if current == generation {
            isLoading = false
        }
    }

    func loadMoreIfNeeded(after commit: GitCommit) async {
        guard hasMore, !isLoadingMore, !isLoading,
              let index = commits.firstIndex(where: { $0.id == commit.id }),
              index >= commits.count - 3 else { return }
        await loadMore()
    }

    func loadMore() async {
        guard hasMore, !isLoadingMore, !isLoading else { return }
        isLoadingMore = true
        defer { isLoadingMore = false }
        let current = generation
        do {
            let page: GitLogResponse = try await remote.get(
                GitAPI.log(workspace, limit: pageSize, skip: commits.count)
            )
            guard current == generation else { return }
            let known = Set(commits.map(\.id))
            commits.append(contentsOf: page.commits.filter { !known.contains($0.id) })
            hasMore = page.has_more
            errorMessage = nil
        } catch {
            if !GitError.isCancellation(error) {
                errorMessage = GitError.describe(error)
            }
        }
    }
}

@MainActor
final class GitCommitDetailModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace
    let hash: String
    let short: String
    let fallback: GitCommit?

    @Published private(set) var detail: GitCommitDetail?
    @Published private(set) var isLoading = false
    @Published private(set) var errorMessage: String?

    private var loaded = false

    init(remote: Remote, workspace: Workspace, hash: String, short: String, fallback: GitCommit?) {
        self.remote = remote
        self.workspace = workspace
        self.hash = hash
        self.short = short
        self.fallback = fallback
    }

    func loadIfNeeded() async {
        guard !loaded else { return }
        await load()
    }

    func load() async {
        if detail == nil { isLoading = true }
        do {
            let response: GitCommitDetail = try await remote.get(
                GitAPI.commitDetail(workspace, hash: hash)
            )
            detail = response
            errorMessage = nil
            loaded = true
        } catch {
            if !GitError.isCancellation(error) {
                errorMessage = GitError.describe(error)
            }
        }
        isLoading = false
    }
}

@MainActor
final class GitBranchesModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace

    @Published private(set) var branches: [GitBranch] = []
    @Published private(set) var isLoading = true
    @Published private(set) var isSwitching = false
    @Published private(set) var errorMessage: String?
    @Published var alertMessage: String?
    @Published var newName = ""

    private var loaded = false

    init(remote: Remote, workspace: Workspace) {
        self.remote = remote
        self.workspace = workspace
    }

    func loadIfNeeded() async {
        guard !loaded else { return }
        await load()
    }

    func load() async {
        if branches.isEmpty { isLoading = true }
        do {
            let response: GitBranchesResponse = try await remote.get(GitAPI.branches(workspace))
            branches = response.branches
            errorMessage = nil
            loaded = true
        } catch {
            if !GitError.isCancellation(error) {
                errorMessage = GitError.describe(error)
            }
        }
        isLoading = false
    }

    func switchTo(_ branch: GitBranch) async -> Bool {
        await switchTo(named: branch.name)
    }

    func switchTo(named name: String) async -> Bool {
        await perform(GitSwitchRequest(branch: name, create: false))
    }

    func createBranch(named raw: String) async -> Bool {
        let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else {
            alertMessage = "Enter a branch name."
            return false
        }
        return await perform(GitSwitchRequest(branch: name, create: true))
    }

    private func perform(_ request: GitSwitchRequest) async -> Bool {
        guard !isSwitching else { return false }
        isSwitching = true
        defer { isSwitching = false }
        do {
            let _: GitStatusReport = try await remote.post(
                GitAPI.switchBranch(workspace),
                request
            )
            newName = ""
            let response: GitBranchesResponse = try await remote.get(GitAPI.branches(workspace))
            branches = response.branches
            return true
        } catch {
            if GitError.isCancellation(error) { return false }
            alertMessage = GitError.describe(error)
            return false
        }
    }
}
