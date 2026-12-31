import SwiftUI

/// Recent commits for the workspace, newest first, with paging.
struct GitHistoryScreen: View {
    @StateObject private var model: GitHistoryModel

    init(remote: Remote, workspace: Workspace) {
        _model = StateObject(wrappedValue: GitHistoryModel(remote: remote, workspace: workspace))
    }

    var body: some View {
        Group {
            if model.commits.isEmpty && model.isLoading {
                loadingState
            } else if model.commits.isEmpty, let error = model.errorMessage {
                errorState(error)
            } else if model.commits.isEmpty {
                emptyState
            } else {
                historyList
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.background)
        .navigationTitle("History")
        .navigationSubtitle(Text(model.workspace.name))
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
    }

    private var historyList: some View {
        List {
            if let error = model.errorMessage {
                Section {
                    GitErrorBanner(message: error) {
                        Task { await model.load() }
                    }
                }
            }
            Section {
                ForEach(model.commits) { commit in
                    NavigationLink {
                        GitCommitDetailScreen(
                            remote: model.remote,
                            workspace: model.workspace,
                            hash: commit.hash,
                            short: commit.short,
                            fallback: commit
                        )
                    } label: {
                        CommitRow(commit: commit)
                    }
                    .task { await model.loadMoreIfNeeded(after: commit) }
                }
                if model.hasMore {
                    HStack {
                        Spacer()
                        if model.isLoadingMore {
                            ProgressView()
                                .controlSize(.small)
                        } else {
                            Button("Load More") {
                                Task { await model.loadMore() }
                            }
                            .buttonStyle(.glass)
                            .controlSize(.small)
                        }
                        Spacer()
                    }
                    .padding(.vertical, 4)
                }
            } footer: {
                Text(footerText)
            }
        }
        .refreshable { await model.load() }
    }

    private var footerText: String {
        let count = model.commits.count
        let noun = count == 1 ? "commit" : "commits"
        return model.hasMore ? "Showing \(count) \(noun)." : "\(count) \(noun)"
    }

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Reading history…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var emptyState: some View {
        ScrollView {
            ContentUnavailableView {
                Label("No Commits Yet", systemImage: "clock.arrow.circlepath")
            } description: {
                Text("Stage some files and make the first commit to start the history.")
            }
            .padding(.top, 56)
        }
        .refreshable { await model.load() }
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            ContentUnavailableView {
                Label("Couldn't Load History", systemImage: "exclamationmark.triangle")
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

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Button {
                Task { await model.load() }
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .disabled(model.isLoading)
        }
    }
}

// MARK: - Rows

struct CommitRow: View {
    let commit: GitCommit

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .top, spacing: 7) {
                if commit.hasHead {
                    Image(systemName: "arrow.triangle.branch")
                        .font(.caption.weight(.bold))
                        .foregroundStyle(.tint)
                        .padding(.top, 2)
                        .accessibilityHidden(true)
                }
                Text(commit.subject.isEmpty ? "Untitled commit" : commit.subject)
                    .font(.system(.body, design: .rounded).weight(.medium))
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                    .foregroundStyle(.primary)
            }
            if !commit.refs.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 5) {
                        ForEach(commit.refs, id: \.self) { ref in
                            GitRefChip(text: ref, highlighted: ref.hasPrefix("HEAD"))
                        }
                    }
                }
            }
            HStack(spacing: 6) {
                Text(commit.short)
                    .font(.system(.caption, design: .monospaced).weight(.semibold))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .background(.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                Text(commit.author)
                    .lineLimit(1)
                Text("·")
                Text(commit.dateValue.formatted(.relative(presentation: .named)))
                    .lineLimit(1)
                if commit.isMerge {
                    Label("Merge", systemImage: "arrow.triangle.merge")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.purple)
                }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        }
        .padding(.vertical, 3)
    }
}

// MARK: - Commit detail

struct GitCommitDetailScreen: View {
    @StateObject private var model: GitCommitDetailModel

    init(
        remote: Remote,
        workspace: Workspace,
        hash: String,
        short: String,
        fallback: GitCommit? = nil
    ) {
        _model = StateObject(
            wrappedValue: GitCommitDetailModel(
                remote: remote,
                workspace: workspace,
                hash: hash,
                short: short,
                fallback: fallback
            )
        )
    }

    var body: some View {
        Group {
            if let detail = model.detail {
                detailBody(detail)
            } else if let error = model.errorMessage {
                errorState(error)
            } else {
                loadingState
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.background)
        .navigationTitle(model.short.isEmpty ? "Commit" : model.short)
        .navigationSubtitle(Text(model.workspace.name))
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
    }

    private func detailBody(_ detail: GitCommitDetail) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 16) {
                commitCard(detail)
                filesCard(detail)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
        }
        .refreshable { await model.load() }
    }

    private func commitCard(_ detail: GitCommitDetail) -> some View {
        let commit = detail.commit
        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 11, style: .continuous)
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
                    Image(systemName: commit.isMerge ? "arrow.triangle.merge" : "checkmark.circle.fill")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(.white)
                }
                .frame(width: 40, height: 40)
                .accessibilityHidden(true)

                VStack(alignment: .leading, spacing: 3) {
                    Text(commit.subject.isEmpty ? "Untitled commit" : commit.subject)
                        .font(.system(.title3, design: .rounded).weight(.semibold))
                        .fixedSize(horizontal: false, vertical: true)
                    if !detail.body.isEmpty {
                        Text(detail.body)
                            .font(.system(.footnote, design: .rounded))
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }

            if !commit.refs.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 5) {
                        ForEach(commit.refs, id: \.self) { ref in
                            GitRefChip(text: ref, highlighted: ref.hasPrefix("HEAD"))
                        }
                    }
                }
            }

            Divider().opacity(0.5)

            VStack(alignment: .leading, spacing: 8) {
                detailRow(label: "Author", value: commit.author, detail: commit.email)
                detailRow(
                    label: "Date",
                    value: commit.dateValue.formatted(
                        .dateTime.year().month(.abbreviated).day().hour().minute()
                    )
                )
                detailRow(label: "Commit", value: commit.hash, monospaced: true)
                if commit.isMerge {
                    detailRow(
                        label: "Parents",
                        value: commit.parents.map { String($0.prefix(7)) }.joined(separator: "  "),
                        monospaced: true
                    )
                }
            }
        }
        .padding(16)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .strokeBorder(.primary.opacity(0.07))
        )
    }

    private func detailRow(
        label: String,
        value: String,
        detail: String? = nil,
        monospaced: Bool = false
    ) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(.caption)
                .foregroundStyle(.secondary)
                .frame(width: 54, alignment: .leading)
            VStack(alignment: .leading, spacing: 1) {
                Text(value)
                    .font(
                        monospaced
                            ? .system(.caption, design: .monospaced)
                            : .system(.subheadline, design: .rounded)
                    )
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                if let detail, !detail.isEmpty {
                    Text(detail)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                }
            }
            Spacer(minLength: 0)
        }
    }

    private func filesCard(_ detail: GitCommitDetail) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text("Changed Files")
                    .font(.system(.headline, design: .rounded).weight(.semibold))
                Text("\(detail.files.count)")
                    .font(.system(.caption2, design: .rounded).weight(.bold))
                    .foregroundStyle(.tint)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color.accentColor.opacity(0.14), in: Capsule())
                Spacer(minLength: 0)
            }

            if detail.files.isEmpty {
                Text("This commit doesn't change any files.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 8)
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(detail.files.enumerated()), id: \.offset) { index, file in
                        NavigationLink {
                            GitDiffScreen(
                                remote: model.remote,
                                workspace: model.workspace,
                                path: file.path,
                                origPath: file.orig_path,
                                scope: "commit",
                                commit: detail.commit.hash,
                                status: file.status
                            )
                        } label: {
                            CommitFileRow(file: file)
                        }
                        .buttonStyle(.plain)
                        if index < detail.files.count - 1 {
                            Divider()
                                .opacity(0.5)
                                .padding(.leading, 54)
                        }
                    }
                }
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(.primary.opacity(0.07))
                )
            }

            if detail.truncated {
                Text("Only the first \(detail.files.count) changed files are shown.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Reading commit…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            ContentUnavailableView {
                Label("Couldn't Load Commit", systemImage: "exclamationmark.triangle")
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

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Button {
                GitPasteboard.copy(model.detail?.commit.hash ?? model.hash)
            } label: {
                Label("Copy Hash", systemImage: "doc.on.doc")
            }
        }
    }
}

struct CommitFileRow: View {
    @Environment(\.colorScheme) private var colorScheme
    let file: GitCommitFile

    var body: some View {
        let style = GitChangeStyle(kind: file.status)
        HStack(spacing: 11) {
            GitChangeBadge(style: style)
            VStack(alignment: .leading, spacing: 2) {
                Text(file.name)
                    .font(.system(.subheadline, design: .rounded))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(.primary)
                if let orig = file.orig_path, !orig.isEmpty {
                    Text("from \(orig)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                } else if !file.directory.isEmpty {
                    Text(file.directory)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            Spacer(minLength: 6)
            if file.binary {
                Text("Binary")
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(.secondary)
            } else {
                HStack(spacing: 4) {
                    if file.additions > 0 {
                        Text("+\(file.additions)")
                            .foregroundStyle(GitPalette.add(colorScheme))
                    }
                    if file.deletions > 0 {
                        Text("−\(file.deletions)")
                            .foregroundStyle(GitPalette.delete(colorScheme))
                    }
                }
                .font(.system(.caption, design: .monospaced).weight(.medium))
            }
            Image(systemName: "chevron.right")
                .font(.caption2.weight(.semibold))
                .foregroundStyle(.tertiary)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .contentShape(Rectangle())
    }
}
