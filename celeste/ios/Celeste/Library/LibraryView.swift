import SwiftUI

/// Entry point for the library. Owns the navigation stack, the host summary,
/// the workspace browser and every screen reached from it.
///
/// `LibraryView(remote:host:disconnect:)` is pushed or installed by the app
/// shell; it never presents sheets, so the whole flow stays in one stack.
struct LibraryView: View {
    let remote: Remote
    let host: String
    let disconnect: () -> Void

    @StateObject private var model: LibraryModel
    @StateObject private var router: LibraryRouter

    init(remote: Remote, host: String, disconnect: @escaping () -> Void) {
        self.remote = remote
        self.host = host
        self.disconnect = disconnect
        _model = StateObject(wrappedValue: LibraryModel(remote: remote, host: host))
        _router = StateObject(wrappedValue: LibraryRouter())
    }

    var body: some View {
        NavigationStack(path: $router.path) {
            LibraryHomeContent(model: model, disconnect: disconnect)
                .navigationDestination(for: LibraryRoute.self) { route in
                    destination(for: route)
                }
        }
        .environmentObject(router)
        .onChange(of: router.path.count) { oldCount, newCount in
            if newCount < oldCount {
                router.noteReturn()
            }
        }
    }

    @ViewBuilder
    private func destination(for route: LibraryRoute) -> some View {
        switch route {
        case .workspace(let workspace):
            LibraryWorkspaceView(remote: remote, workspace: workspace)
        case .registerWorkspace:
            LibraryRegisterView(remote: remote, library: model)
        case .files(let workspace):
            FilesView(remote: remote, workspace: workspace)
        case .git(let workspace):
            GitView(remote: remote, workspace: workspace)
        case .terminal(let workspace):
            TerminalView(remote: remote, workspace: workspace)
        case .session(let workspace, let session):
            LibrarySessionView(remote: remote, workspace: workspace, session: session)
        case .newThread(let workspace, let session):
            LibraryComposerView(remote: remote, workspace: workspace, session: session)
        case .thread(let workspace, let session, let thread):
            LibraryThreadView(remote: remote, workspace: workspace, session: session, thread: thread)
        case .chat(let workspace, let session, let target):
            ChatView(remote: remote, workspace: workspace, session: session, target: target)
        }
    }
}

// MARK: - Home

private struct LibraryHomeContent: View {
    @ObservedObject var model: LibraryModel
    @EnvironmentObject private var router: LibraryRouter
    let disconnect: () -> Void

    @State private var confirmDisconnect = false

    var body: some View {
        Group {
            if !model.hasLoaded {
                if let error = model.errorMessage, !model.isLoading {
                    errorState(error)
                } else {
                    loadingState
                }
            } else {
                workspaceList
            }
        }
        .navigationTitle("Library")
        .searchable(text: $model.query, prompt: "Filter workspaces")
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
        .onChange(of: router.returnTick) { _, _ in
            Task { await model.refresh() }
        }
        .confirmationDialog(
            "Disconnect from this host?",
            isPresented: $confirmDisconnect,
            titleVisibility: .visible
        ) {
            Button("Disconnect", role: .destructive) { disconnect() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("You'll need a fresh pairing code from celeste remote up to reconnect.")
        }
    }

    // MARK: List

    private var workspaceList: some View {
        List {
            Section {
                LibraryHostCard(host: model.host, status: model.status) {
                    confirmDisconnect = true
                }
            } footer: {
                Text("Paired over Tailscale. Traffic is pinned to this host's certificate.")
            }

            if let error = model.errorMessage {
                Section {
                    LibraryErrorRow(
                        message: error,
                        retry: { Task { await model.refresh() } },
                        dismiss: { model.dismissError() }
                    )
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
            }

            Section {
                if model.workspaces.isEmpty {
                    LibraryEmptyCard(
                        symbol: "moon.stars.fill",
                        title: "Your Library Awaits",
                        message: "Register a folder on your Celeste host to create your first workspace. Sessions, files, Git and terminal all live inside one.",
                        actionTitle: "Register Workspace",
                        actionSymbol: "folder.badge.plus",
                        action: { router.push(.registerWorkspace) },
                        secondaryTitle: "Refresh",
                        secondarySymbol: "arrow.clockwise",
                        secondaryAction: { Task { await model.refresh() } }
                    )
                    .libraryFloatingRow()
                } else if model.visibleWorkspaces.isEmpty {
                    LibraryEmptyCard(
                        symbol: "sparkle.magnifyingglass",
                        title: "No Matches",
                        message: "No workspace matches “\(LibrarySupport.trimmed(model.query))”.",
                        actionTitle: "Clear Filter",
                        actionSymbol: "xmark.circle",
                        action: { model.query = "" }
                    )
                    .libraryFloatingRow()
                } else {
                    ForEach(model.visibleWorkspaces) { workspace in
                        NavigationLink(value: LibraryRoute.workspace(workspace)) {
                            LibraryWorkspaceRow(workspace: workspace)
                        }
                    }
                }
            } header: {
                if !model.workspaces.isEmpty {
                    LibrarySectionHeader(
                        title: "Workspaces",
                        symbol: "square.stack.3d.up.fill",
                        count: model.workspaces.count
                    )
                }
            } footer: {
                if !model.workspaces.isEmpty {
                    Text("Each workspace maps to a folder on your host. Open one for sessions, files, Git and terminal.")
                }
            }
        }
        .refreshable { await model.refresh() }
    }

    // MARK: States

    private var loadingState: some View {
        VStack(spacing: 16) {
            LibraryEmblem(symbol: "sparkles", size: 64, sparkle: true)
            ProgressView()
            VStack(spacing: 4) {
                Text("Reaching your host")
                    .font(.system(.headline, design: .rounded, weight: .semibold))
                Text(model.host)
                    .font(.libraryMono(.footnote))
                    .foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("Connecting to \(model.host)"))
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            LibraryEmptyCard(
                symbol: "wifi.slash",
                title: "Can't Reach Host",
                message: "\(message)\n\nCheck that Tailscale is connected and celeste remote up is still running.",
                actionTitle: "Try Again",
                actionSymbol: "arrow.clockwise",
                action: { Task { await model.refresh() } },
                secondaryTitle: "Disconnect…",
                secondarySymbol: "rectangle.portrait.and.arrow.right",
                secondaryAction: { confirmDisconnect = true }
            )
            .padding(.top, 44)
            .padding(.horizontal, 8)
        }
        .refreshable { await model.refresh() }
    }

    // MARK: Toolbar

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button {
                router.push(.registerWorkspace)
            } label: {
                Label("Register Workspace", systemImage: "folder.badge.plus")
            }
            Button {
                Task { await model.refresh() }
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .disabled(model.isLoading)
            Menu {
                Button {
                    Task { await model.refresh() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                Divider()
                Button(role: .destructive) {
                    confirmDisconnect = true
                } label: {
                    Label("Disconnect…", systemImage: "wifi.slash")
                }
            } label: {
                Label("More", systemImage: "ellipsis.circle")
            }
        }
    }
}
