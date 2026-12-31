import SwiftUI

// Read-only catalog and thread information, and an attachment viewer.

struct ModelDetailsSheet: View {
    @ObservedObject var store: ChatStore
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    modelCard
                    threadCard
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 12)
            }
            .background(AngelPalette.canvas(scheme).ignoresSafeArea())
            .navigationTitle("Thread Info")
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task { await store.loadProvidersIfNeeded() }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(AngelPalette.canvas(scheme))
    }

    // MARK: Cards

    private var modelCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center, spacing: 10) {
                CelesteMark(size: 30)
                VStack(alignment: .leading, spacing: 2) {
                    Text(store.transcript.modelLabel)
                        .font(AngelFont.display(.headline, weight: .semibold))
                        .foregroundStyle(AngelPalette.pearl(scheme))
                        .lineLimit(2)
                    Text(providerLine)
                        .font(AngelFont.mono(.footnote))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
            }

            if let reasoning = store.transcript.options.reasoning {
                HStack(spacing: 6) {
                    Text("REASONING")
                        .font(AngelFont.tag(9.5))
                        .tracking(0.8)
                        .foregroundStyle(AngelPalette.muted(scheme))
                    PixelTag(text: reasoning.label, glyph: .bolt, tint: AngelPalette.lavender(scheme))
                }
            }

            if let details = store.modelDetail {
                capabilityChips(details)
                VStack(spacing: 0) {
                    if let context = ChatFormat.tokenCount(details.context ?? store.transcript.options.context_window) {
                        badgeRow("Context window", context, glyph: .compress, tint: AngelPalette.mint(scheme))
                    }
                    if let output = ChatFormat.tokenCount(details.max_output) {
                        infoRow("Max output", output)
                    }
                    if !details.efforts.isEmpty {
                        infoRow("Reasoning levels", details.efforts.joined(separator: ", "))
                    }
                }
            } else if store.providersLoading {
                HStack(spacing: 8) {
                    PixelSpinner(size: 12)
                    Text("Reading the model catalog…")
                        .font(AngelFont.mono(.footnote))
                        .foregroundStyle(AngelPalette.muted(scheme))
                }
            } else if let error = store.providersError {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .top, spacing: 7) {
                        PixelIcon(glyph: .warning, size: 12, color: AngelPalette.crimson(scheme))
                        Text("Couldn't load the model catalog: \(error)")
                            .font(AngelFont.body(.footnote))
                            .foregroundStyle(AngelPalette.muted(scheme))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Button("Try Again") {
                        Task { await store.loadProvidersIfNeeded() }
                    }
                    .buttonStyle(LibraryPixelButtonStyle(prominent: false, compact: true))
                }
            } else if store.providers != nil {
                if let context = ChatFormat.tokenCount(store.transcript.options.context_window) {
                    badgeRow("Context window", context, glyph: .compress, tint: AngelPalette.mint(scheme))
                }
                Text("No catalog details are published for this model.")
                    .font(AngelFont.mono(.footnote))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.42 : 0.5),
            corner: 4,
            shadowOffset: 3
        )
    }

    private var threadCard: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                PixelIcon(glyph: .chat, size: 10, color: AngelPalette.lavender(scheme))
                Text("THREAD")
                    .font(AngelFont.tag(11))
                    .tracking(1.0)
                    .foregroundStyle(AngelPalette.lavender(scheme))
            }
            .padding(.bottom, 8)
            infoRow("Title", store.title)
            if let id = store.threadID {
                infoRow("Thread", "#\(id)")
            } else {
                infoRow("Thread", "Created when the first connection opens")
            }
            infoRow("Session", "\(store.session.title) · #\(store.session.id)")
            infoRow("Workspace", store.workspace.name)
            if let directory = store.workspace.directory, !directory.isEmpty {
                infoRow("Directory", directory)
            }
            infoRow("Connection", connectionLabel)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.border(scheme),
            corner: 4,
            shadowOffset: 3
        )
    }

    // MARK: Pieces

    private var providerLine: String {
        let provider = store.transcript.options.provider
        return provider.isEmpty ? "Provider default" : provider
    }

    private var connectionLabel: String {
        switch store.phase {
        case .idle: return "Idle"
        case .connecting: return "Connecting…"
        case .live: return "Live"
        case .reconnecting(let attempt): return "Reconnecting (attempt \(attempt))"
        case .failed(let message): return "Offline — \(message)"
        }
    }

    private func capabilityChips(_ details: WireModelDetails) -> some View {
        var chips: [(String, PixelGlyph, Color)] = []
        if details.tools == true { chips.append(("Tools", .sliders, AngelPalette.cerulean(scheme))) }
        if details.reasoning == true { chips.append(("Reasoning", .bolt, AngelPalette.lavender(scheme))) }
        if details.image { chips.append(("Vision", .eye, AngelPalette.rose(scheme))) }
        if details.pdf { chips.append(("PDF", .file, AngelPalette.mint(scheme))) }
        if details.text == true { chips.append(("Text", .file, AngelPalette.muted(scheme))) }
        if details.deprecated { chips.append(("Deprecated", .warning, AngelPalette.gold(scheme))) }
        return Group {
            if !chips.isEmpty {
                ChatFlowLayout(spacing: 6, lineSpacing: 6) {
                    ForEach(Array(chips.enumerated()), id: \.offset) { _, chip in
                        PixelTag(text: chip.0, glyph: chip.1, tint: chip.2)
                    }
                }
            }
        }
    }

    private func infoRow(_ title: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(title.uppercased())
                .font(AngelFont.tag(9.5))
                .tracking(0.6)
                .foregroundStyle(AngelPalette.muted(scheme))
            Spacer(minLength: 8)
            Text(value)
                .font(AngelFont.mono(.footnote, weight: .medium))
                .foregroundStyle(AngelPalette.pearl(scheme))
                .multilineTextAlignment(.trailing)
                .lineLimit(2)
                .truncationMode(.middle)
                .textSelection(.enabled)
        }
        .padding(.vertical, 6)
    }

    private func badgeRow(_ title: String, _ value: String, glyph: PixelGlyph, tint: Color) -> some View {
        HStack(alignment: .center, spacing: 12) {
            Text(title.uppercased())
                .font(AngelFont.tag(9.5))
                .tracking(0.6)
                .foregroundStyle(AngelPalette.muted(scheme))
            Spacer(minLength: 8)
            PixelTag(text: value, glyph: glyph, tint: tint)
        }
        .padding(.vertical, 6)
    }
}

/// Wraps chips onto as many lines as needed.
struct ChatFlowLayout: Layout {
    var spacing: CGFloat = 6
    var lineSpacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var rowHeight: CGFloat = 0
        var widest: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > maxWidth {
                x = 0
                y += rowHeight + lineSpacing
                rowHeight = 0
            }
            x += size.width + spacing
            widest = max(widest, x - spacing)
            rowHeight = max(rowHeight, size.height)
        }
        let width = maxWidth.isFinite ? min(widest, maxWidth) : widest
        return CGSize(width: width, height: y + rowHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let maxWidth = bounds.width
        var x: CGFloat = 0
        var y: CGFloat = 0
        var rowHeight: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > maxWidth {
                x = 0
                y += rowHeight + lineSpacing
                rowHeight = 0
            }
            subview.place(
                at: CGPoint(x: bounds.minX + x, y: bounds.minY + y),
                proposal: ProposedViewSize(size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
        }
    }
}

struct AttachmentViewer: View {
    let attachment: ChatAttachment
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        NavigationStack {
            Group {
                if attachment.isImage, let image = ChatImageCache.image(for: attachment) {
                    ScrollView([.vertical]) {
                        Image(platformImage: image)
                            .resizable()
                            .scaledToFit()
                            .frame(maxWidth: .infinity)
                            .padding(12)
                    }
                } else {
                    VStack(spacing: 14) {
                        PixelIcon(
                            glyph: .file,
                            size: 48,
                            color: AngelPalette.lavender(scheme)
                        )
                        Text(attachment.displayName)
                            .font(AngelFont.display(.headline, weight: .semibold))
                            .foregroundStyle(AngelPalette.pearl(scheme))
                            .multilineTextAlignment(.center)
                        Text("\(attachment.mediaType) · \(attachment.byteCountText)")
                            .font(AngelFont.mono(.footnote))
                            .foregroundStyle(AngelPalette.muted(scheme))
                    }
                    .padding(.horizontal, 20)
                    .padding(.vertical, 18)
                    .pixelPanel(
                        fill: AngelPalette.surface(scheme),
                        border: AngelPalette.border(scheme),
                        corner: 4,
                        shadowOffset: 2
                    )
                    .padding()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .background(AngelPalette.canvas(scheme).ignoresSafeArea())
            .navigationTitle(attachment.displayName)
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .presentationBackground(AngelPalette.canvas(scheme))
    }
}
