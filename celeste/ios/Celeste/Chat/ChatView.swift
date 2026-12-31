import SwiftUI

/// Live thread chat for one Celeste thread. Pushed into the app's existing
/// NavigationStack; the library chooses the model/session and hands us either
/// an existing thread to attach to or creation options for a new one.
struct ChatView: View {
    @StateObject private var store: ChatStore
    @FocusState private var composerFocused: Bool

    @State private var showModelDetails = false
    @State private var viewedAttachment: ViewedAttachment?
    @State private var followTail = true
    @State private var isAtBottom = true
    @State private var hasNewBelow = false
    @State private var distanceFromBottom: CGFloat = 0
    @State private var lastRevision = 0
    @State private var scrollRequest = 0

    private let bottomID = "celeste-chat-bottom"

    init(remote: Remote, workspace: Workspace, session: SessionInfo, target: ThreadTarget) {
        _store = StateObject(
            wrappedValue: ChatStore(
                remote: remote, workspace: workspace, session: session, target: target))
    }

    var body: some View {
        ZStack {
            CelesteChatBackdrop(mood: store.transcript.haloMood(connection: store.phase))
            if store.transcript.isEmpty && !store.transcript.active {
                ScrollView {
                    ChatEmptyState(
                        workspaceName: store.workspace.name,
                        modelLine: store.catalogModelLabel,
                        onSuggestion: { suggestion in
                            store.draft = suggestion
                            composerFocused = true
                        })
                        .padding(.horizontal, 16)
                }
                .defaultScrollAnchor(.center, for: .alignment)
                .scrollDismissesKeyboard(.interactively)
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
                },
                onShowModelDetails: { showModelDetails = true })
        }
        .navigationTitle(store.title)
        .navigationSubtitle(store.subtitle)
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .onAppear { store.activate() }
        .onDisappear { store.deactivate() }
        .sheet(isPresented: $showModelDetails) {
            ModelDetailsSheet(store: store)
        }
        .sheet(item: $viewedAttachment) { item in
            AttachmentViewer(attachment: item.attachment)
        }
    }

    // MARK: Transcript

    private var chatScroll: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    ForEach(store.transcript.entries) { entry in
                        ChatEntryRow(
                            entry: entry,
                            approvals: store.transcript.approvals,
                            onOpenAttachment: { attachment in
                                viewedAttachment = ViewedAttachment(attachment: attachment)
                            })
                        .id(entry.id)
                    }

                    ChatLiveSection(transcript: store.transcript)
                        .id("chat-live")

                    Color.clear
                        .frame(height: 1)
                        .id(bottomID)
                }
                .padding(.horizontal, 16)
                .padding(.top, 12)
                .padding(.bottom, 8)
                .animation(.snappy(duration: 0.26), value: store.transcript.entries.count)
            }
            .scrollDismissesKeyboard(.interactively)
            .defaultScrollAnchor(.bottom)
            .onScrollGeometryChange(for: CGFloat.self) { geometry in
                let visibleBottom = geometry.contentOffset.y
                    + geometry.containerSize.height
                    - geometry.contentInsets.bottom
                return max(0, geometry.contentSize.height - visibleBottom)
            } action: { _, distance in
                distanceFromBottom = distance
                let atBottom = distance < 70
                if atBottom != isAtBottom { isAtBottom = atBottom }
                if distance < 40 {
                    followTail = true
                    hasNewBelow = false
                }
            }
            .onScrollPhaseChange { _, newPhase in
                switch newPhase {
                case .tracking, .interacting:
                    if distanceFromBottom > 70 { followTail = false }
                case .idle:
                    if distanceFromBottom < 70 {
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
        }
    }

    // MARK: Toolbar

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .primaryAction) {
            Menu {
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
                        Label("Model Details", systemImage: "slider.horizontal.3")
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

private struct ViewedAttachment: Identifiable {
    let id = UUID()
    let attachment: ChatAttachment
}

// MARK: - Empty state

struct ChatEmptyState: View {
    let workspaceName: String
    let modelLine: String
    let onSuggestion: (String) -> Void

    private let suggestions: [(symbol: String, text: String)] = [
        ("map", "Give me a tour of this workspace"),
        ("checklist", "What should we work on next?"),
        ("clock.arrow.circlepath", "Summarize what changed recently"),
    ]

    var body: some View {
        VStack(spacing: 18) {
            Spacer(minLength: 20)

            ZStack {
                Circle()
                    .fill(
                        RadialGradient(
                            colors: [Color.accentColor.opacity(0.26), .clear],
                            center: .center,
                            startRadius: 2,
                            endRadius: 58)
                    )
                    .frame(width: 112, height: 112)
                CelesteMark(size: 56)
                    .shadow(color: Color.accentColor.opacity(0.35), radius: 14, x: 0, y: 6)
            }

            VStack(spacing: 6) {
                Text("Ask Celeste anything")
                    .font(.system(.title2, design: .rounded).weight(.bold))
                Text("Working in \(workspaceName)")
                    .font(.system(.subheadline, design: .rounded))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Text(modelLine)
                    .font(.system(.caption, design: .rounded).weight(.medium))
                    .foregroundStyle(.tertiary)
                    .lineLimit(1)
            }
            .multilineTextAlignment(.center)

            VStack(spacing: 8) {
                ForEach(suggestions, id: \.text) { suggestion in
                    Button {
                        onSuggestion(suggestion.text)
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: suggestion.symbol)
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(Color.accentColor)
                                .frame(width: 20)
                            Text(suggestion.text)
                                .font(.system(.subheadline, design: .rounded).weight(.medium))
                                .foregroundStyle(.primary)
                                .multilineTextAlignment(.leading)
                            Spacer(minLength: 0)
                            Image(systemName: "square.and.pencil")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(.tertiary)
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 11)
                        .frame(maxWidth: 340)
                        .background(
                            RoundedRectangle(cornerRadius: 16, style: .continuous)
                                .fill(Color.primary.opacity(0.05))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 16, style: .continuous)
                                .strokeBorder(Color.primary.opacity(0.06), lineWidth: 0.75)
                        )
                        .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .accessibilityHint("Puts this prompt in the message field")
                }
            }
            .padding(.horizontal, 6)

            Spacer(minLength: 20)
        }
        .frame(maxWidth: .infinity)
    }
}

// MARK: - Celestial backdrop

struct CelesteChatBackdrop: View {
    var mood: HaloMood = .idle
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        // Bed draws on the top half of the chat panel. Do not layer another
        // gradient or artificial stars on top of the shader's glints.
        GeometryReader { proxy in
            CelesteHalo(mood: mood)
                .frame(width: proxy.size.width, height: proxy.size.height * 0.5)
        }
        .background(colorScheme == .dark ? Color.black : Color.white)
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
