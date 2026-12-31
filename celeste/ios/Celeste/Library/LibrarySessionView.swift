import SwiftUI

/// Session detail: browses the session's threads and offers create, open,
/// rename, fork, promote and delete. A new thread opens the composer first.
struct LibrarySessionView: View {
    @EnvironmentObject private var router: LibraryRouter
    @StateObject private var model: LibrarySessionModel

    @State private var showRenameSession = false
    @State private var sessionRenameText = ""
    @State private var renameTarget: ThreadInfo?
    @State private var renameText = ""
    @State private var pendingDelete: ThreadInfo?
    @State private var pendingDeleteSession = false

    init(remote: Remote, workspace: Workspace, session: SessionInfo) {
        _model = StateObject(
            wrappedValue: LibrarySessionModel(remote: remote, workspace: workspace, session: session)
        )
    }

    var body: some View {
        Group {
            if model.isMissing {
                missingState
            } else if model.threads.isEmpty && !model.hasLoaded {
                if let error = model.errorMessage, !model.isLoading {
                    errorState(error)
                } else {
                    loadingState
                }
            } else {
                content
            }
        }
        .background(.background)
        .navigationTitle("Session")
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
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
        .alert("Rename Session", isPresented: $showRenameSession) {
            TextField("Session title", text: $sessionRenameText)
            Button("Cancel", role: .cancel) { sessionRenameText = "" }
            Button("Save") {
                let title = sessionRenameText
                sessionRenameText = ""
                Task { await model.renameSession(to: title) }
            }
            .disabled(LibrarySupport.trimmed(sessionRenameText).isEmpty)
        } message: {
            Text("The session title is shown in the workspace's session list.")
        }
        .confirmationDialog(
            "Delete this session?",
            isPresented: $pendingDeleteSession,
            titleVisibility: .visible
        ) {
            Button("Delete Session", role: .destructive) {
                Task {
                    if await model.deleteSession() { router.pop() }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This permanently deletes “\(model.session.title)” and all of its threads. Threads that are still running must be closed first.")
        }
    }

    // MARK: Content

    private var content: some View {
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
                LibrarySessionHeader(session: model.session, onContinue: continueInChat)
            }

            Section {
                threadsSection
            } header: {
                LibrarySectionHeader(
                    title: "Threads",
                    symbol: "point.3.connected.trianglepath.dotted",
                    count: model.threads.count
                )
            } footer: {
                if !model.threads.isEmpty {
                    Text("The main thread leads the session. Swipe a thread right to chat, or left to fork or delete it.")
                }
            }
        }
        .refreshable { await model.refresh() }
        .alert(
            "Rename Thread",
            isPresented: Binding(
                get: { renameTarget != nil },
                set: { if !$0 { renameTarget = nil } }
            ),
            presenting: renameTarget
        ) { thread in
            TextField("Thread title", text: $renameText)
            Button("Cancel", role: .cancel) { renameTarget = nil }
            Button("Save") {
                let title = renameText
                renameTarget = nil
                Task { await model.renameThread(thread.id, to: title) }
            }
            .disabled(LibrarySupport.trimmed(renameText).isEmpty)
        } message: { thread in
            Text("Rename “\(thread.title)”. The new title appears everywhere this thread is listed.")
        }
        .confirmationDialog(
            pendingDelete.map { "Delete “\($0.title)”?" } ?? "Delete thread?",
            isPresented: Binding(
                get: { pendingDelete != nil },
                set: { if !$0 { pendingDelete = nil } }
            ),
            titleVisibility: .visible,
            presenting: pendingDelete
        ) { thread in
            Button("Delete Thread", role: .destructive) {
                pendingDelete = nil
                Task { await model.deleteThread(thread.id) }
            }
            Button("Cancel", role: .cancel) { pendingDelete = nil }
        } message: { _ in
            Text("This permanently removes the thread and its history. Threads that are still running must be closed first.")
        }
    }

    @ViewBuilder
    private var threadsSection: some View {
        if model.threads.isEmpty {
            LibraryEmptyCard(
                symbol: "sparkles",
                title: "No Threads Yet",
                message: "Start a thread with a model and a policy you choose. It opens straight into a live chat.",
                actionTitle: "New Thread",
                actionSymbol: "plus.circle.fill",
                action: startNewThread
            )
            .libraryFloatingRow()
        } else {
            ForEach(model.threads) { thread in
                NavigationLink(value: LibraryRoute.thread(model.workspace, model.session, thread)) {
                    LibraryThreadRow(thread: thread, isMain: model.isMain(thread))
                }
                .swipeActions(edge: .leading, allowsFullSwipe: true) {
                    Button {
                        router.push(.chat(model.workspace, model.session, .attach(thread)))
                    } label: {
                        Label("Chat", systemImage: "bubble.left.and.bubble.right.fill")
                    }
                    .tint(LibraryTheme.iris)
                }
                .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                    Button(role: .destructive) {
                        pendingDelete = thread
                    } label: {
                        Label("Delete", systemImage: "trash")
                    }
                    Button {
                        Task { await model.forkThread(thread.id) }
                    } label: {
                        Label("Fork", systemImage: "arrow.triangle.branch")
                    }
                    .tint(.indigo)
                }
                .contextMenu {
                    Button {
                        router.push(.chat(model.workspace, model.session, .attach(thread)))
                    } label: {
                        Label("Open in Chat", systemImage: "bubble.left.and.bubble.right.fill")
                    }
                    Button {
                        beginRename(thread)
                    } label: {
                        Label("Rename…", systemImage: "pencil")
                    }
                    Button {
                        Task { await model.forkThread(thread.id) }
                    } label: {
                        Label("Fork Thread", systemImage: "arrow.triangle.branch")
                    }
                    if !model.isMain(thread) {
                        Button {
                            Task { await model.promoteThread(thread.id) }
                        } label: {
                            Label("Promote to Main", systemImage: "star.fill")
                        }
                    }
                    Divider()
                    Button(role: .destructive) {
                        pendingDelete = thread
                    } label: {
                        Label("Delete Thread…", systemImage: "trash")
                    }
                }
            }
            Button(action: startNewThread) {
                LibraryActionRow(
                    symbol: "plus.circle.fill",
                    title: "New Thread",
                    detail: "Choose a model and policy, then open a live chat.",
                    tint: .blue
                )
            }
            .buttonStyle(.plain)
        }
    }

    // MARK: States

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Gathering threads…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            LibraryEmptyCard(
                symbol: "exclamationmark.triangle.fill",
                title: "Couldn't Load Session",
                message: message,
                actionTitle: "Try Again",
                actionSymbol: "arrow.clockwise",
                action: { Task { await model.refresh() } }
            )
            .padding(.top, 44)
            .padding(.horizontal, 8)
        }
        .refreshable { await model.refresh() }
    }

    private var missingState: some View {
        ScrollView {
            LibraryEmptyCard(
                symbol: "moon.stars",
                title: "Session Not Found",
                message: "This session was deleted or no longer belongs to “\(model.workspace.name)”.",
                actionTitle: "Back to Workspace",
                actionSymbol: "arrow.left",
                action: { router.pop() }
            )
            .padding(.top, 44)
            .padding(.horizontal, 8)
        }
    }

    // MARK: Toolbar and actions

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            if !model.isMissing {
                Button(action: startNewThread) {
                    Label("New Thread", systemImage: "plus")
                }
            }
            Menu {
                Button {
                    Task { await model.refresh() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .disabled(model.isLoading)
                if !model.isMissing {
                    Divider()
                    Button {
                        sessionRenameText = model.session.title
                        showRenameSession = true
                    } label: {
                        Label("Rename Session…", systemImage: "pencil")
                    }
                    Divider()
                    Button(role: .destructive) {
                        pendingDeleteSession = true
                    } label: {
                        Label("Delete Session…", systemImage: "trash")
                    }
                }
            } label: {
                Label("Session Actions", systemImage: "ellipsis.circle")
            }
        }
    }

    private var continueInChat: (() -> Void)? {
        guard let main = model.mainThread else { return nil }
        return { router.push(.chat(model.workspace, model.session, .attach(main))) }
    }

    private func startNewThread() {
        router.push(.newThread(model.workspace, model.session))
    }

    private func beginRename(_ thread: ThreadInfo) {
        renameText = thread.title
        renameTarget = thread
    }
}
