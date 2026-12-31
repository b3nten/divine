import SwiftUI

/// Commit composer: message, staged summary and optional amend. Pushed onto
/// the same NavigationStack as the Git tab.
struct GitCommitScreen: View {
    @StateObject private var model: GitCommitModel
    @Environment(\.dismiss) private var dismiss
    @State private var confirmAmend = false
    let onCommitted: () -> Void

    init(remote: Remote, workspace: Workspace, onCommitted: @escaping () -> Void) {
        self.onCommitted = onCommitted
        _model = StateObject(wrappedValue: GitCommitModel(remote: remote, workspace: workspace))
    }

    var body: some View {
        Group {
            if let report = model.report {
                if report.is_repo {
                    composer(report)
                } else {
                    ContentUnavailableView(
                        "Not a Git Repository",
                        systemImage: "arrow.triangle.branch",
                        description: Text(report.message ?? "This folder isn't a Git repository yet.")
                    )
                }
            } else if let error = model.errorMessage {
                errorState(error)
            } else {
                loadingState
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.background)
        .navigationTitle("Commit")
        .navigationSubtitle(Text(model.repo?.branchLabel ?? model.workspace.name))
        .toolbarTitleDisplayMode(.inline)
        .task { await model.loadIfNeeded() }
        .alert("Couldn't Commit", isPresented: alertBinding) {
            Button("OK", role: .cancel) { model.alertMessage = nil }
        } message: {
            Text(model.alertMessage ?? "")
        }
        .confirmationDialog(
            "Amend Last Commit?",
            isPresented: $confirmAmend,
            titleVisibility: .visible
        ) {
            Button("Amend Commit", role: .destructive) { submit() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(amendMessage)
        }
    }

    // MARK: - Composer

    private func composer(_ report: GitStatusReport) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                if let repo = report.repo, repo.unborn {
                    infoBanner(
                        title: "First Commit",
                        message: "This will create the first commit on \(repo.branchLabel).",
                        symbol: "sparkles",
                        tint: .accentColor
                    )
                }

                VStack(alignment: .leading, spacing: 8) {
                    Text("Commit Message")
                        .font(.system(.subheadline, design: .rounded).weight(.semibold))
                        .foregroundStyle(.secondary)
                    TextEditor(text: $model.message)
                        .font(.system(.body, design: .rounded))
                        .frame(minHeight: 132)
                        .scrollContentBackground(.hidden)
                        .padding(10)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 16, style: .continuous)
                                .strokeBorder(.primary.opacity(0.08))
                        )
                        .disabled(model.isSubmitting)
                        .gitMessageEntry()
                }

                stagedSection

                if model.unstagedCount > 0 {
                    infoBanner(
                        title: "Unstaged Changes",
                        message: "\(model.unstagedCount) \(model.unstagedCount == 1 ? "change stays" : "changes stay") uncommitted. Only staged changes are included in this commit.",
                        symbol: "info.circle",
                        tint: .orange
                    )
                }

                Toggle(isOn: $model.amend) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Amend Previous Commit")
                            .font(.system(.subheadline, design: .rounded).weight(.semibold))
                        if let repo = report.repo, let head = repo.head {
                            Text("Rewrites \(head) · \(repo.head_subject ?? "No commit message")")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(2)
                        } else if report.repo?.unborn == true {
                            Text("There's no previous commit to amend yet.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .tint(.accentColor)
                .disabled(model.isSubmitting || report.repo?.unborn == true)
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(.primary.opacity(0.07))
                )
            }
            .padding(16)
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            Button {
                if model.amend {
                    confirmAmend = true
                } else {
                    submit()
                }
            } label: {
                HStack(spacing: 8) {
                    if model.isSubmitting {
                        ProgressView()
                            .controlSize(.small)
                            .tint(.white)
                    } else {
                        Image(systemName: "checkmark.circle.fill")
                    }
                    Text(commitButtonTitle)
                        .font(.system(.body, design: .rounded).weight(.semibold))
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.glassProminent)
            .controlSize(.large)
            .disabled(!model.canCommit)
            .padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, 6)
        }
    }

    private var stagedSection: some View {
        let staged = model.stagedFiles
        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text("Staged Changes")
                    .font(.system(.subheadline, design: .rounded).weight(.semibold))
                    .foregroundStyle(.secondary)
                Text("\(staged.count)")
                    .font(.system(.caption2, design: .rounded).weight(.bold))
                    .foregroundStyle(.green)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color.green.opacity(0.15), in: Capsule())
                Spacer(minLength: 6)
                if model.unstagedCount > 0 {
                    Button {
                        Task { await model.stageAll() }
                    } label: {
                        if model.isStagingAll {
                            ProgressView()
                                .controlSize(.small)
                        } else {
                            Label("Stage All", systemImage: "plus.circle")
                        }
                    }
                    .font(.system(.footnote, design: .rounded).weight(.semibold))
                    .buttonStyle(.glass)
                    .controlSize(.small)
                    .disabled(model.isStagingAll || model.isSubmitting)
                }
            }

            if staged.isEmpty {
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "tray")
                        .foregroundStyle(.secondary)
                    Text(emptyStagedMessage)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(.primary.opacity(0.07))
                )
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(staged.enumerated()), id: \.offset) { index, file in
                        stagedRow(file)
                        if index < staged.count - 1 {
                            Divider()
                                .opacity(0.5)
                                .padding(.leading, 46)
                        }
                    }
                }
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(.primary.opacity(0.07))
                )
            }
        }
    }

    private func stagedRow(_ file: GitFileStatus) -> some View {
        let style = GitChangeStyle(kind: file.staged)
        return HStack(spacing: 10) {
            Image(systemName: style.symbol)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(style.tint)
                .frame(width: 22)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(file.name)
                    .font(.system(.subheadline, design: .rounded))
                    .lineLimit(1)
                    .truncationMode(.middle)
                if !file.directory.isEmpty {
                    Text(file.directory)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            Spacer(minLength: 6)
            GitStatLabel(stat: file.staged_stat)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
    }

    private func infoBanner(title: String, message: String, symbol: String, tint: Color) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: symbol)
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(tint)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(.subheadline, design: .rounded).weight(.semibold))
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(12)
        .background(tint.opacity(0.10), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(tint.opacity(0.22))
        )
    }

    // MARK: - States

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Reading staged changes…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ContentUnavailableView {
            Label("Couldn't Load Staged Changes", systemImage: "exclamationmark.triangle")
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
    }

    // MARK: - Actions

    private func submit() {
        guard model.canCommit else { return }
        Task {
            if await model.commit() {
                onCommitted()
                dismiss()
            }
        }
    }

    private var commitButtonTitle: String {
        if model.isSubmitting { return "Committing…" }
        if model.amend { return "Amend Commit" }
        let count = model.stagedFiles.count
        if count == 0 { return "Commit" }
        return count == 1 ? "Commit 1 File" : "Commit \(count) Files"
    }

    private var emptyStagedMessage: String {
        if model.unstagedCount > 0 {
            return "Nothing is staged yet. Use Stage All to include every change."
        }
        return "Nothing is staged and the working tree is clean."
    }

    private var amendMessage: String {
        guard let repo = model.repo, let head = repo.head else {
            return "This replaces the previous commit."
        }
        return "This replaces the previous commit \(head) “\(repo.head_subject ?? "")”. It can't be undone from here."
    }

    private var alertBinding: Binding<Bool> {
        Binding(
            get: { model.alertMessage != nil },
            set: { if !$0 { model.alertMessage = nil } }
        )
    }
}

private extension View {
    @ViewBuilder func gitMessageEntry() -> some View {
        #if os(iOS)
        self.textInputAutocapitalization(.sentences)
        #else
        self
        #endif
    }
}
