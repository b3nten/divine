import SwiftUI

/// A session occupies a single navigation destination, even after switching threads.
struct LibrarySessionView: View {
    @StateObject private var model: LibrarySessionModel
    @Environment(\.colorScheme) private var scheme

    init(remote: Remote, workspace: Workspace, session: SessionInfo) {
        _model = StateObject(wrappedValue: LibrarySessionModel(remote: remote, workspace: workspace, session: session))
    }

    var body: some View {
        Group {
            if let chat = model.chat {
                ChatView(store: chat)
                    .id(ObjectIdentifier(chat))
                    .environmentObject(model)
            } else if let message = model.errorMessage {
                ScrollView {
                    LibraryEmptyCard(
                        symbol: "exclamationmark.bubble",
                        title: "Couldn’t Open Session",
                        message: message,
                        actionTitle: "Try Again",
                        actionSymbol: "arrow.clockwise",
                        action: { Task { await model.open() } }
                    )
                    .padding(.top, 44)
                    .padding(.horizontal, 16)
                }
                .background(AngelPalette.canvas(scheme).ignoresSafeArea())
            } else {
                VStack(spacing: 14) {
                    AnimatedCelesteMark(size: 48, isAnimating: true)
                    HStack(spacing: 8) {
                        PixelSpinner(size: 16)
                        Text("OPENING CONVERSATION…")
                            .font(AngelFont.tag(10))
                            .tracking(1.0)
                            .foregroundStyle(AngelPalette.lavender(scheme))
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(AngelPalette.canvas(scheme).ignoresSafeArea())
                .accessibilityElement(children: .combine)
                .accessibilityLabel(Text("Opening conversation…"))
            }
        }
        .task { await model.open() }
        .sheet(isPresented: $model.showingThreads) {
            ThreadList(model: model)
        }
    }
}

private struct ThreadList: View {
    @ObservedObject var model: LibrarySessionModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var pendingDelete: ThreadInfo?

    var body: some View {
        NavigationStack {
            List {
                if let error = model.errorMessage {
                    LibraryErrorRow(
                        message: error, retry: { Task { await model.refresh() } },
                        dismiss: { model.errorMessage = nil }
                    ).pixelPlainRow()
                }
                Section {
                    ForEach(model.threads) { thread in
                        threadRow(thread)
                    }
                } header: {
                    if !model.threads.isEmpty {
                        LibrarySectionHeader(
                            title: "Threads",
                            symbol: "bubble.left.and.bubble.right",
                            count: model.threads.count
                        )
                    }
                }
            }
            .pixelListCanvas()
            .disabled(model.isLoading)
            .overlay {
                if model.isLoading {
                    HStack(spacing: 8) {
                        PixelSpinner(size: 16)
                        Text("SYNCING THREADS")
                            .font(AngelFont.tag(10))
                            .tracking(1.0)
                            .foregroundStyle(AngelPalette.lavender(scheme))
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .pixelPanel(
                        fill: AngelPalette.surface(scheme),
                        border: AngelPalette.lavender(scheme).opacity(0.5),
                        corner: 4,
                        shadowOffset: 2
                    )
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel(Text("Loading threads"))
                }
            }
            .navigationTitle("Threads")
            .navigationSubtitle(model.session.title)
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }
                }
                ToolbarItem(placement: .primaryAction) {
                    Button("New Thread", systemImage: "plus") { Task { await model.newThread() } }
                        .disabled(model.isLoading)
                }
            }
            .task { await model.refresh() }
            .refreshable { await model.refresh() }
            .confirmationDialog(
                "Delete this thread?", isPresented: Binding(
                    get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }
                ), titleVisibility: .visible, presenting: pendingDelete
            ) { thread in
                Button("Delete Thread", role: .destructive) { Task { await model.delete(thread.id) } }
            } message: { thread in
                Text("This permanently removes “\(thread.title)” and its history.")
            }
        }
        .presentationBackground(AngelPalette.canvas(scheme))
    }

    private func threadRow(_ thread: ThreadInfo) -> some View {
        let isMain = thread.id == model.session.main_thread_id
        let isCurrent = thread.id == model.chat?.threadID
        return Button {
            model.select(.attach(thread))
        } label: {
            HStack(alignment: .top, spacing: 10) {
                LibraryEmblem(symbol: "bubble.left.and.bubble.right", size: 30)
                VStack(alignment: .leading, spacing: 3) {
                    Text(thread.title)
                        .font(.library(.body, .medium))
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                        .foregroundStyle(AngelPalette.pearl(scheme))
                    HStack(spacing: 5) {
                        Text("#\(thread.id)")
                            .font(AngelFont.tag(9))
                            .tracking(0.5)
                            .foregroundStyle(AngelPalette.muted(scheme))
                        if isMain {
                            PixelTag(text: "Main", glyph: .star4, tint: AngelPalette.gold(scheme))
                        }
                        if isCurrent {
                            PixelTag(text: "Active", glyph: .check, tint: AngelPalette.mint(scheme))
                        }
                        if thread.options.worker != nil {
                            PixelTag(text: "Worker", glyph: .workers, tint: AngelPalette.cerulean(scheme))
                        }
                    }
                    Text("\(LibrarySupport.humanize(thread.permission)) · \(LibraryProvider.displayName(thread.options.provider)) · \(thread.options.model)")
                        .font(AngelFont.mono(.caption2))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Spacer(minLength: 0)
                PixelIcon(
                    glyph: isCurrent ? .check : .chevronRight,
                    size: 10,
                    color: isCurrent ? AngelPalette.mint(scheme) : AngelPalette.muted(scheme).opacity(0.7)
                )
                .padding(.top, 2)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .pixelListRow()
        .swipeActions(allowsFullSwipe: false) {
            if !isCurrent {
                Button("Delete", systemImage: "trash", role: .destructive) { pendingDelete = thread }
            }
        }
    }
}
