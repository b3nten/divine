import SwiftUI

// Sheets opened from chat: model details (catalog capabilities, thread
// policy, identifiers) and a simple attachment viewer.

struct ModelDetailsSheet: View {
    @ObservedObject var store: ChatStore
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    modelCard
                    policyCard
                    if let worker = store.transcript.options.worker {
                        workerCard(worker)
                    }
                    threadCard
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 12)
            }
            .background(.background)
            .navigationTitle("Model Details")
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
    }

    // MARK: Cards

    private var modelCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center, spacing: 10) {
                CelesteMark(size: 30)
                VStack(alignment: .leading, spacing: 2) {
                    Text(store.transcript.modelLabel)
                        .font(.system(.headline, design: .rounded).weight(.semibold))
                        .lineLimit(2)
                    Text(providerLine)
                        .font(.system(.footnote, design: .rounded))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
            }

            if let reasoning = store.transcript.options.reasoning {
                chipRow(title: "Reasoning", chips: [reasoning.label], tint: .accentColor)
            }

            if let details = store.modelDetail {
                capabilityChips(details)
                VStack(spacing: 0) {
                    if let context = ChatFormat.tokenCount(details.context ?? store.transcript.options.context_window) {
                        infoRow("Context window", context)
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
                    ProgressView().controlSize(.small)
                    Text("Reading the model catalog…")
                        .font(.system(.footnote, design: .rounded))
                        .foregroundStyle(.secondary)
                }
            } else if let error = store.providersError {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Couldn't load the model catalog: \(error)")
                        .font(.system(.footnote, design: .rounded))
                        .foregroundStyle(.secondary)
                    Button("Try Again") {
                        Task { await store.loadProvidersIfNeeded() }
                    }
                    .buttonStyle(.glass)
                }
            } else if store.providers != nil {
                if let context = ChatFormat.tokenCount(store.transcript.options.context_window) {
                    infoRow("Context window", context)
                }
                Text("No catalog details are published for this model.")
                    .font(.system(.footnote, design: .rounded))
                    .foregroundStyle(.secondary)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(cardBackground)
    }

    private var policyCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Thread Policy")
                .font(.system(.subheadline, design: .rounded).weight(.semibold))

            policyRow(
                symbol: ChatPermissionOption.symbol(store.transcript.permission),
                title: "Permission",
                value: ChatPermissionOption.label(store.transcript.permission),
                detail: ChatPermissionOption.all.first { $0.value == store.transcript.permission }?.detail
            ) {
                Menu {
                    ForEach(ChatPermissionOption.all, id: \.value) { option in
                        Button {
                            store.setPermission(option.value)
                        } label: {
                            Label(option.label, systemImage: option.symbol)
                        }
                    }
                } label: {
                    pickerLabel
                }
                .tint(.accentColor)
                .disabled(!store.canUseThreadTools)
            }

            Divider()

            policyRow(
                symbol: ChatApprovalOption.symbol(store.transcript.approvalMode),
                title: "Approval",
                value: ChatApprovalOption.label(store.transcript.approvalMode),
                detail: ChatApprovalOption.all.first { $0.value == store.transcript.approvalMode }?.detail
            ) {
                Menu {
                    ForEach(ChatApprovalOption.all, id: \.value) { option in
                        Button {
                            store.setApproval(option.value)
                        } label: {
                            Label(option.label, systemImage: option.symbol)
                        }
                    }
                } label: {
                    pickerLabel
                }
                .tint(.accentColor)
                .disabled(!store.canUseThreadTools)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(cardBackground)
    }

    private func workerCard(_ worker: WireModelConfig) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Worker")
                .font(.system(.subheadline, design: .rounded).weight(.semibold))
            HStack(spacing: 8) {
                Image(systemName: "person.2")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Color.accentColor)
                Text("\(worker.provider) · \(worker.model)")
                    .font(.system(.footnote, design: .rounded).weight(.medium))
                if let reasoning = worker.reasoning {
                    Text(reasoning.label)
                        .font(.system(.caption2, design: .rounded).weight(.semibold))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Capsule().fill(Color.primary.opacity(0.06)))
                }
            }
            Text("Delegated workers use this model for subagent threads.")
                .font(.system(.caption, design: .rounded))
                .foregroundStyle(.secondary)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(cardBackground)
    }

    private var threadCard: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Thread")
                .font(.system(.subheadline, design: .rounded).weight(.semibold))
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
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(cardBackground)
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

    private var pickerLabel: some View {
        HStack(spacing: 4) {
            Text("Change")
            Image(systemName: "chevron.up.chevron.down")
                .font(.system(size: 10, weight: .semibold))
        }
        .font(.system(.footnote, design: .rounded).weight(.semibold))
    }

    private func policyRow<Accessory: View>(
        symbol: String,
        title: String,
        value: String,
        detail: String?,
        @ViewBuilder accessory: () -> Accessory
    ) -> some View {
        HStack(alignment: .top, spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(Color.accentColor.opacity(0.12))
                Image(systemName: symbol)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Color.accentColor)
            }
            .frame(width: 30, height: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text("\(title) · \(value)")
                    .font(.system(.footnote, design: .rounded).weight(.semibold))
                if let detail {
                    Text(detail)
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 6)
            accessory()
        }
    }

    private func capabilityChips(_ details: WireModelDetails) -> some View {
        var chips: [(String, String, Color)] = []
        if details.tools == true { chips.append(("Tools", "wrench.and.screwdriver", .accentColor)) }
        if details.reasoning == true { chips.append(("Reasoning", "sparkles", .purple)) }
        if details.image { chips.append(("Vision", "photo", .blue)) }
        if details.pdf { chips.append(("PDF", "doc.richtext", .teal)) }
        if details.text == true { chips.append(("Text", "text.alignleft", .secondary)) }
        if details.deprecated { chips.append(("Deprecated", "exclamationmark.triangle", .orange)) }
        return Group {
            if !chips.isEmpty {
                ChatFlowLayout(spacing: 6, lineSpacing: 6) {
                    ForEach(Array(chips.enumerated()), id: \.offset) { _, chip in
                        HStack(spacing: 5) {
                            Image(systemName: chip.1)
                                .font(.system(size: 10.5, weight: .semibold))
                            Text(chip.0)
                                .font(.system(.caption, design: .rounded).weight(.semibold))
                        }
                        .foregroundStyle(chip.2)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(Capsule().fill(chip.2.opacity(0.11)))
                    }
                }
            }
        }
    }

    private func chipRow(title: String, chips: [String], tint: Color) -> some View {
        HStack(spacing: 6) {
            Text(title.uppercased())
                .font(.system(size: 10, weight: .semibold, design: .rounded))
                .tracking(0.7)
                .foregroundStyle(.secondary)
            ForEach(chips, id: \.self) { chip in
                Text(chip)
                    .font(.system(.caption, design: .rounded).weight(.semibold))
                    .foregroundStyle(tint)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(Capsule().fill(tint.opacity(0.12)))
            }
        }
    }

    private func infoRow(_ title: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(title)
                .font(.system(.footnote, design: .rounded))
                .foregroundStyle(.secondary)
            Spacer(minLength: 8)
            Text(value)
                .font(.system(.footnote, design: .rounded).weight(.medium))
                .multilineTextAlignment(.trailing)
                .lineLimit(2)
                .truncationMode(.middle)
                .textSelection(.enabled)
        }
        .padding(.vertical, 6)
    }

    private var cardBackground: some View {
        RoundedRectangle(cornerRadius: 20, style: .continuous)
            .fill(Color.primary.opacity(0.045))
            .overlay(
                RoundedRectangle(cornerRadius: 20, style: .continuous)
                    .strokeBorder(Color.primary.opacity(0.06), lineWidth: 0.75)
            )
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
                        Image(systemName: attachment.isPDF ? "doc.richtext" : "doc")
                            .font(.system(size: 54, weight: .regular))
                            .foregroundStyle(Color.accentColor)
                        Text(attachment.displayName)
                            .font(.system(.headline, design: .rounded))
                        Text("\(attachment.mediaType) · \(attachment.byteCountText)")
                            .font(.system(.footnote, design: .rounded))
                            .foregroundStyle(.secondary)
                    }
                    .padding()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .background(.background)
            .navigationTitle(attachment.displayName)
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
