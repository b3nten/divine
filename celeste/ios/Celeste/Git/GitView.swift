import SwiftUI

/// Root of the Git tab for one workspace. Pushed into the app's existing
/// NavigationStack; diffs, history, branches and the commit composer push
/// further screens onto the same stack.
struct GitView: View {
    @StateObject private var model: GitModel
    @State private var pendingDiscard: DiscardTarget? = nil
    @State private var confirmDiscardAll = false
    @State private var confirmInitialize = false

    init(remote: Remote, workspace: Workspace) {
        _model = StateObject(wrappedValue: GitModel(remote: remote, workspace: workspace))
    }

    var body: some View {
        Group {
            if let report = model.report {
                if report.is_repo {
                    repositoryList
                } else {
                    notRepository(report.message)
                }
            } else if let error = model.errorMessage {
                errorState(error)
            } else {
                loadingState
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.background)
        .navigationTitle("Git")
        .navigationSubtitle(model.repo?.name ?? model.workspace.name)
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
        .refreshable { await model.load() }
        .safeAreaInset(edge: .bottom) { bottomBar }
        .alert("Git", isPresented: alertBinding) {
            Button("OK", role: .cancel) { model.alertMessage = nil }
        } message: {
            Text(model.alertMessage ?? "")
        }
        .confirmationDialog(
            "Discard Changes?",
            isPresented: discardBinding,
            titleVisibility: .visible,
            presenting: pendingDiscard
        ) { target in
            Button("Discard Changes", role: .destructive) {
                let paths = target.paths
                pendingDiscard = nil
                Task { await model.discard(paths: paths) }
            }
            Button("Cancel", role: .cancel) { pendingDiscard = nil }
        } message: { target in
            Text(target.message)
        }
        .confirmationDialog(
            "Discard All Changes?",
            isPresented: $confirmDiscardAll,
            titleVisibility: .visible
        ) {
            Button("Discard All Changes", role: .destructive) {
                let paths = model.unstagedFiles.map(\.path)
                Task { await model.discard(paths: paths) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This permanently discards every unstaged change in \(model.repo?.name ?? "this repository"), including untracked files. Staged changes are kept.")
        }
        .confirmationDialog(
            "Initialize Repository?",
            isPresented: $confirmInitialize,
            titleVisibility: .visible
        ) {
            Button("Initialize") {
                Task { await model.initialize() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Creates a new Git repository in this folder.")
        }
    }

    // MARK: - Repository list

    private var repositoryList: some View {
        List {
            if let repo = model.repo {
                Section {
                    RepoHeaderCard(model: model, repo: repo)
                }
                .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 6, trailing: 16))
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
            }

            if let error = model.errorMessage {
                Section {
                    GitErrorBanner(message: error) {
                        Task { await model.load() }
                    }
                }
            }

            if !model.conflictedFiles.isEmpty {
                Section {
                    ForEach(model.conflictedFiles) { file in
                        conflictRow(file)
                    }
                } header: {
                    GitSectionHeader(
                        title: "Conflicts",
                        count: model.conflictedFiles.count,
                        tint: .red
                    )
                    .textCase(nil)
                } footer: {
                    Text("Resolve each file in the editor, then mark it resolved.")
                }
            }

            if !model.stagedFiles.isEmpty {
                Section {
                    ForEach(model.stagedFiles) { file in
                        diffLink(for: file, scope: "staged")
                            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                                Button {
                                    Task { await model.unstage(paths: [file.path]) }
                                } label: {
                                    Label("Unstage", systemImage: "minus.circle")
                                }
                                .tint(.orange)
                            }
                            .contextMenu {
                                fileMenu(for: file, staged: true)
                            }
                    }
                } header: {
                    GitSectionHeader(
                        title: "Staged Changes",
                        count: model.stagedFiles.count,
                        tint: .green
                    ) {
                        Button("Unstage All") {
                            Task { await model.unstage(paths: [], all: true) }
                        }
                        .font(.caption.weight(.semibold))
                        .buttonStyle(.plain)
                        .foregroundStyle(.tint)
                        .disabled(model.isMutating)
                    }
                    .textCase(nil)
                }
            }

            if !model.unstagedFiles.isEmpty {
                Section {
                    ForEach(model.unstagedFiles) { file in
                        unstagedRow(file)
                    }
                } header: {
                    GitSectionHeader(
                        title: "Changes",
                        count: model.unstagedFiles.count,
                        tint: .orange
                    ) {
                        Button("Stage All") {
                            Task { await model.stage(paths: [], all: true) }
                        }
                        .font(.caption.weight(.semibold))
                        .buttonStyle(.plain)
                        .foregroundStyle(.tint)
                        .disabled(model.isMutating)
                    }
                    .textCase(nil)
                } footer: {
                    if model.report?.truncated == true {
                        Text("Showing the first \(model.files.count) changed files.")
                    } else {
                        Text("Swipe to stage or discard · Tap to view diff")
                    }
                }
            }

            if model.isClean {
                Section {
                    GitCleanRow(repo: model.repo)
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                }
            }
        }
        .animation(.snappy(duration: 0.25), value: model.files)
    }

    // MARK: - Rows

    private func diffLink(for file: GitFileStatus, scope: String) -> some View {
        let kind: String? = file.conflicted
            ? "conflicted"
            : (scope == "staged" ? file.staged : file.unstaged)
        let stat = scope == "staged" ? file.staged_stat : file.unstaged_stat
        return NavigationLink {
            GitDiffScreen(
                remote: model.remote,
                workspace: model.workspace,
                path: file.path,
                origPath: file.orig_path,
                scope: scope,
                status: kind ?? "modified"
            )
        } label: {
            GitFileRow(file: file, kind: kind, stat: stat)
        }
    }

    private func unstagedRow(_ file: GitFileStatus) -> some View {
        diffLink(for: file, scope: "unstaged")
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                Button {
                    Task { await model.stage(paths: [file.path]) }
                } label: {
                    Label("Stage", systemImage: "plus.circle")
                }
                .tint(.green)
                Button(role: .destructive) {
                    pendingDiscard = DiscardTarget(
                        paths: [file.path],
                        message: discardMessage(for: file)
                    )
                } label: {
                    Label("Discard", systemImage: "trash")
                }
            }
            .contextMenu {
                fileMenu(for: file, staged: false)
            }
    }

    private func conflictRow(_ file: GitFileStatus) -> some View {
        diffLink(for: file, scope: "unstaged")
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                Button {
                    Task { await model.stage(paths: [file.path]) }
                } label: {
                    Label("Mark Resolved", systemImage: "checkmark.circle")
                }
                .tint(.green)
            }
            .contextMenu {
                Button {
                    Task { await model.stage(paths: [file.path]) }
                } label: {
                    Label("Mark Resolved", systemImage: "checkmark.circle")
                }
                Divider()
                Button {
                    GitPasteboard.copy(file.path)
                } label: {
                    Label("Copy Path", systemImage: "doc.on.doc")
                }
            }
    }

    @ViewBuilder private func fileMenu(for file: GitFileStatus, staged: Bool) -> some View {
        if staged {
            Button {
                Task { await model.unstage(paths: [file.path]) }
            } label: {
                Label("Unstage", systemImage: "minus.circle")
            }
        } else {
            Button {
                Task { await model.stage(paths: [file.path]) }
            } label: {
                Label("Stage", systemImage: "plus.circle")
            }
            Button(role: .destructive) {
                pendingDiscard = DiscardTarget(
                    paths: [file.path],
                    message: discardMessage(for: file)
                )
            } label: {
                Label("Discard Changes…", systemImage: "trash")
            }
        }
        Divider()
        Button {
            GitPasteboard.copy(file.path)
        } label: {
            Label("Copy Path", systemImage: "doc.on.doc")
        }
    }

    // MARK: - Bottom commit bar

    @ViewBuilder private var bottomBar: some View {
        if model.isRepo, let repo = model.repo {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(stagedTitle(repo))
                        .font(.system(.subheadline, design: .rounded).weight(.semibold))
                        .lineLimit(1)
                    Text(stagedSummary(repo))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                }
                Spacer(minLength: 4)
                NavigationLink {
                    GitCommitScreen(remote: model.remote, workspace: model.workspace) {
                        Task { await model.load() }
                    }
                } label: {
                    Label("Commit", systemImage: "checkmark.circle.fill")
                        .font(.system(.subheadline, design: .rounded).weight(.semibold))
                }
                .buttonStyle(.glassProminent)
                .controlSize(.large)
                .disabled(model.isMutating)
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 8)
            .glassEffect(.regular, in: .rect(cornerRadius: 26))
            .padding(.horizontal, 16)
            .padding(.bottom, 4)
        }
    }

    private func stagedTitle(_ repo: GitRepoStatus) -> String {
        if repo.staged == 0 { return "Nothing staged" }
        return repo.staged == 1 ? "1 file staged" : "\(repo.staged) files staged"
    }

    private func stagedSummary(_ repo: GitRepoStatus) -> String {
        let changes = repo.changeCount
        if repo.staged > 0 {
            if changes > 0 {
                return "\(changes) unstaged \(changes == 1 ? "change" : "changes") left out"
            }
            return repo.unborn ? "Ready for the first commit" : "All changes staged"
        }
        if changes > 0 {
            return "Stage changes to commit"
        }
        return repo.unborn ? "Create the first commit" : "Working tree clean"
    }

    // MARK: - States

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Reading repository…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            ContentUnavailableView {
                Label("Couldn't Load Git", systemImage: "exclamationmark.triangle")
            } description: {
                Text(message)
            } actions: {
                Button {
                    Task { await model.load() }
                } label: {
                    Label("Try Again", systemImage: "arrow.clockwise")
                }
                .buttonStyle(.glassProminent)
            }
            .padding(.top, 56)
        }
        .refreshable { await model.load() }
    }

    private func notRepository(_ message: String?) -> some View {
        ScrollView {
            VStack(spacing: 16) {
                ZStack {
                    Circle()
                        .fill(Color.accentColor.opacity(0.12))
                        .frame(width: 88, height: 88)
                    Image(systemName: "arrow.triangle.branch")
                        .font(.system(size: 34, weight: .semibold))
                        .foregroundStyle(.tint)
                    Image(systemName: "sparkle")
                        .font(.caption)
                        .foregroundStyle(.tint)
                        .offset(x: 32, y: -30)
                }
                .padding(.top, 52)
                Text("Not a Git Repository")
                    .font(.system(.title3, design: .rounded).weight(.semibold))
                Text(message ?? "This folder isn't a Git repository yet.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 8)
                    .fixedSize(horizontal: false, vertical: true)
                VStack(spacing: 10) {
                    Button {
                        confirmInitialize = true
                    } label: {
                        Label("Initialize Repository", systemImage: "plus.circle")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glassProminent)
                    .disabled(model.isMutating)
                    Button {
                        Task { await model.load() }
                    } label: {
                        Label("Check Again", systemImage: "arrow.clockwise")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glass)
                    .disabled(model.isMutating)
                }
                .padding(.top, 6)
            }
            .frame(maxWidth: .infinity)
            .padding(24)
        }
        .refreshable { await model.load() }
    }

    // MARK: - Toolbar and dialogs

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button {
                Task { await model.load() }
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .disabled(model.isBusy)

            Menu {
                if model.isRepo {
                    Button {
                        Task { await model.stage(paths: [], all: true) }
                    } label: {
                        Label("Stage All Changes", systemImage: "plus.circle")
                    }
                    .disabled(model.unstagedFiles.isEmpty || model.isMutating)

                    Button {
                        Task { await model.unstage(paths: [], all: true) }
                    } label: {
                        Label("Unstage All Changes", systemImage: "minus.circle")
                    }
                    .disabled(model.stagedFiles.isEmpty || model.isMutating)

                    Button(role: .destructive) {
                        confirmDiscardAll = true
                    } label: {
                        Label("Discard All Changes…", systemImage: "trash")
                    }
                    .disabled(model.unstagedFiles.isEmpty || model.isMutating)

                    Divider()

                    if model.repo?.branch != nil {
                        Button {
                            model.copyBranchName()
                        } label: {
                            Label("Copy Branch Name", systemImage: "doc.on.doc")
                        }
                    }
                } else if model.report != nil {
                    Button {
                        confirmInitialize = true
                    } label: {
                        Label("Initialize Repository…", systemImage: "plus.circle")
                    }
                }
            } label: {
                Label("More", systemImage: "ellipsis.circle")
            }
        }
    }

    private var alertBinding: Binding<Bool> {
        Binding(
            get: { model.alertMessage != nil },
            set: { if !$0 { model.alertMessage = nil } }
        )
    }

    private var discardBinding: Binding<Bool> {
        Binding(
            get: { pendingDiscard != nil },
            set: { if !$0 { pendingDiscard = nil } }
        )
    }

    private func discardMessage(for file: GitFileStatus) -> String {
        if file.isUntracked {
            return "This permanently deletes the untracked file “\(file.name)”. This can't be undone."
        }
        return "This permanently discards unstaged changes to “\(file.name)”. This can't be undone."
    }
}

private struct DiscardTarget: Identifiable {
    let id = UUID()
    let paths: [String]
    let message: String
}

// MARK: - Header

struct RepoHeaderCard: View {
    @ObservedObject var model: GitModel
    let repo: GitRepoStatus

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top, spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(
                            LinearGradient(
                                colors: [
                                    Color.accentColor.opacity(0.92),
                                    Color.accentColor.opacity(0.55),
                                ],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                        )
                    Image(systemName: "arrow.triangle.branch")
                        .font(.system(size: 19, weight: .semibold))
                        .foregroundStyle(.white)
                }
                .frame(width: 44, height: 44)
                .accessibilityHidden(true)

                VStack(alignment: .leading, spacing: 5) {
                    Text(repo.name)
                        .font(.system(.headline, design: .rounded).weight(.semibold))
                        .lineLimit(1)
                    HStack(spacing: 6) {
                        BranchChip(repo: repo)
                        if let operation = repo.operation {
                            Label(operationLabel(operation), systemImage: "exclamationmark.triangle.fill")
                                .font(.system(.caption2, design: .rounded).weight(.semibold))
                                .foregroundStyle(.orange)
                                .padding(.horizontal, 7)
                                .padding(.vertical, 3)
                                .background(Color.orange.opacity(0.14), in: Capsule())
                        }
                    }
                }
                Spacer(minLength: 0)
                if repo.ahead > 0 || repo.behind > 0 {
                    HStack(spacing: 5) {
                        if repo.ahead > 0 {
                            Label("\(repo.ahead)", systemImage: "arrow.up")
                                .foregroundStyle(.green)
                        }
                        if repo.behind > 0 {
                            Label("\(repo.behind)", systemImage: "arrow.down")
                                .foregroundStyle(.orange)
                        }
                    }
                    .font(.system(.caption2, design: .rounded).weight(.bold))
                    .labelStyle(.titleAndIcon)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(.primary.opacity(0.06), in: Capsule())
                    .accessibilityLabel(aheadBehindLabel)
                }
            }

            if let head = repo.head {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(head)
                        .font(.system(.caption, design: .monospaced).weight(.semibold))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    Text(repo.head_subject ?? "No commit message")
                        .font(.system(.subheadline, design: .rounded))
                        .lineLimit(2)
                        .foregroundStyle(.primary)
                }
            } else if repo.unborn {
                Label("No commits yet — stage files and make the first commit.", systemImage: "sparkles")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 7) {
                SummaryPill(
                    title: "\(repo.staged) staged",
                    symbol: "checkmark.circle.fill",
                    tint: .green,
                    active: repo.staged > 0
                )
                SummaryPill(
                    title: "\(repo.changeCount) changes",
                    symbol: "pencil.circle.fill",
                    tint: .orange,
                    active: repo.changeCount > 0
                )
                if repo.conflicted > 0 {
                    SummaryPill(
                        title: "\(repo.conflicted) conflicts",
                        symbol: "exclamationmark.triangle.fill",
                        tint: .red,
                        active: true
                    )
                }
            }

            HStack(spacing: 10) {
                NavigationLink {
                    GitHistoryScreen(remote: model.remote, workspace: model.workspace)
                } label: {
                    Label("History", systemImage: "clock.arrow.circlepath")
                        .font(.system(.footnote, design: .rounded).weight(.semibold))
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.glass)

                NavigationLink {
                    GitBranchesScreen(remote: model.remote, workspace: model.workspace) {
                        Task { await model.load() }
                    }
                } label: {
                    Label("Branches", systemImage: "arrow.triangle.branch")
                        .font(.system(.footnote, design: .rounded).weight(.semibold))
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.glass)
            }
        }
        .padding(16)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .strokeBorder(
                    LinearGradient(
                        colors: [
                            Color.accentColor.opacity(0.35),
                            Color.primary.opacity(0.06),
                        ],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    ),
                    lineWidth: 1
                )
        )
        .shadow(color: Color.accentColor.opacity(0.10), radius: 14, y: 6)
    }

    private var aheadBehindLabel: String {
        var parts: [String] = []
        if repo.ahead > 0 { parts.append("\(repo.ahead) ahead") }
        if repo.behind > 0 { parts.append("\(repo.behind) behind") }
        return parts.joined(separator: ", ")
    }

    private func operationLabel(_ operation: String) -> String {
        switch operation {
        case "merge": return "Merge in progress"
        case "rebase": return "Rebase in progress"
        case "cherry-pick": return "Cherry-pick in progress"
        case "revert": return "Revert in progress"
        case "bisect": return "Bisect in progress"
        default: return operation.capitalized
        }
    }
}

struct BranchChip: View {
    let repo: GitRepoStatus

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: repo.detached ? "exclamationmark.triangle.fill" : "arrow.triangle.branch")
                .font(.caption2.weight(.bold))
            Text(repo.branchLabel)
                .font(.system(.caption, design: .rounded).weight(.semibold))
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .foregroundStyle(.tint)
        .padding(.horizontal, 9)
        .padding(.vertical, 4)
        .background(Color.accentColor.opacity(0.13), in: Capsule())
    }
}

struct SummaryPill: View {
    let title: String
    let symbol: String
    let tint: Color
    let active: Bool

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: symbol)
                .font(.caption2.weight(.bold))
            Text(title)
                .font(.system(.caption2, design: .rounded).weight(.semibold))
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .foregroundStyle(active ? tint : Color.secondary)
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background((active ? tint : Color.secondary).opacity(0.12), in: Capsule())
        .accessibilityElement(children: .combine)
    }
}

// MARK: - File rows

struct GitFileRow: View {
    let file: GitFileStatus
    let kind: String?
    let stat: GitDiffStat?

    var body: some View {
        let style = GitChangeStyle(kind: kind)
        HStack(spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(style.tint.opacity(0.15))
                Image(systemName: style.symbol)
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(style.tint)
            }
            .frame(width: 34, height: 34)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text(file.name)
                    .font(.system(.body, design: .rounded))
                    .lineLimit(1)
                    .truncationMode(.middle)
                HStack(spacing: 5) {
                    Text(style.label)
                        .foregroundStyle(style.tint)
                        .fontWeight(.medium)
                    if let orig = file.orig_path, !orig.isEmpty {
                        Text("·")
                        Text("from \(orig)")
                            .lineLimit(1)
                            .truncationMode(.middle)
                    } else if !file.directory.isEmpty {
                        Text("·")
                        Text(file.directory)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
            }
            Spacer(minLength: 6)
            GitStatLabel(stat: stat)
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }
}

struct GitCleanRow: View {
    let repo: GitRepoStatus?

    var body: some View {
        VStack(spacing: 10) {
            ZStack {
                Circle()
                    .fill(Color.green.opacity(0.14))
                    .frame(width: 54, height: 54)
                Image(systemName: repo?.unborn == true ? "sparkles" : "checkmark.seal.fill")
                    .font(.system(size: 24, weight: .semibold))
                    .foregroundStyle(repo?.unborn == true ? Color.accentColor : Color.green)
            }
            Text(repo?.unborn == true ? "No Commits Yet" : "Working Tree Clean")
                .font(.system(.headline, design: .rounded).weight(.semibold))
            Text(message)
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 12)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 22)
    }

    private var message: String {
        guard let repo else { return "There's nothing to commit." }
        if repo.unborn {
            return "Stage files to create the first commit on \(repo.branchLabel)."
        }
        return "Nothing to commit on \(repo.branchLabel). Your history is safe."
    }
}
