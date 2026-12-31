import SwiftUI

/// Local branches: switch to one or create a new branch from HEAD.
struct GitBranchesScreen: View {
    @StateObject private var model: GitBranchesModel
    @Environment(\.dismiss) private var dismiss
    @State private var pending: BranchAction? = nil
    let onChanged: () -> Void

    init(remote: Remote, workspace: Workspace, onChanged: @escaping () -> Void) {
        self.onChanged = onChanged
        _model = StateObject(wrappedValue: GitBranchesModel(remote: remote, workspace: workspace))
    }

    var body: some View {
        Group {
            if model.branches.isEmpty && model.isLoading {
                loadingState
            } else if model.branches.isEmpty, let error = model.errorMessage {
                errorState(error)
            } else {
                branchList
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.background)
        .navigationTitle("Branches")
        .navigationSubtitle(Text(model.workspace.name))
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
        .alert("Branches", isPresented: alertBinding) {
            Button("OK", role: .cancel) { model.alertMessage = nil }
        } message: {
            Text(model.alertMessage ?? "")
        }
        .confirmationDialog(
            pending?.title ?? "Switch Branch?",
            isPresented: pendingBinding,
            titleVisibility: .visible,
            presenting: pending
        ) { action in
            Button(action.confirmTitle) {
                pending = nil
                Task { await run(action) }
            }
            Button("Cancel", role: .cancel) { pending = nil }
        } message: { action in
            Text(action.message)
        }
    }

    // MARK: - List

    private var branchList: some View {
        List {
            if let error = model.errorMessage {
                Section {
                    GitErrorBanner(message: error) {
                        Task { await model.load() }
                    }
                }
            }

            Section {
                ForEach(model.branches) { branch in
                    if branch.current {
                        BranchRow(branch: branch)
                    } else {
                        Button {
                            pending = BranchAction(kind: .existing, name: branch.name)
                        } label: {
                            BranchRow(branch: branch)
                        }
                        .buttonStyle(.plain)
                        .disabled(model.isSwitching)
                    }
                }
            } header: {
                Text("Local Branches")
            } footer: {
                Text("Tap a branch to switch to it. Remote branches aren't listed here.")
            }

            Section {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        Image(systemName: "plus.circle.fill")
                            .foregroundStyle(.tint)
                        TextField("New branch name", text: $model.newName)
                            .font(.system(.body, design: .rounded))
                            .gitBranchNameEntry()
                            .disabled(model.isSwitching)
                            .onSubmit { requestCreate() }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(.primary.opacity(0.07))
                    )

                    Button {
                        requestCreate()
                    } label: {
                        HStack(spacing: 8) {
                            if model.isSwitching {
                                ProgressView()
                                    .controlSize(.small)
                            } else {
                                Image(systemName: "arrow.triangle.branch")
                            }
                            Text("Create Branch & Switch")
                                .font(.system(.subheadline, design: .rounded).weight(.semibold))
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glassProminent)
                    .disabled(!canCreate || model.isSwitching)
                }
                .padding(.vertical, 4)
            } header: {
                Text("New Branch")
            } footer: {
                Text("The new branch starts at the current HEAD.")
            }
        }
        .refreshable { await model.load() }
    }

    // MARK: - States

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Reading branches…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            ContentUnavailableView {
                Label("Couldn't Load Branches", systemImage: "exclamationmark.triangle")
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
            .disabled(model.isLoading || model.isSwitching)
        }
    }

    // MARK: - Actions

    private var canCreate: Bool {
        !model.newName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func requestCreate() {
        let name = model.newName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        pending = BranchAction(kind: .create, name: name)
    }

    private func run(_ action: BranchAction) async {
        let switched: Bool
        switch action.kind {
        case .existing:
            switched = await model.switchTo(named: action.name)
        case .create:
            switched = await model.createBranch(named: action.name)
        }
        if switched {
            onChanged()
            dismiss()
        }
    }

    private var alertBinding: Binding<Bool> {
        Binding(
            get: { model.alertMessage != nil },
            set: { if !$0 { model.alertMessage = nil } }
        )
    }

    private var pendingBinding: Binding<Bool> {
        Binding(
            get: { pending != nil },
            set: { if !$0 { pending = nil } }
        )
    }
}

private struct BranchAction: Identifiable {
    enum Kind {
        case existing
        case create
    }

    let id = UUID()
    let kind: Kind
    let name: String

    var title: String {
        kind == .create ? "Create Branch & Switch?" : "Switch Branch?"
    }

    var confirmTitle: String {
        kind == .create ? "Create & Switch" : "Switch Branch"
    }

    var message: String {
        switch kind {
        case .existing:
            return "Switches to “\(name)”. Uncommitted changes may prevent switching or carry over to the branch."
        case .create:
            return "Creates “\(name)” at the current HEAD and switches to it. Uncommitted changes may prevent switching or carry over."
        }
    }
}

struct BranchRow: View {
    let branch: GitBranch

    var body: some View {
        HStack(spacing: 12) {
            ZStack {
                Circle()
                    .fill(branch.current ? Color.accentColor.opacity(0.16) : Color.secondary.opacity(0.12))
                Image(systemName: branch.current ? "checkmark" : "arrow.triangle.branch")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(branch.current ? Color.accentColor : Color.secondary)
            }
            .frame(width: 34, height: 34)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(branch.name)
                        .font(.system(.body, design: .rounded).weight(branch.current ? .semibold : .regular))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .foregroundStyle(.primary)
                    if branch.current {
                        Text("Current")
                            .font(.system(.caption2, design: .rounded).weight(.bold))
                            .foregroundStyle(.tint)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(Color.accentColor.opacity(0.14), in: Capsule())
                    }
                }
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 6)
            Text(branch.head)
                .font(.system(.caption, design: .monospaced).weight(.medium))
                .foregroundStyle(.secondary)
            if !branch.current {
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.tertiary)
            }
        }
        .padding(.vertical, 3)
        .contentShape(Rectangle())
    }

    private var detail: String {
        var parts: [String] = []
        if let upstream = branch.upstream, !upstream.isEmpty {
            parts.append(upstream)
            if let track = branch.track, !track.isEmpty {
                parts.append(track)
            }
        }
        parts.append(branch.subject.isEmpty ? "No commits yet" : branch.subject)
        return parts.joined(separator: " · ")
    }
}

private extension View {
    @ViewBuilder func gitBranchNameEntry() -> some View {
        #if os(iOS)
        self
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
        #else
        self.autocorrectionDisabled()
        #endif
    }
}
