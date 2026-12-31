import SwiftUI

/// Recent commits for the workspace, newest first, with paging.
struct GitHistoryScreen: View {
    @StateObject private var model: GitHistoryModel
    @Environment(\.colorScheme) private var scheme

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
        .background(AngelPalette.canvas(scheme))
        .navigationTitle("History")
        .navigationSubtitle(Text(model.workspace.name))
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
    }

    private var historyList: some View {
        List {
            if let error = model.errorMessage {
                GitPixelErrorBanner(message: error) {
                    Task { await model.load() }
                }
                .pixelPlainRow()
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
                    .navigationLinkIndicatorVisibility(.hidden)
                    .pixelListRow()
                    .task { await model.loadMoreIfNeeded(after: commit) }
                }
                if model.hasMore {
                    HStack {
                        Spacer()
                        if model.isLoadingMore {
                            HStack(spacing: 6) {
                                PixelSpinner(size: 14)
                                Text("Loading more…")
                                    .font(AngelFont.mono(size: 11))
                                    .foregroundStyle(AngelPalette.muted(scheme))
                            }
                        } else {
                            Button {
                                Task { await model.loadMore() }
                            } label: {
                                HStack(spacing: 5) {
                                    PixelIcon(glyph: .refresh, size: 10)
                                    Text("Load More")
                                        .font(AngelFont.mono(size: 12, weight: .semibold))
                                }
                            }
                            .buttonStyle(.glass)
                            .controlSize(.small)
                        }
                        Spacer()
                    }
                    .padding(.vertical, 2)
                    .pixelListRow(verticalPadding: 8)
                }
            } header: {
                PixelListSectionHeader(
                    title: "Recent Commits",
                    glyph: .star4,
                    count: model.commits.count,
                    tint: AngelPalette.lavender(scheme)
                )
            } footer: {
                PixelListFooter(text: footerText)
            }
        }
        .pixelListCanvas()
        .refreshable { await model.load() }
    }

    private var footerText: String {
        let count = model.commits.count
        let noun = count == 1 ? "commit" : "commits"
        return model.hasMore ? "Showing \(count) \(noun)." : "\(count) \(noun)"
    }

    private var loadingState: some View {
        VStack(spacing: 12) {
            PixelSpinner(size: 18)
            HStack(spacing: 6) {
                PixelIcon(glyph: .refresh, size: 11, color: AngelPalette.lavender(scheme))
                Text("Reading history…")
                    .font(AngelFont.mono(size: 12, weight: .medium))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var emptyState: some View {
        ScrollView {
            VStack(spacing: 12) {
                PixelIcon(glyph: .gitBranch, size: 32, color: AngelPalette.lavender(scheme))
                Text("No Commits Yet")
                    .font(AngelFont.display(.headline))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                Text("Stage some files and make the first commit to start the history.")
                    .font(AngelFont.mono(size: 12))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(20)
            .frame(maxWidth: .infinity)
            .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
            .padding(.horizontal, 18)
            .padding(.top, 56)
        }
        .refreshable { await model.load() }
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            VStack(spacing: 12) {
                PixelIcon(glyph: .warning, size: 32, color: AngelPalette.crimson(scheme))
                Text("Couldn't Load History")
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

/// Crisp pixel-tag branch/tag/remote decoration from `git log`.
private struct CommitRefChip: View {
    let text: String
    var highlighted = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let tint = highlighted
            ? AngelPalette.lavender(scheme)
            : AngelPalette.cerulean(scheme)
        Text(label)
            .font(AngelFont.tag(9.5))
            .tracking(0.4)
            .foregroundStyle(tint)
            .padding(.horizontal, 6)
            .padding(.vertical, 2.5)
            .background(
                RoundedRectangle(cornerRadius: 2, style: .circular)
                    .fill(tint.opacity(scheme == .dark ? 0.16 : 0.11))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 2, style: .circular)
                    .strokeBorder(tint.opacity(0.42), lineWidth: 1)
            )
            .lineLimit(1)
    }

    private var label: String {
        text.replacingOccurrences(of: " -> ", with: " → ")
    }
}

struct CommitRow: View {
    let commit: GitCommit
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .top, spacing: 7) {
                    if commit.hasHead {
                        PixelIcon(glyph: .gitBranch, size: 11, color: AngelPalette.lavender(scheme))
                            .padding(.top, 2)
                    }
                    Text(commit.subject.isEmpty ? "Untitled commit" : commit.subject)
                        .font(AngelFont.mono(size: 13.5, weight: .medium))
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                        .foregroundStyle(AngelPalette.pearl(scheme))
                }
                if !commit.refs.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 5) {
                            ForEach(commit.refs, id: \.self) { ref in
                                CommitRefChip(text: ref, highlighted: ref.hasPrefix("HEAD"))
                            }
                        }
                    }
                }
                HStack(spacing: 6) {
                    PixelTag(text: commit.short, tint: AngelPalette.cerulean(scheme))
                    Text(commit.author)
                        .lineLimit(1)
                    Text("·")
                    Text(commit.dateValue.formatted(.relative(presentation: .named)))
                        .lineLimit(1)
                    if commit.isMerge {
                        PixelTag(
                            text: "Merge",
                            glyph: .gitBranch,
                            tint: AngelPalette.lavender(scheme)
                        )
                    }
                }
                .font(AngelFont.mono(size: 11))
                .foregroundStyle(AngelPalette.muted(scheme))
            }
            Spacer(minLength: 4)
            PixelIcon(glyph: .chevronRight, size: 9, color: AngelPalette.muted(scheme))
                .padding(.top, 3)
        }
        .accessibilityElement(children: .combine)
    }
}

// MARK: - Commit detail

struct GitCommitDetailScreen: View {
    @StateObject private var model: GitCommitDetailModel
    @Environment(\.colorScheme) private var scheme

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
        .background(AngelPalette.canvas(scheme))
        .navigationTitle(model.short.isEmpty ? "Commit" : model.short)
        .navigationSubtitle(Text(model.workspace.name))
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
    }

    private func detailBody(_ detail: GitCommitDetail) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                commitCard(detail)
                filesCard(detail)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
        }
        .refreshable { await model.load() }
    }

    private func commitCard(_ detail: GitCommitDetail) -> some View {
        let commit = detail.commit
        let accent = commit.isMerge
            ? AngelPalette.lavender(scheme)
            : AngelPalette.mint(scheme)
        return VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 4, style: .circular)
                        .fill(accent.opacity(scheme == .dark ? 0.16 : 0.11))
                    RoundedRectangle(cornerRadius: 4, style: .circular)
                        .strokeBorder(accent.opacity(0.42), lineWidth: 1)
                    PixelIcon(
                        glyph: commit.isMerge ? .gitBranch : .check,
                        size: 18,
                        color: accent
                    )
                }
                .frame(width: 40, height: 40)
                .accessibilityHidden(true)

                VStack(alignment: .leading, spacing: 3) {
                    Text(commit.subject.isEmpty ? "Untitled commit" : commit.subject)
                        .font(AngelFont.display(.title3))
                        .foregroundStyle(AngelPalette.pearl(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                    if !detail.body.isEmpty {
                        Text(detail.body)
                            .font(AngelFont.body(.footnote))
                            .foregroundStyle(AngelPalette.muted(scheme))
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }

            if !commit.refs.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 5) {
                        ForEach(commit.refs, id: \.self) { ref in
                            CommitRefChip(text: ref, highlighted: ref.hasPrefix("HEAD"))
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
        .padding(14)
        .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
    }

    private func detailRow(
        label: String,
        value: String,
        detail: String? = nil,
        monospaced: Bool = false
    ) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(AngelFont.tag(9.5))
                .tracking(0.6)
                .foregroundStyle(AngelPalette.muted(scheme))
                .frame(width: 54, alignment: .leading)
            VStack(alignment: .leading, spacing: 1) {
                Text(value)
                    .font(
                        monospaced
                            ? AngelFont.mono(.caption)
                            : AngelFont.body(.subheadline)
                    )
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                if let detail, !detail.isEmpty {
                    Text(detail)
                        .font(AngelFont.mono(size: 11))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .textSelection(.enabled)
                }
            }
            Spacer(minLength: 0)
        }
    }

    private func filesCard(_ detail: GitCommitDetail) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                PixelIcon(glyph: .file, size: 11, color: AngelPalette.lavender(scheme))
                Text("Changed Files")
                    .font(AngelFont.display(.headline))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                PixelTag(text: "\(detail.files.count)", tint: AngelPalette.lavender(scheme))
                Spacer(minLength: 0)
            }

            if detail.files.isEmpty {
                Text("This commit doesn't change any files.")
                    .font(AngelFont.mono(size: 12))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .padding(.vertical, 8)
            } else {
                VStack(spacing: 6) {
                    ForEach(detail.files) { file in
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
                        .navigationLinkIndicatorVisibility(.hidden)
                        .pixelPanel(
                            fill: AngelPalette.surface(scheme),
                            border: AngelPalette.border(scheme)
                        )
                    }
                }
            }

            if detail.truncated {
                PixelListFooter(text: "Only the first \(detail.files.count) changed files are shown.")
            }
        }
    }

    private var loadingState: some View {
        VStack(spacing: 12) {
            PixelSpinner(size: 18)
            HStack(spacing: 6) {
                PixelIcon(glyph: .sparkle, size: 11, color: AngelPalette.lavender(scheme))
                Text("Reading commit…")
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
                Text("Couldn't Load Commit")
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
        let tint = style.angelTint(colorScheme)
        HStack(spacing: 11) {
            PixelTag(text: style.pixelBadgeLabel, tint: tint)
            VStack(alignment: .leading, spacing: 2) {
                Text(file.name)
                    .font(AngelFont.mono(size: 13.5, weight: .medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(AngelPalette.pearl(colorScheme))
                if let orig = file.orig_path, !orig.isEmpty {
                    Text("from \(orig)")
                        .font(AngelFont.mono(size: 11))
                        .foregroundStyle(AngelPalette.muted(colorScheme))
                        .lineLimit(1)
                        .truncationMode(.middle)
                } else if !file.directory.isEmpty {
                    Text(file.directory)
                        .font(AngelFont.mono(size: 11))
                        .foregroundStyle(AngelPalette.muted(colorScheme))
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            Spacer(minLength: 6)
            if file.binary {
                PixelTag(text: "Binary", tint: AngelPalette.muted(colorScheme))
            } else {
                HStack(spacing: 4) {
                    if file.additions > 0 {
                        Text("+\(file.additions)")
                            .foregroundStyle(AngelPalette.mint(colorScheme))
                    }
                    if file.deletions > 0 {
                        Text("−\(file.deletions)")
                            .foregroundStyle(AngelPalette.crimson(colorScheme))
                    }
                }
                .font(AngelFont.mono(size: 11, weight: .medium))
            }
            PixelIcon(
                glyph: .chevronRight,
                size: 9,
                color: AngelPalette.muted(colorScheme)
            )
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .contentShape(Rectangle())
    }
}
