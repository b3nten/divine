import SwiftUI

/// Thread detail: live configuration, editable policy, and the lifecycle
/// actions — open chat, fork, promote, rename and delete.
struct LibraryThreadView: View {
    @EnvironmentObject private var router: LibraryRouter
    @StateObject private var model: LibraryThreadModel

    @State private var showRename = false
    @State private var renameText = ""
    @State private var pendingDelete = false
    @State private var isWorking = false

    init(remote: Remote, workspace: Workspace, session: SessionInfo, thread: ThreadInfo) {
        _model = StateObject(
            wrappedValue: LibraryThreadModel(
                remote: remote,
                workspace: workspace,
                session: session,
                thread: thread
            )
        )
    }

    var body: some View {
        Group {
            if model.isMissing {
                missingState
            } else if let thread = model.thread {
                content(thread)
            } else {
                missingState
            }
        }
        .background(.background)
        .navigationTitle("Thread")
        .toolbarTitleDisplayMode(.inline)
        .task { await model.loadIfNeeded() }
        .onChange(of: router.returnTick) { _, _ in
            Task { await model.refresh() }
        }
        .task(id: model.notice?.id) {
            guard let id = model.notice?.id else { return }
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled else { return }
            model.dismissNotice(id: id)
        }
    }

    // MARK: Content

    private func content(_ thread: ThreadInfo) -> some View {
        List {
            if let notice = model.notice {
                Section {
                    LibraryNoticeRow(notice: notice).libraryFloatingRow()
                }
            }
            if let error = model.errorMessage {
                Section {
                    LibraryErrorRow(
                        message: error,
                        retry: model.errorAllowsRetry ? { Task { await model.refresh() } } : nil,
                        dismiss: { model.dismissError() }
                    )
                    .libraryFloatingRow()
                }
            }

            Section {
                LibraryThreadHeader(thread: thread, isMain: model.isMain) {
                    openChat(thread)
                }
            }

            Section {
                LibraryInfoRow(
                    title: "Provider",
                    symbol: "bolt.horizontal.circle",
                    value: LibraryProvider.displayName(thread.options.provider)
                )
                LibraryInfoRow(
                    title: "Model",
                    symbol: "wand.and.stars",
                    value: thread.options.model,
                    monospacedValue: true
                )
                LibraryInfoRow(
                    title: "Reasoning",
                    symbol: "brain.head.profile",
                    value: LibrarySupport.reasoningTitle(thread.options.reasoning)
                )
                if let worker = thread.options.worker {
                    LibraryInfoRow(
                        title: "Worker",
                        symbol: "person.2.fill",
                        value: "\(LibraryProvider.displayName(worker.provider)) · \(worker.model)",
                        monospacedValue: true
                    )
                }
            } header: {
                LibrarySectionHeader(title: "Model", symbol: "wand.and.stars")
            } footer: {
                Text("Model and reasoning are saved with the thread. You can also switch models from chat with /model.")
            }

            Section {
                LibraryPolicyPicker(
                    permission: Binding(
                        get: { model.thread?.permission ?? thread.permission },
                        set: { value in Task { await model.setPermission(value) } }
                    ),
                    approval: Binding(
                        get: { model.thread?.approval ?? thread.approval },
                        set: { value in Task { await model.setApproval(value) } }
                    ),
                    permissionNote: LibrarySupport.isBound(model.workspace)
                        ? nil
                        : "This workspace isn't bound to a folder, so Chat is the safest choice."
                )
            } header: {
                LibrarySectionHeader(title: "Policy", symbol: "lock.shield.fill")
            } footer: {
                Text("Changes apply to this thread right away, including while it's open in chat.")
            }

            Section {
                actionsSection(thread)
            } header: {
                LibrarySectionHeader(title: "Actions", symbol: "sparkles")
            }
        }
        .refreshable { await model.refresh() }
        .alert("Rename Thread", isPresented: $showRename) {
            TextField("Thread title", text: $renameText)
            Button("Cancel", role: .cancel) { renameText = "" }
            Button("Save") {
                let title = renameText
                renameText = ""
                Task { await model.rename(to: title) }
            }
            .disabled(LibrarySupport.trimmed(renameText).isEmpty)
        } message: {
            Text("The new title appears everywhere this thread is listed.")
        }
        .confirmationDialog(
            "Delete “\(model.thread?.title ?? "this thread")”?",
            isPresented: $pendingDelete,
            titleVisibility: .visible
        ) {
            Button("Delete Thread", role: .destructive) {
                Task { await deleteThread() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This permanently removes the thread and its history. Threads that are still running must be closed first.")
        }
    }

    @ViewBuilder
    private func actionsSection(_ thread: ThreadInfo) -> some View {
        Button {
            Task { await forkThread() }
        } label: {
            LibraryActionRow(
                symbol: "arrow.triangle.branch",
                title: "Fork Thread",
                detail: "Copy this thread's history into a new branch and open it.",
                tint: .indigo
            )
        }
        .buttonStyle(.plain)
        .disabled(isWorking)

        if !model.isMain {
            Button {
                Task { await promoteThread() }
            } label: {
                LibraryActionRow(
                    symbol: "star.fill",
                    title: "Promote to Main",
                    detail: "Make this thread the session's main thread.",
                    tint: .orange
                )
            }
            .buttonStyle(.plain)
            .disabled(isWorking)
        }

        Button {
            renameText = thread.title
            showRename = true
        } label: {
            LibraryActionRow(
                symbol: "pencil",
                title: "Rename Thread",
                detail: "Change the title shown across the session.",
                tint: .blue
            )
        }
        .buttonStyle(.plain)

        Button(role: .destructive) {
            pendingDelete = true
        } label: {
            LibraryActionRow(
                symbol: "trash",
                title: "Delete Thread",
                detail: "Permanently remove this thread and its history.",
                tint: .red,
                destructive: true
            )
        }
        .buttonStyle(.plain)
        .disabled(isWorking)
    }

    // MARK: States

    private var missingState: some View {
        ScrollView {
            LibraryEmptyCard(
                symbol: "moon.stars",
                title: "Thread Not Found",
                message: "This thread was deleted or moved out of its session.",
                actionTitle: "Back",
                actionSymbol: "arrow.left",
                action: { router.pop() }
            )
            .padding(.top, 44)
            .padding(.horizontal, 8)
        }
    }

    // MARK: Actions

    private func openChat(_ thread: ThreadInfo) {
        router.push(.chat(model.workspace, model.session, .attach(thread)))
    }

    private func forkThread() async {
        guard !isWorking else { return }
        isWorking = true
        defer { isWorking = false }
        guard let forked = await model.fork() else { return }
        router.push(.thread(model.workspace, model.session, forked))
    }

    private func promoteThread() async {
        guard !isWorking else { return }
        isWorking = true
        defer { isWorking = false }
        _ = await model.promote()
    }

    private func deleteThread() async {
        guard !isWorking else { return }
        isWorking = true
        defer { isWorking = false }
        if await model.delete() {
            router.pop()
        }
    }
}
