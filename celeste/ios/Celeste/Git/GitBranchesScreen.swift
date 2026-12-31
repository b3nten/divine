import SwiftUI

/// Local branches: switch to one or create a new branch from HEAD.
struct GitBranchesScreen: View {
    @StateObject private var model: GitBranchesModel
    @Environment(\.colorScheme) private var scheme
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
        .background(AngelPalette.canvas(scheme))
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
                GitPixelErrorBanner(message: error) {
                    Task { await model.load() }
                }
                .pixelPlainRow()
            }

            Section {
                ForEach(model.branches) { branch in
                    if branch.current {
                        BranchRow(branch: branch)
                            .pixelListRow(
                                border: AngelPalette.lavender(scheme).opacity(0.55)
                            )
                    } else {
                        Button {
                            pending = BranchAction(kind: .existing, name: branch.name)
                        } label: {
                            BranchRow(branch: branch, showsDisclosure: true)
                        }
                        .buttonStyle(.plain)
                        .disabled(model.isSwitching)
                        .pixelListRow()
                    }
                }
            } header: {
                PixelListSectionHeader(
                    title: "Local Branches",
                    glyph: .gitBranch,
                    count: model.branches.count,
                    tint: AngelPalette.lavender(scheme)
                )
            } footer: {
                PixelListFooter(text: "Tap a branch to switch to it. Remote branches aren't listed here.")
            }

            Section {
                BranchCreateCard(model: model, canCreate: canCreate) {
                    requestCreate()
                }
                .pixelPlainRow()
            } header: {
                PixelListSectionHeader(
                    title: "New Branch",
                    glyph: .plus,
                    tint: AngelPalette.mint(scheme)
                )
            } footer: {
                PixelListFooter(text: "The new branch starts at the current HEAD.")
            }
        }
        .pixelListCanvas()
        .refreshable { await model.load() }
    }

    // MARK: - States

    private var loadingState: some View {
        VStack(spacing: 12) {
            PixelSpinner(size: 18)
            HStack(spacing: 6) {
                PixelIcon(glyph: .gitBranch, size: 11, color: AngelPalette.lavender(scheme))
                Text("Reading branches…")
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
                Text("Couldn't Load Branches")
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

/// Pixel-beveled card for naming and creating a new branch.
private struct BranchCreateCard: View {
    @ObservedObject var model: GitBranchesModel
    let canCreate: Bool
    let create: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                PixelIcon(glyph: .plus, size: 12, color: AngelPalette.mint(scheme))
                TextField("New branch name", text: $model.newName)
                    .font(AngelFont.mono(size: 14))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .gitBranchNameEntry()
                    .disabled(model.isSwitching)
                    .onSubmit { create() }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .background(
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .fill(AngelPalette.recessed(scheme))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .strokeBorder(AngelPalette.border(scheme), lineWidth: 1)
            )

            Button {
                create()
            } label: {
                HStack(spacing: 8) {
                    if model.isSwitching {
                        PixelSpinner(size: 12)
                    } else {
                        PixelIcon(glyph: .gitBranch, size: 12)
                    }
                    Text("Create Branch & Switch")
                        .font(AngelFont.mono(size: 13, weight: .semibold))
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.glassProminent)
            .disabled(!canCreate || model.isSwitching)
        }
        .padding(12)
        .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
    }
}

struct BranchRow: View {
    let branch: GitBranch
    var showsDisclosure: Bool = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let tint = branch.current
            ? AngelPalette.lavender(scheme)
            : AngelPalette.muted(scheme)
        HStack(spacing: 12) {
            ZStack {
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .fill(tint.opacity(scheme == .dark ? 0.16 : 0.11))
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .strokeBorder(tint.opacity(0.42), lineWidth: 1)
                PixelIcon(
                    glyph: branch.current ? .check : .gitBranch,
                    size: 14,
                    color: tint
                )
            }
            .frame(width: 32, height: 32)
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(branch.name)
                        .font(
                            AngelFont.mono(
                                size: 14,
                                weight: branch.current ? .semibold : .regular
                            )
                        )
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .foregroundStyle(AngelPalette.pearl(scheme))
                    if branch.current {
                        PixelTag(text: "Current", tint: AngelPalette.lavender(scheme))
                    }
                }
                Text(detail)
                    .font(AngelFont.mono(size: 11))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 6)
            Text(branch.head)
                .font(AngelFont.mono(size: 11, weight: .medium))
                .foregroundStyle(AngelPalette.muted(scheme))
            if showsDisclosure && !branch.current {
                PixelIcon(glyph: .chevronRight, size: 9, color: AngelPalette.muted(scheme))
            }
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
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
