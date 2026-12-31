import SwiftUI

/// New-thread composer. Picks a model from the host's providers (defaulting to
/// the saved preference) and a permission/approval policy, then replaces itself
/// with a live chat that creates the thread when it connects.
struct LibraryComposerView: View {
    @EnvironmentObject private var router: LibraryRouter
    @StateObject private var model: LibraryComposerModel

    init(remote: Remote, workspace: Workspace, session: SessionInfo) {
        _model = StateObject(
            wrappedValue: LibraryComposerModel(remote: remote, workspace: workspace, session: session)
        )
    }

    var body: some View {
        List {
            if let notice = model.notice {
                Section {
                    LibraryNoticeRow(notice: notice).libraryFloatingRow()
                }
            }
            if let error = model.errorMessage {
                Section {
                    LibraryErrorRow(message: error, dismiss: { model.dismissError() })
                        .libraryFloatingRow()
                }
            }

            Section {
                header
            }

            modelSection
            policySection
        }
        .background(.background)
        .navigationTitle("New Thread")
        .toolbarTitleDisplayMode(.inline)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            startBar
        }
        .task { await model.loadIfNeeded() }
        .task(id: model.notice?.id) {
            guard let id = model.notice?.id else { return }
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled else { return }
            model.dismissNotice(id: id)
        }
        .refreshable { await model.reload() }
    }

    // MARK: Header

    private var header: some View {
        HStack(alignment: .center, spacing: 13) {
            LibraryEmblem(symbol: "sparkles", size: 46, sparkle: true)
            VStack(alignment: .leading, spacing: 3) {
                Text(model.session.title)
                    .font(.system(.headline, design: .rounded, weight: .semibold))
                    .lineLimit(3)
                    .multilineTextAlignmentLeading()
                Text("Pick a model and how much freedom the thread has.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .multilineTextAlignmentLeading()
            }
        }
        .padding(.vertical, 4)
    }

    // MARK: Model

    @ViewBuilder
    private var modelSection: some View {
        if model.isLoading && !model.hasLoaded {
            Section {
                LibraryLoadingRow(message: "Loading models and preferences…")
            } header: {
                LibrarySectionHeader(title: "Model", symbol: "wand.and.stars")
            }
        } else if let loadError = model.loadError {
            Section {
                LibraryEmptyCard(
                    symbol: "exclamationmark.triangle.fill",
                    title: "Couldn't Load Models",
                    message: loadError,
                    actionTitle: "Try Again",
                    actionSymbol: "arrow.clockwise",
                    action: { Task { await model.reload() } }
                )
                .libraryFloatingRow()
            }
        } else if !model.hasModels {
            Section {
                LibraryEmptyCard(
                    symbol: "wand.and.stars",
                    title: "No Models Available",
                    message: "No providers with agent models are configured on your host yet. Add one there with celeste provider add, then refresh.",
                    actionTitle: "Refresh",
                    actionSymbol: "arrow.clockwise",
                    action: { Task { await model.reload() } }
                )
                .libraryFloatingRow()
            }
        } else {
            Section {
                providerPicker
                modelPicker
                reasoningPicker
                defaultRow
            } header: {
                LibrarySectionHeader(title: "Model", symbol: "wand.and.stars")
            } footer: {
                modelFooter
            }
        }
    }

    private var providerPicker: some View {
        Picker(
            selection: Binding(
                get: { model.provider },
                set: { model.selectProvider($0) }
            ),
            label: Label("Provider", systemImage: "bolt.horizontal.circle")
        ) {
            ForEach(model.usableProviders) { provider in
                Text(LibraryProvider.displayName(provider.id)).tag(provider.id)
            }
        }
        .pickerStyle(.menu)
    }

    private var modelPicker: some View {
        Picker(
            selection: Binding(
                get: { model.model },
                set: { model.selectModel($0) }
            ),
            label: Label("Model", systemImage: "wand.and.stars")
        ) {
            ForEach(model.models, id: \.self) { name in
                Text(name).tag(name)
            }
        }
        .pickerStyle(.menu)
    }

    private var reasoningPicker: some View {
        Picker(
            selection: $model.reasoning,
            label: Label("Reasoning", systemImage: "brain.head.profile")
        ) {
            ForEach(model.reasoningChoices) { choice in
                Text(choice.title).tag(choice.value)
            }
        }
        .pickerStyle(.menu)
    }

    @ViewBuilder
    private var defaultRow: some View {
        if model.isDefaultSelection {
            Label {
                Text("Your default model")
                    .font(.library(.subheadline))
                    .foregroundStyle(.secondary)
            } icon: {
                Image(systemName: "checkmark.circle.fill")
                    .foregroundStyle(.green)
            }
        } else {
            Button {
                Task { await model.makeDefault() }
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "star")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(LibraryTheme.gold)
                    Text("Make Default")
                        .font(.library(.subheadline, .semibold))
                        .foregroundStyle(.primary)
                    Spacer(minLength: 8)
                    if model.isSavingDefault {
                        ProgressView()
                            .controlSize(.small)
                    } else {
                        Text("Save for new threads")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(model.isSavingDefault || !model.canStart)
        }
    }

    @ViewBuilder
    private var modelFooter: some View {
        if let note = model.preferenceNote {
            Text(note)
        } else {
            Text("Defaults come from your Celeste preferences and the providers configured on your host.")
        }
    }

    // MARK: Policy

    private var policySection: some View {
        Section {
            LibraryPolicyPicker(
                permission: $model.permission,
                approval: $model.approval,
                permissionNote: model.permissionNote
            )
        } header: {
            LibrarySectionHeader(title: "Policy", symbol: "lock.shield.fill")
        } footer: {
            Text(policyFooter)
        }
    }

    private var policyFooter: String {
        if model.isBound {
            return "Safe defaults: Write with Ask, so every tool call waits for you. You can change policy later from the thread."
        }
        return "Safe default: Chat, since this workspace has no folder bound. You can change policy later from the thread."
    }

    // MARK: Start bar

    private var startBar: some View {
        VStack(spacing: 7) {
            Button(action: start) {
                HStack(spacing: 8) {
                    Image(systemName: "sparkles")
                    Text("Start Thread")
                }
                .font(.system(.body, design: .rounded, weight: .semibold))
                .frame(maxWidth: 560)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 3)
            }
            .buttonStyle(.glassProminent)
            .controlSize(.large)
            .disabled(!model.canStart)
            Text(startHint)
                .font(.caption2)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .lineLimit(2)
                .frame(maxWidth: 560)
        }
        .padding(.horizontal, 16)
        .padding(.top, 10)
        .padding(.bottom, 8)
        .frame(maxWidth: .infinity)
        .background(.bar)
        .overlay(alignment: .top) {
            Divider().opacity(0.6)
        }
    }

    private var startHint: String {
        if model.canStart {
            return "Opens a live chat. The thread is created when the chat connects."
        }
        if model.isLoading {
            return "Loading models…"
        }
        if model.loadError != nil {
            return "Models couldn't be loaded. Try again above."
        }
        if model.hasModels {
            return "Choose a model to continue."
        }
        return "Add a provider on your host to start a thread."
    }

    // MARK: Actions

    private func start() {
        guard let options = model.options else { return }
        router.replaceTop(
            with: .chat(
                model.workspace,
                model.session,
                .create(options, permission: model.permission, approval: model.approval)
            )
        )
    }
}
