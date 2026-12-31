import SwiftUI

/// Workspace dashboard: identity and folder binding, quick links into Files,
/// Git and Terminal, and the session browser with create and delete.
struct LibraryWorkspaceView: View {
    @EnvironmentObject private var router: LibraryRouter
    @StateObject private var model: LibraryWorkspaceModel

    @State private var showNewSession = false
    @State private var newSessionTitle = ""
    @State private var pendingDelete: SessionInfo?
    @State private var isCreating = false

    init(remote: Remote, workspace: Workspace) {
        _model = StateObject(wrappedValue: LibraryWorkspaceModel(remote: remote, workspace: workspace))
    }

    var body: some View {
        Group {
            if model.sessions.isEmpty && !model.hasLoaded {
                if let error = model.errorMessage, !model.isLoading {
                    errorState(error)
                } else {
                    loadingState
                }
            } else {
                dashboard
            }
        }
        .background(.background)
        .navigationTitle(model.workspace.name)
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
        .alert("New Session", isPresented: $showNewSession) {
            TextField("Session title", text: $newSessionTitle)
            Button("Cancel", role: .cancel) { newSessionTitle = "" }
            Button("Create") {
                let title = newSessionTitle
                newSessionTitle = ""
                Task { await createSession(title: title) }
            }
            .disabled(LibrarySupport.trimmed(newSessionTitle).isEmpty || isCreating)
        } message: {
            Text("A session groups related threads. You'll pick a model and policy for its first thread.")
        }
        .confirmationDialog(
            pendingDelete.map { "Delete “\($0.title)”?" } ?? "Delete session?",
            isPresented: Binding(
                get: { pendingDelete != nil },
                set: { if !$0 { pendingDelete = nil } }
            ),
            titleVisibility: .visible,
            presenting: pendingDelete
        ) { session in
            Button("Delete Session", role: .destructive) {
                pendingDelete = nil
                Task { await model.deleteSession(session) }
            }
            Button("Cancel", role: .cancel) { pendingDelete = nil }
        } message: { _ in
            Text("This permanently deletes the session and all of its threads. Threads that are still running must be closed first.")
        }
    }

    // MARK: Dashboard

    private var dashboard: some View {
        List {
            if let notice = model.notice {
                Section {
                    LibraryNoticeRow(notice: notice)
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                }
            }
            if let error = model.errorMessage {
                Section {
                    LibraryErrorRow(
                        message: error,
                        retry: model.errorAllowsRetry ? { Task { await model.refresh() } } : nil,
                        dismiss: { model.dismissError() }
                    )
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
            }

            Section {
                LibraryWorkspaceHeader(workspace: model.workspace)
            }

            Section {
                exploreGrid
            } header: {
                LibrarySectionHeader(title: "Explore", symbol: "sparkles")
            } footer: {
                if !model.isBound {
                    Text("Files, Git and Terminal become available when this workspace is bound to a folder on the host.")
                }
            }

            Section {
                sessionsSection
            } header: {
                LibrarySectionHeader(
                    title: "Sessions",
                    symbol: "moon.stars.fill",
                    count: model.sessions.count
                )
            } footer: {
                if !model.sessions.isEmpty {
                    Text("Tap a session to browse its threads, or tap the chat bubble to jump back into the conversation.")
                }
            }
        }
        .refreshable { await model.refresh() }
    }

    private var exploreGrid: some View {
        LazyVGrid(
            columns: [
                GridItem(.flexible(), spacing: 10),
                GridItem(.flexible(), spacing: 10),
                GridItem(.flexible(), spacing: 10),
            ],
            spacing: 10
        ) {
            if model.isBound {
                Button {
                    router.push(.files(model.workspace))
                } label: {
                    LibraryExploreTile(title: "Files", symbol: "folder.fill", tint: .blue)
                }
                .buttonStyle(.plain)
                Button {
                    router.push(.git(model.workspace))
                } label: {
                    LibraryExploreTile(title: "Git", symbol: "arrow.triangle.branch", tint: .indigo)
                }
                .buttonStyle(.plain)
                Button {
                    router.push(.terminal(model.workspace))
                } label: {
                    LibraryExploreTile(title: "Terminal", symbol: "terminal.fill", tint: .teal)
                }
                .buttonStyle(.plain)
            } else {
                LibraryExploreTile(title: "Files", symbol: "folder.fill", tint: .blue, enabled: false)
                LibraryExploreTile(title: "Git", symbol: "arrow.triangle.branch", tint: .indigo, enabled: false)
                LibraryExploreTile(title: "Terminal", symbol: "terminal.fill", tint: .teal, enabled: false)
            }
        }
        .padding(.vertical, 2)
    }

    @ViewBuilder
    private var sessionsSection: some View {
        if model.sessions.isEmpty {
            LibraryEmptyCard(
                symbol: "moon.stars.fill",
                title: "No Sessions Yet",
                message: "A session groups related threads. Create one, then pick a model and policy for its first thread.",
                actionTitle: "New Session",
                actionSymbol: "plus.circle.fill",
                action: beginNewSession
            )
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
        } else {
            ForEach(model.sessions) { session in
                sessionRow(session)
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        Button(role: .destructive) {
                            pendingDelete = session
                        } label: {
                            Label("Delete", systemImage: "trash")
                        }
                    }
                    .swipeActions(edge: .leading, allowsFullSwipe: true) {
                        if session.main_thread_id != nil {
                            Button {
                                Task { await openChat(session) }
                            } label: {
                                Label("Chat", systemImage: "bubble.left.and.bubble.right.fill")
                            }
                            .tint(LibraryTheme.iris)
                        }
                    }
                    .contextMenu {
                        if session.main_thread_id != nil {
                            Button {
                                Task { await openChat(session) }
                            } label: {
                                Label("Continue in Chat", systemImage: "bubble.left.and.bubble.right.fill")
                            }
                        }
                        Button(role: .destructive) {
                            pendingDelete = session
                        } label: {
                            Label("Delete Session…", systemImage: "trash")
                        }
                    }
            }
            Button(action: beginNewSession) {
                LibraryActionRow(
                    symbol: "plus.circle.fill",
                    title: "New Session",
                    detail: "Start a fresh line of work in this workspace.",
                    tint: .blue
                )
            }
            .buttonStyle(.plain)
        }
    }

    /// Row tap browses the session's threads; the trailing bubble jumps straight
    /// into the session's main conversation when it has one.
    private func sessionRow(_ session: SessionInfo) -> some View {
        HStack(spacing: 8) {
            Button {
                router.push(.session(model.workspace, session))
            } label: {
                LibrarySessionRow(session: session)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if session.main_thread_id != nil {
                quickChatButton(for: session)
            }
            Image(systemName: "chevron.right")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.tertiary)
                .accessibilityHidden(true)
        }
    }

    private func quickChatButton(for session: SessionInfo) -> some View {
        Button {
            Task { await openChat(session) }
        } label: {
            ZStack {
                if model.openingSessionID == session.id {
                    ProgressView()
                        .controlSize(.small)
                } else {
                    Image(systemName: "bubble.left.and.bubble.right.fill")
                        .font(.system(size: 13, weight: .semibold))
                        .symbolRenderingMode(.hierarchical)
                        .foregroundStyle(LibraryTheme.iris)
                }
            }
            .frame(width: 34, height: 34)
            .background(LibraryTheme.iris.opacity(0.12), in: Circle())
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .disabled(model.openingSessionID != nil)
        .accessibilityLabel(Text("Continue in chat"))
        .accessibilityHint(Text("Opens the main conversation of \(session.title)"))
    }

    // MARK: States

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Opening workspace…")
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
                title: "Couldn't Load Workspace",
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

    // MARK: Toolbar and actions

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button(action: beginNewSession) {
                Label("New Session", systemImage: "plus")
            }
            Button {
                Task { await model.refresh() }
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .disabled(model.isLoading)
        }
    }

    private func beginNewSession() {
        newSessionTitle = "New session"
        showNewSession = true
    }

    private func createSession(title: String) async {
        guard !isCreating else { return }
        isCreating = true
        defer { isCreating = false }
        guard let session = await model.createSession(title: title) else { return }
        router.push(.session(model.workspace, session))
    }

    private func openChat(_ session: SessionInfo) async {
        guard let thread = await model.mainThreadForChat(session) else { return }
        router.push(.chat(model.workspace, session, .attach(thread)))
    }
}
