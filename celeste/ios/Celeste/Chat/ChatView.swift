import SwiftUI

struct ChatView: View {
    @ObservedObject var store: ChatStore
    @EnvironmentObject private var sessionModel: LibrarySessionModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var renaming = false
    @State private var newTitle = ""
    @State private var deleting = false
    @FocusState private var composerFocused: Bool

    @State private var showModelDetails = false
    @State private var viewedAttachment: ViewedAttachment?
    @State private var burstOverrides: [String: Bool] = [:]
    @State private var route: ChatRoute?
    @State private var followTail = true
    @State private var isAtBottom = true
    @State private var hasNewBelow = false
    @State private var tailZone: ScrollTailZone = .nearBottom
    @State private var visibleSegmentCount: Int = 25
    @State private var lastRevision = 0
    @State private var scrollRequest = 0

    private let bottomID = "celeste-chat-bottom"
    private let pageSize = 25

    private enum ScrollTailZone: Equatable {
        case nearBottom // < 40pt
        case atBottom   // 40..<70pt
        case away       // >= 70pt
    }

    var body: some View {
        ZStack {
            CelesteChatBackdrop(mood: store.transcript.haloMood(connection: store.phase))
            if store.transcript.isEmpty && !store.transcript.active && !store.isConnected {
                VStack(spacing: 10) {
                    PixelSpinner(size: 18, color: AngelPalette.lavender(scheme))
                    Text("LOADING…")
                        .font(AngelFont.tag(10.5))
                        .tracking(1.0)
                        .foregroundStyle(AngelPalette.muted(scheme))
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                // Mount the transcript with the initial snapshot. A full-height
                // placeholder in this lazy stack can leave the offset past the
                // last message after a short history replaces it.
                chatScroll
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            ChatComposer(
                store: store,
                focus: $composerFocused,
                hasNewBelow: hasNewBelow && !isAtBottom,
                onJumpToLatest: {
                    followTail = true
                    hasNewBelow = false
                    scrollRequest += 1
                })
        }
        .navigationTitle(store.title)
        .navigationSubtitle(store.subtitle)
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .onAppear { store.activate() }
        .onDisappear { store.deactivate() }
        .alert("Rename Thread", isPresented: $renaming) {
            TextField("Thread title", text: $newTitle)
            Button("Cancel", role: .cancel) {}
            Button("Save") {
                if let id = store.threadID { Task { await sessionModel.rename(id, to: newTitle) } }
            }
            .disabled(LibrarySupport.trimmed(newTitle).isEmpty)
        }
        .confirmationDialog("Delete this thread?", isPresented: $deleting, titleVisibility: .visible) {
            Button("Delete Thread", role: .destructive) {
                guard let id = store.threadID else { return }
                Task { if await sessionModel.delete(id) { dismiss() } }
            }
        } message: {
            Text("This permanently removes “\(store.title)” and its history.")
        }
        .onChange(of: store.session) { _, updated in sessionModel.updateSession(updated) }
        .onChange(of: sessionModel.errorMessage) { _, error in
            if let error, !sessionModel.showingThreads { store.showError(error) }
        }
        .sheet(isPresented: $showModelDetails) {
            ModelDetailsSheet(store: store)
        }
        .sheet(item: $viewedAttachment) { item in
            AttachmentViewer(attachment: item.attachment)
        }
        .sheet(item: $route) { route in
            routeSheet(route)
        }
    }

    // MARK: Transcript

    private var chatScroll: some View {
        let segments = store.timelineSegments
        let markers = store.timelineMarkers
        let total = segments.count
        let startIndex = max(0, total - visibleSegmentCount)
        let visibleSegments = startIndex > 0 ? Array(segments[startIndex...]) : segments
        let showsMinimap = total >= 6
        return ScrollViewReader { proxy in
            ZStack(alignment: .trailing) {
                ScrollView {
                    // Use an eager `VStack` over the tail window rather than
                    // `LazyVStack`: SwiftUI's `LazyVStack` + bottom anchoring
                    // mis-estimates variable-height Markdown/burst rows on
                    // initial load (landing below the content until dragged)
                    // and glitches when expanding rows in flight.
                    VStack(alignment: .leading, spacing: 0) {
                        if startIndex > 0 {
                            loadEarlierHeader(
                                hiddenCount: startIndex,
                                anchorID: visibleSegments.first?.id,
                                proxy: proxy
                            )
                            .padding(.bottom, 12)
                        }

                        ForEach(Array(visibleSegments.enumerated()), id: \.element.id) { localIndex, segment in
                            let globalIndex = startIndex + localIndex
                            let previous = globalIndex > 0 ? segments[globalIndex - 1] : nil
                            SettledSegmentRow(
                                segment: segment,
                                previous: previous,
                                approvals: approvals(for: segment),
                                burstExpanded: segment.burst.map(isBurstExpanded) ?? false,
                                onToggleBurst: { if let burst = segment.burst { toggleBurst(burst) } },
                                onOpenAttachment: { attachment in
                                    viewedAttachment = ViewedAttachment(attachment: attachment)
                                },
                                onOpenFile: openFile,
                                onSelectTool: { tool in route = .tool(tool) }
                            )
                            .equatable()
                            .padding(.top, localIndex == 0 ? 0 : gap(previous: previous!, current: segment))
                            .id(segment.id)
                        }

                        ChatLiveSection(
                            transcript: store.transcript,
                            showsAssistantHeader: showsLiveAssistantHeader(after: segments.last)
                        )
                        .padding(.top, visibleSegments.isEmpty ? 0 : 12)
                        .id("chat-live")

                        Color.clear
                            .frame(height: 1)
                            .id(bottomID)
                    }
                    .padding(.horizontal, 16)
                    .padding(.trailing, showsMinimap ? 12 : 0)
                    .padding(.top, 12)
                    .padding(.bottom, 10)
                }
                .scrollDismissesKeyboard(.interactively)
                .defaultScrollAnchor(.bottom, for: .initialOffset)
                .task(id: store.snapshotGeneration) {
                    visibleSegmentCount = pageSize
                    followTail = true
                    isAtBottom = true
                    hasNewBelow = false
                    lastRevision = store.transcript.revision
                    proxy.scrollTo(bottomID, anchor: .bottom)
                }
                .onScrollGeometryChange(for: ScrollTailZone.self) { geometry in
                    let distance = max(0, geometry.contentSize.height - geometry.visibleRect.maxY)
                    if distance < 40 { return .nearBottom }
                    if distance < 70 { return .atBottom }
                    return .away
                } action: { _, zone in
                    tailZone = zone
                    let atBottom = zone != .away
                    if atBottom != isAtBottom { isAtBottom = atBottom }
                    if zone == .nearBottom {
                        followTail = true
                        hasNewBelow = false
                    }
                }
                .onScrollPhaseChange { _, newPhase in
                    switch newPhase {
                    case .tracking, .interacting:
                        if tailZone == .away { followTail = false }
                    case .idle:
                        if tailZone != .away {
                            followTail = true
                            hasNewBelow = false
                        }
                    default:
                        break
                    }
                }
                .onChange(of: store.transcript.revision) { _, revision in
                    guard revision != lastRevision else { return }
                    lastRevision = revision
                    if followTail {
                        proxy.scrollTo(bottomID, anchor: .bottom)
                    } else {
                        hasNewBelow = true
                    }
                }
                .onChange(of: scrollRequest) { _, _ in
                    withAnimation(.easeOut(duration: 0.25)) {
                        proxy.scrollTo(bottomID, anchor: .bottom)
                    }
                }
                .onChange(of: composerFocused) { _, focused in
                    guard focused, followTail else { return }
                    Task { @MainActor in
                        try? await Task.sleep(nanoseconds: 280_000_000)
                        guard followTail else { return }
                        withAnimation(.easeOut(duration: 0.22)) {
                            proxy.scrollTo(bottomID, anchor: .bottom)
                        }
                    }
                }

                if showsMinimap {
                    minimap(markers: markers, segments: segments, startIndex: startIndex, proxy: proxy)
                        .padding(.trailing, 2)
                }
            }
        }
        .id(store.snapshotGeneration)
    }

    private func loadEarlierHeader(
        hiddenCount: Int,
        anchorID: String?,
        proxy: ScrollViewProxy
    ) -> some View {
        Button {
            AngelHaptics.tap()
            expandWindow(anchorID: anchorID, proxy: proxy)
        } label: {
            HStack(spacing: 7) {
                PixelIcon(glyph: .arrowUp, size: 11, color: AngelPalette.lavender(scheme))
                Text("LOAD EARLIER · \(hiddenCount) MORE")
                    .font(AngelFont.tag(10))
                    .tracking(0.8)
                    .foregroundStyle(AngelPalette.lavender(scheme))
            }
            .frame(maxWidth: .infinity, minHeight: 40)
            .pixelPanel(fill: AngelPalette.surface(scheme), corner: 12, shadowOffset: 0)
        }
        .buttonStyle(.plain)
    }

    private func expandWindow(anchorID: String?, proxy: ScrollViewProxy) {
        followTail = false
        visibleSegmentCount += pageSize
        guard let anchorID else { return }
        Task { @MainActor in
            await Task.yield()
            proxy.scrollTo(anchorID, anchor: .top)
        }
    }

    private func approvals(for segment: TranscriptSegment) -> [ChatApproval] {
        guard !store.transcript.approvals.isEmpty else { return [] }
        switch segment {
        case .single(.tool(let tool)):
            return store.transcript.approvals.filter { $0.call.id == tool.id }
        case .burst(let burst):
            let ids = Set(burst.items.compactMap { item -> String? in
                if case .tool(let tool) = item { return tool.id }
                return nil
            })
            return store.transcript.approvals.filter { ids.contains($0.call.id) }
        default:
            return []
        }
    }

    private func gap(previous: TranscriptSegment, current: TranscriptSegment) -> CGFloat {
        ChatTimeline.segmentGap(previous: previous, current: current)
    }

    private func isBurstExpanded(_ burst: WorkBurst) -> Bool {
        if let override = burstOverrides[burst.id] { return override }
        return burst.active || burst.needsApproval
    }

    private func toggleBurst(_ burst: WorkBurst) {
        burstOverrides[burst.id] = !isBurstExpanded(burst)
    }

    private func showsLiveAssistantHeader(after previous: TranscriptSegment?) -> Bool {
        guard let previous else { return true }
        switch previous {
        case .burst: return false
        case .single(.assistantText), .single(.reasoning): return false
        default: return true
        }
    }

    // MARK: Minimap

    private func minimap(
        markers: [MinimapMarker],
        segments: [TranscriptSegment],
        startIndex: Int,
        proxy: ScrollViewProxy
    ) -> some View {
        GeometryReader { geometry in
            ZStack(alignment: .topLeading) {
                Rectangle()
                    .fill(AngelPalette.border(scheme).opacity(0.32))
                    .frame(width: 2, height: max(0, geometry.size.height - 8))
                    .offset(x: 4, y: 4)
                ForEach(markers) { marker in
                    Button {
                        AngelHaptics.tick()
                        followTail = false
                        if let idx = segments.firstIndex(where: { $0.id == marker.segmentID }),
                           idx < startIndex {
                            visibleSegmentCount = max(visibleSegmentCount, segments.count - idx + 10)
                            Task { @MainActor in
                                await Task.yield()
                                withAnimation(.easeOut(duration: 0.22)) {
                                    proxy.scrollTo(marker.segmentID, anchor: .top)
                                }
                            }
                        } else {
                            withAnimation(.easeOut(duration: 0.22)) {
                                proxy.scrollTo(marker.segmentID, anchor: .top)
                            }
                        }
                    } label: {
                        Rectangle()
                            .fill(minimapTint(marker.kind))
                            .frame(width: minimapWidth(marker.kind), height: 3)
                            .frame(width: 10, height: 12)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .offset(
                        x: 0,
                        y: max(
                            0,
                            min(
                                geometry.size.height - 12,
                                geometry.size.height * marker.offset - 6)))
                    .accessibilityLabel("Jump to \(marker.preview)")
                }
            }
        }
        .frame(width: 10)
        .padding(.vertical, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Transcript minimap")
    }

    private func minimapTint(_ kind: MinimapMarkerKind) -> Color {
        switch kind {
        case .user: return AngelPalette.rose(scheme)
        case .burst: return AngelPalette.lavender(scheme)
        case .approval: return AngelPalette.gold(scheme)
        case .error: return AngelPalette.crimson(scheme)
        }
    }

    private func minimapWidth(_ kind: MinimapMarkerKind) -> CGFloat {
        switch kind {
        case .user: return 6
        case .burst: return 5
        case .approval, .error: return 8
        }
    }

    // MARK: Routes & sheets

    private var openFile: ((String) -> Void)? {
        guard store.workspace.directory != nil else { return nil }
        return { rawPath in
            let path = ChatTimeline.workspacePath(rawPath)
            guard !path.isEmpty else { return }
            route = .file(path: path, name: ChatTimeline.basename(path))
        }
    }

    @ViewBuilder
    private func routeSheet(_ route: ChatRoute) -> some View {
        switch route {
        case .tool(let tool):
            ToolDetailSheet(
                tool: tool,
                approval: store.transcript.approvals.first { $0.id == tool.approvalID },
                onOpenFile: openFile)
        case .file(let path, let name):
            NavigationStack {
                FileScreen(
                    remote: store.remote,
                    workspace: store.workspace,
                    path: path,
                    name: name)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Done") { self.route = nil }
                        }
                    }
            }
        }
    }

    // MARK: Toolbar

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarTrailing) {
            Button("Threads", systemImage: "list.bullet") {
                composerFocused = false
                sessionModel.showingThreads = true
            }
            .disabled((store.threadID == nil && store.phase.isBusy) || sessionModel.isLoading)
            Menu {
                if let id = store.threadID {
                    Section {
                        Button("Rename Thread", systemImage: "pencil") {
                            newTitle = store.title
                            renaming = true
                        }
                        Button("Fork Thread", systemImage: "arrow.triangle.branch") {
                            Task { await sessionModel.fork(id) }
                        }
                        if let main = sessionModel.session.main_thread_id, main != id {
                            Button("Promote to Main", systemImage: "star") {
                                Task { await sessionModel.promote(id) }
                            }
                        }
                        Button("Delete Thread", systemImage: "trash", role: .destructive) {
                            deleting = true
                        }
                        .disabled(store.isActiveTurn)
                    }
                    .disabled(sessionModel.isLoading)
                }
                if store.workspace.directory != nil {
                    NavigationLink {
                        FilesView(remote: store.remote, workspace: store.workspace)
                    } label: {
                        Label("Files", systemImage: "folder")
                    }
                    NavigationLink {
                        GitView(remote: store.remote, workspace: store.workspace)
                    } label: {
                        Label("Git", systemImage: "arrow.triangle.branch")
                    }
                    NavigationLink {
                        TerminalView(remote: store.remote, workspace: store.workspace)
                    } label: {
                        Label("Terminal", systemImage: "terminal")
                    }
                }
                Section {
                    Button {
                        showModelDetails = true
                    } label: {
                        Label("Thread Info", systemImage: "info.circle")
                    }
                    Button {
                        store.requestStatus()
                    } label: {
                        Label(
                            store.statusInFlight ? "Preparing Status…" : "Status Report",
                            systemImage: "checklist")
                    }
                    .disabled(!store.canRequestStatus)
                    Button {
                        store.copyTranscript()
                    } label: {
                        Label("Copy Conversation", systemImage: "doc.on.doc")
                    }
                    .disabled(store.transcript.isEmpty && !store.transcript.active)
                }
                VibePickerSection()
                Section {
                    Button {
                        store.manualReconnect()
                    } label: {
                        Label("Reconnect", systemImage: "arrow.clockwise")
                    }
                }
            } label: {
                Image(systemName: "ellipsis.circle")
            }
            .accessibilityLabel("Chat menu")
        }
    }
}

private enum ChatRoute: Identifiable {
    case tool(ToolEntry)
    case file(path: String, name: String)

    var id: String {
        switch self {
        case .tool(let tool): "tool:\(tool.id)"
        case .file(let path, _): "file:\(path)"
        }
    }
}

private struct ViewedAttachment: Identifiable {
    let id = UUID()
    let attachment: ChatAttachment
}

// MARK: - Celestial backdrop

struct CelesteChatBackdrop: View {
    var mood: HaloMood = .idle
    @Environment(\.colorScheme) private var scheme
    @State private var haloMounted = false

    var body: some View {
        // Bed draws the halo on the top half of the chat panel. Only mount the
        // Metal `MTKView` once a turn actually becomes active so idle threads
        // push onto the navigation stack with zero Metal view setup.
        GeometryReader { proxy in
            if haloMounted || mood != .idle {
                CelesteHalo(mood: mood)
                    .frame(width: proxy.size.width, height: proxy.size.height * 0.58)
            }
        }
        .onChange(of: mood, initial: true) { _, next in
            if next != .idle && !haloMounted {
                haloMounted = true
            }
        }
        .background(AngelPalette.canvasGradient(scheme).ignoresSafeArea())
        // Start at the panel's first visible row, below the navigation bar.
        .ignoresSafeArea(.container, edges: .bottom)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

struct SparkleField: View {
    // Deterministic positions keep the field stable across renders.
    private let stars: [(x: CGFloat, y: CGFloat, size: CGFloat, opacity: Double, symbol: String)] = [
        (0.08, 0.10, 9, 0.30, "sparkle"),
        (0.17, 0.23, 6, 0.22, "sparkle"),
        (0.27, 0.07, 7, 0.18, "star.fill"),
        (0.39, 0.18, 5, 0.20, "sparkle"),
        (0.52, 0.05, 8, 0.16, "sparkle"),
        (0.64, 0.15, 6, 0.22, "star.fill"),
        (0.75, 0.08, 10, 0.26, "sparkle"),
        (0.86, 0.20, 6, 0.20, "sparkle"),
        (0.93, 0.09, 5, 0.24, "star.fill"),
        (0.12, 0.38, 5, 0.14, "star.fill"),
        (0.46, 0.33, 6, 0.14, "sparkle"),
        (0.82, 0.36, 7, 0.15, "sparkle"),
    ]

    var body: some View {
        GeometryReader { geometry in
            ZStack {
                ForEach(Array(stars.enumerated()), id: \.offset) { _, star in
                    Image(systemName: star.symbol)
                        .font(.system(size: star.size, weight: .regular))
                        .foregroundStyle(Color.accentColor)
                        .opacity(star.opacity)
                        .position(
                            x: geometry.size.width * star.x,
                            y: geometry.size.height * star.y)
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Equatable wrapper around a settled transcript segment so live streaming
/// token ticks skip diffing every unchanged settled message in the `VStack`.
private struct SettledSegmentRow: View, Equatable {
    let segment: TranscriptSegment
    let previous: TranscriptSegment?
    let approvals: [ChatApproval]
    let burstExpanded: Bool
    let onToggleBurst: () -> Void
    let onOpenAttachment: (ChatAttachment) -> Void
    let onOpenFile: ((String) -> Void)?
    let onSelectTool: (ToolEntry) -> Void

    static func == (lhs: SettledSegmentRow, rhs: SettledSegmentRow) -> Bool {
        lhs.segment == rhs.segment
            && lhs.previous == rhs.previous
            && lhs.approvals == rhs.approvals
            && lhs.burstExpanded == rhs.burstExpanded
    }

    var body: some View {
        switch segment {
        case .single(let item):
            TimelineItemRow(
                item: item,
                approvals: approvals,
                showsAssistantHeader: ChatTimeline.showsAssistantHeader(
                    previous: previous,
                    current: segment
                ),
                onOpenAttachment: onOpenAttachment,
                onOpenFile: onOpenFile,
                onSelectTool: onSelectTool
            )
        case .burst(let burst):
            WorkBurstRow(
                burst: burst,
                approvals: approvals,
                isExpanded: burstExpanded,
                onToggle: onToggleBurst,
                onOpenFile: onOpenFile,
                onOpenAttachment: onOpenAttachment,
                onSelectTool: onSelectTool
            )
        }
    }
}
