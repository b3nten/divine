import SwiftUI

/// Coloured unified diff for one file: staged, unstaged or from a commit.
struct GitDiffScreen: View {
    @StateObject private var model: GitDiffModel

    init(
        remote: Remote,
        workspace: Workspace,
        path: String,
        origPath: String? = nil,
        scope: String,
        commit: String? = nil,
        status: String
    ) {
        _model = StateObject(
            wrappedValue: GitDiffModel(
                remote: remote,
                workspace: workspace,
                path: path,
                origPath: origPath,
                scope: scope,
                commit: commit,
                status: status
            )
        )
    }

    var body: some View {
        Group {
            if let diff = model.diff {
                diffBody(diff)
            } else if let error = model.errorMessage {
                errorState(error)
            } else {
                loadingState
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.background)
        .navigationTitle(model.title)
        .navigationSubtitle(Text(model.subtitle))
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
    }

    // MARK: - Body

    private func diffBody(_ diff: GitDiffResponse) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 14) {
                DiffSummaryCard(
                    diff: diff,
                    scopeLabel: model.scopeLabel,
                    path: model.subtitle
                )

                if diff.binary {
                    noticeCard(
                        title: "Binary File",
                        message: diff.note ?? "This file changed, but its contents aren't text.",
                        symbol: "doc.zipper",
                        tint: .secondary
                    )
                } else if diff.hunks.isEmpty {
                    noticeCard(
                        title: emptyTitle(diff),
                        message: diff.note ?? "There are no line changes to show.",
                        symbol: emptySymbol(diff),
                        tint: .secondary
                    )
                } else {
                    ForEach(Array(diff.hunks.enumerated()), id: \.offset) { _, hunk in
                        DiffHunkView(hunk: hunk)
                    }
                }

                if let note = diff.note, !diff.hunks.isEmpty {
                    Label(note, systemImage: "info.circle")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 4)
                }

                if diff.truncated {
                    Label(
                        "This diff was truncated to keep the response small.",
                        systemImage: "scissors"
                    )
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 4)
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
        }
        .refreshable { await model.load() }
    }

    private func emptyTitle(_ diff: GitDiffResponse) -> String {
        switch diff.status {
        case "deleted": return "File Deleted"
        case "renamed", "copied": return "Renamed"
        case "added", "untracked": return "Empty File"
        default: return "No Text Changes"
        }
    }

    private func emptySymbol(_ diff: GitDiffResponse) -> String {
        switch diff.status {
        case "deleted": return "trash"
        case "renamed", "copied": return "arrow.triangle.turn.up.right.circle"
        case "added", "untracked": return "doc"
        default: return "equal.circle"
        }
    }

    private func noticeCard(title: String, message: String, symbol: String, tint: Color) -> some View {
        VStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 30, weight: .semibold))
                .foregroundStyle(tint)
            Text(title)
                .font(.system(.headline, design: .rounded).weight(.semibold))
            Text(message)
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 28)
        .padding(.horizontal, 18)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .strokeBorder(.primary.opacity(0.07))
        )
    }

    // MARK: - States

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Reading diff…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            ContentUnavailableView {
                Label("Couldn't Load Diff", systemImage: "exclamationmark.triangle")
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
        ToolbarItemGroup(placement: .primaryAction) {
            Button {
                Task { await model.load() }
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .disabled(model.isLoading)
            Button {
                GitPasteboard.copy(model.path)
            } label: {
                Label("Copy Path", systemImage: "doc.on.doc")
            }
        }
    }
}

// MARK: - Summary card

struct DiffSummaryCard: View {
    @Environment(\.colorScheme) private var colorScheme
    let diff: GitDiffResponse
    let scopeLabel: String
    let path: String

    var body: some View {
        let style = GitChangeStyle(kind: diff.status)
        HStack(spacing: 11) {
            ZStack {
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(style.tint.opacity(0.15))
                Image(systemName: style.symbol)
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(style.tint)
            }
            .frame(width: 38, height: 38)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text(style.label)
                    .font(.system(.headline, design: .rounded).weight(.semibold))
                Text(path)
                    .font(.system(.caption, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                    .truncationMode(.middle)
            }
            Spacer(minLength: 6)
            VStack(alignment: .trailing, spacing: 2) {
                HStack(spacing: 5) {
                    Text("+\(diff.additions)")
                        .foregroundStyle(GitPalette.add(colorScheme))
                    Text("−\(diff.deletions)")
                        .foregroundStyle(GitPalette.delete(colorScheme))
                }
                .font(.system(.subheadline, design: .monospaced).weight(.semibold))
                Text(scopeLabel)
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(.secondary)
            }
        }
        .padding(14)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(.primary.opacity(0.07))
        )
    }
}

// MARK: - Hunks and lines

struct DiffHunkView: View {
    let hunk: GitHunk

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(hunk.header)
                .font(.system(.caption, design: .monospaced).weight(.semibold))
                .foregroundStyle(.tint)
                .lineLimit(1)
                .truncationMode(.tail)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.accentColor.opacity(0.08))

            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(hunk.lines.enumerated()), id: \.offset) { _, line in
                    DiffLineRow(line: line)
                }
            }
        }
        .background(.regularMaterial)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(.primary.opacity(0.07))
        )
    }
}

struct DiffLineRow: View {
    @Environment(\.colorScheme) private var colorScheme
    let line: GitDiffLine

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            Text(line.old.map(String.init) ?? "")
                .frame(width: 32, alignment: .trailing)
                .foregroundStyle(.secondary)
            Text(line.new.map(String.init) ?? "")
                .frame(width: 32, alignment: .trailing)
                .foregroundStyle(.secondary)
            Text(GitDiffStyle.marker(for: line.kind))
                .frame(width: 20, alignment: .center)
                .foregroundStyle(GitDiffStyle.markerTint(for: line.kind, scheme: colorScheme))
                .fontWeight(.bold)
            Text(line.text.isEmpty ? " " : line.text)
                .foregroundStyle(GitDiffStyle.foreground(for: line.kind, scheme: colorScheme))
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(.system(.caption, design: .monospaced))
        .padding(.vertical, 2)
        .padding(.trailing, 10)
        .background(GitDiffStyle.background(for: line.kind, scheme: colorScheme))
    }
}
