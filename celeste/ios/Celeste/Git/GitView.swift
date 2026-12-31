import SwiftUI

/// Root of the Git tab for one workspace. Pushed into the app's existing
/// NavigationStack; diffs, history, branches and the commit composer push
/// further screens onto the same stack.
struct GitView: View {
    @StateObject private var model: GitModel
    @Environment(\.colorScheme) private var scheme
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
        .background(AngelPalette.canvas(scheme))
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
                RepoHeaderCard(model: model, repo: repo)
                    .pixelPlainRow(
                        rowInsets: EdgeInsets(top: 8, leading: 14, bottom: 6, trailing: 14)
                    )
            }

            if let error = model.errorMessage {
                GitPixelErrorBanner(message: error) {
                    Task { await model.load() }
                }
                .pixelPlainRow()
            }

            if !model.conflictedFiles.isEmpty {
                Section {
                    ForEach(model.conflictedFiles) { file in
                        conflictRow(file)
                    }
                } header: {
                    PixelListSectionHeader(
                        title: "Conflicts",
                        glyph: .warning,
                        count: model.conflictedFiles.count,
                        tint: AngelPalette.crimson(scheme)
                    )
                } footer: {
                    PixelListFooter(text: "Resolve each file in the editor, then mark it resolved.")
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
                    sectionHeader(
                        "Staged Changes",
                        glyph: .check,
                        count: model.stagedFiles.count,
                        tint: AngelPalette.mint(scheme),
                        actionTitle: "Unstage All",
                        disabled: model.isMutating
                    ) {
                        Task { await model.unstage(paths: [], all: true) }
                    }
                }
            }

            if !model.unstagedFiles.isEmpty {
                Section {
                    ForEach(model.unstagedFiles) { file in
                        unstagedRow(file)
                    }
                } header: {
                    sectionHeader(
                        "Changes",
                        glyph: .edit,
                        count: model.unstagedFiles.count,
                        tint: AngelPalette.gold(scheme),
                        actionTitle: "Stage All",
                        disabled: model.isMutating
                    ) {
                        Task { await model.stage(paths: [], all: true) }
                    }
                } footer: {
                    if model.report?.truncated == true {
                        PixelListFooter(text: "Showing the first \(model.files.count) changed files.")
                    } else {
                        PixelListFooter(text: "Swipe to stage or discard · Tap to view diff")
                    }
                }
            }

            if model.isClean {
                Section {
                    GitCleanRow(repo: model.repo)
                        .pixelPlainRow(
                            rowInsets: EdgeInsets(top: 8, leading: 14, bottom: 8, trailing: 14)
                        )
                }
            }
        }
        .pixelListCanvas()
        .animation(.snappy(duration: 0.25), value: model.files)
    }

    private func sectionHeader(
        _ title: String,
        glyph: PixelGlyph,
        count: Int,
        tint: Color,
        actionTitle: String? = nil,
        disabled: Bool = false,
        action: @escaping () -> Void = {}
    ) -> some View {
        HStack(spacing: 8) {
            PixelListSectionHeader(title: title, glyph: glyph, count: count, tint: tint)
            if let actionTitle {
                Button {
                    action()
                } label: {
                    Text(actionTitle)
                        .font(AngelFont.tag(9.5))
                        .tracking(0.4)
                        .foregroundStyle(tint)
                }
                .buttonStyle(.plain)
                .disabled(disabled)
            }
        }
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
        .navigationLinkIndicatorVisibility(.hidden)
        .pixelListRow()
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
            let accent = repo.staged > 0
                ? AngelPalette.mint(scheme)
                : AngelPalette.lavender(scheme)
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 4, style: .circular)
                        .fill(accent.opacity(scheme == .dark ? 0.16 : 0.11))
                    RoundedRectangle(cornerRadius: 4, style: .circular)
                        .strokeBorder(accent.opacity(0.42), lineWidth: 1)
                    PixelIcon(glyph: repo.staged > 0 ? .check : .edit, size: 13, color: accent)
                }
                .frame(width: 30, height: 30)
                .accessibilityHidden(true)

                VStack(alignment: .leading, spacing: 2) {
                    Text(stagedTitle(repo))
                        .font(AngelFont.mono(size: 13, weight: .semibold))
                        .foregroundStyle(AngelPalette.pearl(scheme))
                        .lineLimit(1)
                    Text(stagedSummary(repo))
                        .font(AngelFont.mono(size: 11))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                }
                Spacer(minLength: 4)
                NavigationLink {
                    GitCommitScreen(remote: model.remote, workspace: model.workspace) {
                        Task { await model.load() }
                    }
                } label: {
                    HStack(spacing: 6) {
                        PixelIcon(glyph: .check, size: 11)
                        Text("Commit")
                            .font(AngelFont.mono(size: 13, weight: .semibold))
                    }
                }
                .buttonStyle(.glassProminent)
                .controlSize(.large)
                .disabled(model.isMutating)
                .navigationLinkIndicatorVisibility(.hidden)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            .glassEffect(.regular, in: .rect(cornerRadius: 26))
            .overlay(
                RoundedRectangle(cornerRadius: 26, style: .continuous)
                    .strokeBorder(AngelPalette.border(scheme).opacity(0.35), lineWidth: 1)
                    .allowsHitTesting(false)
            )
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
        VStack(spacing: 12) {
            PixelSpinner(size: 18)
            HStack(spacing: 6) {
                PixelIcon(glyph: .gitBranch, size: 11, color: AngelPalette.lavender(scheme))
                Text("Reading repository…")
                    .font(AngelFont.mono(size: 12, weight: .medium))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            VStack(spacing: 12) {
                PixelIcon(glyph: .warning, size: 32, color: AngelPalette.crimson(scheme))
                Text("Couldn't Load Git")
                    .font(AngelFont.display(.headline))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                Text(message)
                    .font(AngelFont.mono(size: 12))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                Button {
                    Task { await model.load() }
                } label: {
                    HStack(spacing: 6) {
                        PixelIcon(glyph: .refresh, size: 11)
                        Text("Try Again")
                            .font(AngelFont.mono(size: 13, weight: .semibold))
                    }
                }
                .buttonStyle(.glassProminent)
                .padding(.top, 4)
            }
            .padding(20)
            .frame(maxWidth: .infinity)
            .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
            .padding(.horizontal, 18)
            .padding(.top, 56)
        }
        .refreshable { await model.load() }
    }

    private func notRepository(_ message: String?) -> some View {
        ScrollView {
            VStack(spacing: 14) {
                ZStack {
                    RoundedRectangle(cornerRadius: 4, style: .circular)
                        .fill(AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.16 : 0.11))
                    RoundedRectangle(cornerRadius: 4, style: .circular)
                        .strokeBorder(AngelPalette.lavender(scheme).opacity(0.42), lineWidth: 1)
                    PixelIcon(glyph: .gitBranch, size: 30, color: AngelPalette.lavender(scheme))
                }
                .frame(width: 72, height: 72)
                .accessibilityHidden(true)
                Text("Not a Git Repository")
                    .font(AngelFont.display(.title3))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                Text(message ?? "This folder isn't a Git repository yet.")
                    .font(AngelFont.mono(size: 12))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 8)
                    .fixedSize(horizontal: false, vertical: true)
                VStack(spacing: 10) {
                    Button {
                        confirmInitialize = true
                    } label: {
                        HStack(spacing: 6) {
                            PixelIcon(glyph: .plus, size: 11)
                            Text("Initialize Repository")
                                .font(AngelFont.mono(size: 13, weight: .semibold))
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glassProminent)
                    .disabled(model.isMutating)
                    Button {
                        Task { await model.load() }
                    } label: {
                        HStack(spacing: 6) {
                            PixelIcon(glyph: .refresh, size: 11)
                            Text("Check Again")
                                .font(AngelFont.mono(size: 13, weight: .semibold))
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glass)
                    .disabled(model.isMutating)
                }
                .padding(.top, 6)
            }
            .padding(22)
            .frame(maxWidth: .infinity)
            .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
            .padding(.horizontal, 18)
            .padding(.top, 24)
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

// MARK: - Pixel error banner

/// Pixel-beveled inline refresh error card shared by the Git screens.
struct GitPixelErrorBanner: View {
    let message: String
    let retry: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            PixelIcon(glyph: .warning, size: 12, color: AngelPalette.gold(scheme))
            Text("Couldn't refresh: \(message)")
                .font(AngelFont.mono(size: 11.5))
                .foregroundStyle(AngelPalette.muted(scheme))
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button("Retry", action: retry)
                .font(AngelFont.tag(10))
                .buttonStyle(.plain)
                .foregroundStyle(AngelPalette.lavender(scheme))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.gold(scheme).opacity(0.55),
            corner: 4,
            shadowOffset: 2
        )
    }
}

// MARK: - Pixel change styling

extension GitChangeStyle {
    /// Angelcore palette tint for a Git change kind.
    func angelTint(_ scheme: ColorScheme) -> Color {
        switch self {
        case .modified: return AngelPalette.gold(scheme)
        case .added, .untracked: return AngelPalette.mint(scheme)
        case .deleted, .conflicted: return AngelPalette.crimson(scheme)
        case .renamed, .copied: return AngelPalette.lavender(scheme)
        case .typechange: return AngelPalette.cerulean(scheme)
        case .clean: return AngelPalette.muted(scheme)
        }
    }

    /// Crisp pixel glyph representing the change kind.
    var pixelGlyph: PixelGlyph {
        switch self {
        case .modified: return .edit
        case .added: return .plus
        case .deleted: return .cross
        case .renamed, .copied: return .copy
        case .typechange: return .refresh
        case .untracked: return .file
        case .conflicted: return .warning
        case .clean: return .check
        }
    }

    /// Single-character status badge letter (`M`/`A`/`D`/`?`…).
    var pixelBadgeLabel: String {
        switch self {
        case .modified: return "M"
        case .added: return "A"
        case .deleted: return "D"
        case .renamed: return "R"
        case .copied: return "C"
        case .typechange: return "T"
        case .untracked: return "?"
        case .conflicted: return "!"
        case .clean: return "·"
        }
    }
}

// MARK: - Header

struct RepoHeaderCard: View {
    @ObservedObject var model: GitModel
    let repo: GitRepoStatus
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            headerRow
            headLine
            summaryRow
            actionRow
        }
        .padding(14)
        .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
    }

    private var headerRow: some View {
        HStack(alignment: .top, spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .fill(AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.18 : 0.12))
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .strokeBorder(AngelPalette.lavender(scheme).opacity(0.45), lineWidth: 1)
                PixelIcon(glyph: .gitBranch, size: 20, color: AngelPalette.lavender(scheme))
            }
            .frame(width: 42, height: 42)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 5) {
                Text(repo.name)
                    .font(AngelFont.display(.headline))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .lineLimit(1)
                HStack(spacing: 6) {
                    BranchChip(repo: repo)
                    if let operation = repo.operation {
                        PixelTag(
                            text: operationLabel(operation),
                            glyph: .warning,
                            tint: AngelPalette.gold(scheme)
                        )
                    }
                }
            }
            Spacer(minLength: 0)
            if repo.ahead > 0 || repo.behind > 0 {
                HStack(spacing: 5) {
                    if repo.ahead > 0 {
                        PixelTag(
                            text: "\(repo.ahead)",
                            glyph: .arrowUp,
                            tint: AngelPalette.mint(scheme)
                        )
                    }
                    if repo.behind > 0 {
                        PixelTag(
                            text: "\(repo.behind)",
                            glyph: .arrowDown,
                            tint: AngelPalette.gold(scheme)
                        )
                    }
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(aheadBehindLabel)
            }
        }
    }

    @ViewBuilder private var headLine: some View {
        if let head = repo.head {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(head)
                    .font(AngelFont.mono(size: 11, weight: .semibold))
                    .foregroundStyle(AngelPalette.cerulean(scheme))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(
                        RoundedRectangle(cornerRadius: 2, style: .circular)
                            .fill(AngelPalette.recessed(scheme))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 2, style: .circular)
                            .strokeBorder(AngelPalette.border(scheme), lineWidth: 1)
                    )
                Text(repo.head_subject ?? "No commit message")
                    .font(AngelFont.body(.subheadline))
                    .lineLimit(2)
                    .foregroundStyle(AngelPalette.pearl(scheme))
            }
        } else if repo.unborn {
            HStack(spacing: 6) {
                PixelIcon(glyph: .sparkle, size: 11, color: AngelPalette.lavender(scheme))
                Text("No commits yet — stage files and make the first commit.")
                    .font(AngelFont.mono(size: 12))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
    }

    private var summaryRow: some View {
        HStack(spacing: 7) {
            SummaryPill(
                title: "\(repo.staged) staged",
                glyph: .check,
                tint: AngelPalette.mint(scheme),
                active: repo.staged > 0
            )
            SummaryPill(
                title: "\(repo.changeCount) changes",
                glyph: .edit,
                tint: AngelPalette.gold(scheme),
                active: repo.changeCount > 0
            )
            if repo.conflicted > 0 {
                SummaryPill(
                    title: "\(repo.conflicted) conflicts",
                    glyph: .warning,
                    tint: AngelPalette.crimson(scheme),
                    active: true
                )
            }
        }
    }

    private var actionRow: some View {
        HStack(spacing: 10) {
            NavigationLink {
                GitHistoryScreen(remote: model.remote, workspace: model.workspace)
            } label: {
                HStack(spacing: 6) {
                    PixelIcon(glyph: .refresh, size: 11)
                    Text("History")
                        .font(AngelFont.mono(size: 12, weight: .semibold))
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.glass)
            .navigationLinkIndicatorVisibility(.hidden)

            NavigationLink {
                GitBranchesScreen(remote: model.remote, workspace: model.workspace) {
                    Task { await model.load() }
                }
            } label: {
                HStack(spacing: 6) {
                    PixelIcon(glyph: .gitBranch, size: 11)
                    Text("Branches")
                        .font(AngelFont.mono(size: 12, weight: .semibold))
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.glass)
            .navigationLinkIndicatorVisibility(.hidden)
        }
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
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let tint = AngelPalette.lavender(scheme)
        HStack(spacing: 4) {
            PixelIcon(
                glyph: repo.detached ? .warning : .gitBranch,
                size: 9,
                color: tint
            )
            Text(repo.branchLabel)
                .font(AngelFont.mono(size: 11, weight: .semibold))
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .foregroundStyle(tint)
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(
            RoundedRectangle(cornerRadius: 2, style: .circular)
                .fill(tint.opacity(scheme == .dark ? 0.16 : 0.11))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 2, style: .circular)
                .strokeBorder(tint.opacity(0.42), lineWidth: 1)
        )
        .accessibilityElement(children: .combine)
    }
}

struct SummaryPill: View {
    let title: String
    let glyph: PixelGlyph
    let tint: Color
    let active: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        PixelTag(
            text: title,
            glyph: glyph,
            tint: active ? tint : AngelPalette.muted(scheme)
        )
    }
}

// MARK: - File rows

struct GitFileRow: View {
    let file: GitFileStatus
    let kind: String?
    let stat: GitDiffStat?
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let style = GitChangeStyle(kind: kind)
        let tint = style.angelTint(scheme)
        HStack(spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .fill(tint.opacity(scheme == .dark ? 0.16 : 0.11))
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .strokeBorder(tint.opacity(0.42), lineWidth: 1)
                PixelIcon(glyph: style.pixelGlyph, size: 15, color: tint)
            }
            .frame(width: 32, height: 32)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 3) {
                Text(file.name)
                    .font(AngelFont.mono(size: 14, weight: .medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(AngelPalette.pearl(scheme))
                HStack(spacing: 5) {
                    Text(style.label)
                        .foregroundStyle(tint)
                        .font(AngelFont.tag(9.5))
                        .tracking(0.4)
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
                .font(AngelFont.mono(size: 11))
                .foregroundStyle(AngelPalette.muted(scheme))
            }
            Spacer(minLength: 6)
            VStack(alignment: .trailing, spacing: 4) {
                PixelTag(text: style.pixelBadgeLabel, tint: tint)
                statView
            }
            PixelIcon(glyph: .chevronRight, size: 9, color: AngelPalette.muted(scheme))
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var statView: some View {
        if let stat {
            if stat.binary {
                Text("Binary")
                    .font(AngelFont.tag(9))
                    .foregroundStyle(AngelPalette.muted(scheme))
            } else if stat.additions > 0 || stat.deletions > 0 {
                HStack(spacing: 4) {
                    if stat.additions > 0 {
                        Text("+\(stat.additions)")
                            .foregroundStyle(AngelPalette.mint(scheme))
                    }
                    if stat.deletions > 0 {
                        Text("−\(stat.deletions)")
                            .foregroundStyle(AngelPalette.crimson(scheme))
                    }
                }
                .font(AngelFont.mono(size: 10.5, weight: .medium))
                .lineLimit(1)
            }
        }
    }
}

struct GitCleanRow: View {
    let repo: GitRepoStatus?
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let unborn = repo?.unborn == true
        let tint = unborn ? AngelPalette.lavender(scheme) : AngelPalette.mint(scheme)
        VStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .fill(tint.opacity(scheme == .dark ? 0.16 : 0.11))
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .strokeBorder(tint.opacity(0.42), lineWidth: 1)
                PixelIcon(glyph: unborn ? .sparkle : .check, size: 24, color: tint)
            }
            .frame(width: 52, height: 52)
            .accessibilityHidden(true)
            Text(unborn ? "No Commits Yet" : "Working Tree Clean")
                .font(AngelFont.display(.headline))
                .foregroundStyle(AngelPalette.pearl(scheme))
            Text(message)
                .font(AngelFont.mono(size: 12))
                .foregroundStyle(AngelPalette.muted(scheme))
                .multilineTextAlignment(.center)
                .padding(.horizontal, 12)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 22)
        .padding(.horizontal, 12)
        .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
    }

    private var message: String {
        guard let repo else { return "There's nothing to commit." }
        if repo.unborn {
            return "Stage files to create the first commit on \(repo.branchLabel)."
        }
        return "Nothing to commit on \(repo.branchLabel). Your history is safe."
    }
}
