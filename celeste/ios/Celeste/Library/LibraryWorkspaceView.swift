import SwiftUI

struct LibraryWorkspaceView: View {
    @EnvironmentObject private var router: LibraryRouter
    @Environment(\.colorScheme) private var scheme
    @StateObject private var model: LibraryWorkspaceModel
    @State private var pendingDelete: SessionInfo?
    @State private var renaming: SessionInfo?
    @State private var title = ""
    @State private var creating = false
    @State private var editingDefault: ModelRole?

    init(remote: Remote, workspace: Workspace) {
        _model = StateObject(wrappedValue: LibraryWorkspaceModel(remote: remote, workspace: workspace))
    }

    var body: some View {
        List {
            if let notice = model.notice {
                LibraryNoticeRow(notice: notice).pixelPlainRow()
            }
            if let error = model.errorMessage {
                LibraryErrorRow(
                    message: error,
                    retry: model.errorAllowsRetry ? { Task { await model.refresh() } } : nil,
                    dismiss: model.dismissError
                ).pixelPlainRow()
            }
            Section {
                quickTools.pixelPlainRow()
            }
            Section {
                if model.sessions.isEmpty && model.errorMessage == nil {
                    if model.isLoading || !model.hasLoaded {
                        loadingRow.pixelListRow(verticalPadding: 8)
                    } else {
                        LibraryEmptyCard(
                            symbol: "bubble.left.and.bubble.right",
                            title: "No Sessions",
                            message: "Start a new conversation in \(model.workspace.name).",
                            actionTitle: "New Session",
                            actionSymbol: "plus",
                            action: create
                        )
                        .pixelPlainRow()
                    }
                } else {
                    ForEach(model.sessions) { session in
                        NavigationLink(value: LibraryRoute.session(model.workspace, session)) {
                            HStack(spacing: 8) {
                                LibrarySessionRow(session: session)
                                PixelIcon(
                                    glyph: .chevronRight,
                                    size: 9,
                                    color: AngelPalette.muted(scheme)
                                )
                            }
                        }
                        .navigationLinkIndicatorVisibility(.hidden)
                        .pixelListRow()
                        .swipeActions(allowsFullSwipe: false) { actions(session) }
                        .contextMenu { actions(session) }
                    }
                }
            } header: {
                if !model.sessions.isEmpty {
                    LibrarySectionHeader(
                        title: "Sessions",
                        symbol: "bubble.left.and.bubble.right",
                        count: model.sessions.count
                    )
                }
            }
        }
        .pixelListCanvas()
        .navigationTitle(model.workspace.name)
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .refreshable { await model.refresh() }
        .task(id: router.returnTick) { await model.refresh() }
        .task(id: model.notice?.id) {
            guard let id = model.notice?.id else { return }
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled { model.dismissNotice(id: id) }
        }
        .sheet(item: $editingDefault) { role in
            ModelSelectionSheet(remote: model.remote, role: role)
        }
        .alert("Rename Session", isPresented: Binding(
            get: { renaming != nil }, set: { if !$0 { renaming = nil } }
        ), presenting: renaming) { session in
            TextField("Session title", text: $title)
            Button("Cancel", role: .cancel) {}
            Button("Save") { Task { await model.renameSession(session, to: title) } }
                .disabled(LibrarySupport.trimmed(title).isEmpty)
        }
        .confirmationDialog(
            pendingDelete.map { "Delete “\($0.title)”?" } ?? "Delete session?",
            isPresented: Binding(get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }),
            titleVisibility: .visible, presenting: pendingDelete
        ) { session in
            Button("Delete Session", role: .destructive) { Task { await model.deleteSession(session) } }
        } message: { _ in
            Text("This permanently deletes the session and all its threads.")
        }
    }

    // MARK: Quick tools

    private var quickTools: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                PixelIcon(glyph: .bolt, size: 10, color: AngelPalette.gold(scheme))
                Text("WORKSPACE TOOLS")
                    .font(AngelFont.tag(10))
                    .tracking(1.1)
                    .foregroundStyle(AngelPalette.lavender(scheme))
                Spacer(minLength: 6)
                if model.isBound {
                    Text("BOUND")
                        .font(AngelFont.tag(9))
                        .tracking(0.6)
                        .foregroundStyle(AngelPalette.mint(scheme))
                } else {
                    Text("UNBOUND")
                        .font(AngelFont.tag(9))
                        .tracking(0.6)
                        .foregroundStyle(AngelPalette.gold(scheme))
                }
            }
            if model.isBound {
                HStack(spacing: 8) {
                    quickTool("Files", symbol: "folder") { router.push(.files(model.workspace)) }
                    quickTool("Git", symbol: "arrow.triangle.branch") { router.push(.git(model.workspace)) }
                    quickTool("Terminal", symbol: "terminal") { router.push(.terminal(model.workspace)) }
                }
            } else {
                HStack(alignment: .top, spacing: 7) {
                    PixelIcon(glyph: .warning, size: 11, color: AngelPalette.gold(scheme))
                    Text("No folder on the host — bind this workspace to unlock Files, Git and Terminal.")
                        .font(AngelFont.mono(.caption2))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Button(action: create) {
                HStack(spacing: 7) {
                    PixelIcon(glyph: .plus, size: 11)
                    Text("NEW SESSION")
                        .tracking(0.8)
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(LibraryPixelButtonStyle(prominent: true))
            .disabled(creating)
            HStack(spacing: 8) {
                quickTool("Main Model", symbol: "cpu") { editingDefault = .model }
                quickTool("Worker Model", symbol: "person.2") { editingDefault = .worker }
            }
        }
        .padding(14)
        .background {
            let heroShape = RoundedRectangle(cornerRadius: 18, style: .continuous)
            PixelHolofoilOverlay(
                cornerRadius: 18,
                capsule: false,
                intensityScale: 0.48,
                animated: true
            )
            .clipShape(heroShape)
        }
        .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    private func quickTool(_ title: String, symbol: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                LibrarySymbolIcon(symbol: symbol, size: 11)
                Text(title.uppercased())
                    .lineLimit(1)
                    .minimumScaleFactor(0.75)
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(LibraryPixelButtonStyle(prominent: false, compact: true))
    }

    // MARK: Loading row

    private var loadingRow: some View {
        VStack(spacing: 12) {
            AnimatedCelesteMark(size: 44, isAnimating: true)
            HStack(spacing: 8) {
                PixelSpinner(size: 14)
                Text("LOADING SESSIONS…")
                    .font(AngelFont.tag(10))
                    .tracking(1.0)
                    .foregroundStyle(AngelPalette.lavender(scheme))
            }
        }
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("Loading sessions…"))
    }

    // MARK: Session actions

    @ViewBuilder
    private func actions(_ session: SessionInfo) -> some View {
        Button("Delete", systemImage: "trash", role: .destructive) { pendingDelete = session }
        Button("Rename", systemImage: "pencil") {
            title = session.title
            renaming = session
        }
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                if model.isBound {
                    Button("Files", systemImage: "folder") { router.push(.files(model.workspace)) }
                    Button("Git", systemImage: "arrow.triangle.branch") { router.push(.git(model.workspace)) }
                    Button("Terminal", systemImage: "terminal") { router.push(.terminal(model.workspace)) }
                }
                Section("New thread defaults") {
                    ForEach([ModelRole.model, .worker]) { role in
                        Button(role.title, systemImage: role.symbol) { editingDefault = role }
                    }
                }
            } label: {
                Label("Workspace actions", systemImage: "ellipsis")
            }
        }
        ToolbarSpacer(.fixed, placement: .topBarTrailing)
        ToolbarItem(placement: .topBarTrailing) {
            Button("New Session", systemImage: "square.and.pencil", action: create)
                .disabled(creating)
        }
    }

    private func create() {
        guard !creating else { return }
        creating = true
        Task {
            defer { creating = false }
            if let session = await model.createSession(), router.path.last == .workspace(model.workspace) {
                router.push(.session(model.workspace, session))
            }
        }
    }
}
