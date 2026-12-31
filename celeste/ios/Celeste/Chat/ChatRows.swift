import SwiftUI

// Transcript rows tuned for bEd-level information density in a retro pixel
// angelcore voice: editorial left-rail messages, folded WorkBurst summaries
// with DNA telemetry and touched-file chips, ultra-compact one-line tool and
// thought rows, and an upgraded detail sheet with diff/ANSI visualizers.

// MARK: - Item dispatcher

struct TimelineItemRow: View {
    let item: TimelineItem
    let approvals: [ChatApproval]
    var showsAssistantHeader: Bool = true
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }
    var onOpenFile: ((String) -> Void)? = nil
    var onSelectTool: (ToolEntry) -> Void = { _ in }

    var body: some View {
        switch item {
        case .user(let bubble):
            UserBubbleRow(bubble: bubble, onOpenAttachment: onOpenAttachment)
        case .assistantText(let textItem):
            AssistantTextRow(item: textItem, showsHeader: showsAssistantHeader)
        case .reasoning(let reasoning):
            ReasoningRow(item: reasoning, standalone: true)
        case .tool(let tool):
            ToolRow(
                tool: tool,
                approval: approvals.first { $0.id == tool.approvalID },
                standalone: true,
                onOpenAttachment: onOpenAttachment,
                onOpenFile: onOpenFile,
                onSelect: onSelectTool)
        case .notice(let row):
            NoticeRowView(row: row)
        case .compaction(let row):
            CompactionRowView(row: row)
        case .status(let row):
            StatusRowView(row: row)
        case .configured(let row):
            ConfiguredRowView(row: row)
        case .error(let row):
            ErrorRowView(row: row)
        }
    }
}

// MARK: - Tool glyph mapping

enum ToolGlyphs {
    static func category(_ name: String) -> PixelGlyph {
        switch ChatTimeline.category(of: name) {
        case .edit:
            return name == "write" ? .write : .edit
        case .read:
            return .file
        case .command:
            return .terminal
        case .search:
            return ["web_search", "web_fetch", "fetch"].contains(name) ? .web : .search
        case .other:
            if name.contains("agent") || name.contains("worker") { return .workers }
            return .bolt
        }
    }

    static func categoryTint(_ name: String, scheme: ColorScheme) -> Color {
        switch ChatTimeline.category(of: name) {
        case .edit: return AngelPalette.mint(scheme)
        case .read: return AngelPalette.muted(scheme)
        case .command: return AngelPalette.cerulean(scheme)
        case .search: return AngelPalette.lavender(scheme)
        case .other: return AngelPalette.gold(scheme)
        }
    }

    static func status(_ status: ToolRunState, approval: ChatApproval?) -> PixelGlyph {
        if approval != nil { return .shield }
        switch status {
        case .pending, .running: return .bolt
        case .ok: return .check
        case .failed, .invalidArguments, .denied: return .cross
        case .timedOut, .cancelled: return .warning
        }
    }

    static func statusTint(_ status: ToolRunState, approval: ChatApproval?, scheme: ColorScheme) -> Color {
        if approval != nil { return AngelPalette.gold(scheme) }
        switch status {
        case .pending, .running: return AngelPalette.lavender(scheme)
        case .ok: return AngelPalette.mint(scheme)
        case .failed, .invalidArguments, .denied: return AngelPalette.crimson(scheme)
        case .timedOut, .cancelled: return AngelPalette.gold(scheme)
        }
    }
}

// MARK: - Shared editorial message block

/// Shared left-rail message container used consistently by User, Celeste, and
/// Worker messages — no surrounding box or card fill, just a crisp vertical
/// left border rail so all voices align cleanly to the same column.
struct TranscriptMessageBlock<Content: View>: View {
    let rail: Color
    @ViewBuilder var content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            content()
        }
        .padding(.leading, 12)
        .padding(.vertical, 3)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .leading) {
            RoundedRectangle(cornerRadius: 1.5, style: .circular)
                .fill(rail)
                .frame(width: 3)
                .padding(.vertical, 2)
        }
    }
}

// MARK: - User

struct UserBubbleRow: View {
    let bubble: UserBubble
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let rose = AngelPalette.rose(scheme)
        TranscriptMessageBlock(rail: rose) {
            HStack(spacing: 6) {
                Text("YOU")
                    .font(AngelFont.tag(10))
                    .tracking(0.9)
                    .foregroundStyle(rose)
                if !bubble.attachments.isEmpty {
                    Text("· \(bubble.attachments.count) ATTACHMENT\(bubble.attachments.count == 1 ? "" : "S")")
                        .font(AngelFont.tag(9.5))
                        .tracking(0.5)
                        .foregroundStyle(AngelPalette.muted(scheme))
                }
                Spacer(minLength: 0)
            }
            if !bubble.attachments.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(Array(bubble.attachments.enumerated()), id: \.offset) { _, attachment in
                            Button { onOpenAttachment(attachment) } label: {
                                AttachmentThumbnail(attachment: attachment, tinted: true)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            if !bubble.text.isEmpty {
                Text(bubble.text)
                    .font(AngelFont.body(.body))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .textSelection(.enabled)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .contain)
    }
}

struct AttachmentThumbnail: View {
    let attachment: ChatAttachment
    var tinted = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        if attachment.isImage, let image = ChatImageCache.image(for: attachment) {
            Image(platformImage: image)
                .resizable()
                .scaledToFill()
                .frame(width: 160, height: 118)
                .clipShape(RoundedRectangle(cornerRadius: 4, style: .circular))
                .overlay(
                    RoundedRectangle(cornerRadius: 4, style: .circular)
                        .strokeBorder(
                            tinted
                                ? AngelPalette.rose(scheme).opacity(0.55)
                                : AngelPalette.border(scheme),
                            lineWidth: 1)
                )
                .accessibilityLabel(attachment.displayName)
        } else {
            FileAttachmentChip(attachment: attachment, onLight: tinted)
        }
    }
}

struct FileAttachmentChip: View {
    let attachment: ChatAttachment
    var onLight = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 7) {
            PixelIcon(glyph: .file, size: 13, color: AngelPalette.rose(scheme))
            VStack(alignment: .leading, spacing: 1) {
                Text(attachment.displayName)
                    .font(AngelFont.mono(size: 11, weight: .semibold))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(attachment.byteCountText)
                    .font(AngelFont.mono(size: 9.5))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .frame(maxWidth: 220)
        .pixelPanel(fill: AngelPalette.surface(scheme), corner: 4, shadowOffset: 0)
    }
}

// MARK: - Assistant

struct AssistantTextRow: View {
    let item: AssistantTextItem
    var showsHeader: Bool = true
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let lavender = AngelPalette.lavender(scheme)
        TranscriptMessageBlock(rail: lavender) {
            if showsHeader {
                HStack(spacing: 6) {
                    AnimatedCelesteMark(size: 17, isAnimating: false)
                    Text("CELESTE")
                        .font(AngelFont.tag(10))
                        .tracking(0.9)
                        .foregroundStyle(lavender)
                    Spacer(minLength: 0)
                }
            }
            MarkdownView(text: item.text)
            footer
        }
    }

    @ViewBuilder private var footer: some View {
        if item.interrupted {
            HStack(spacing: 6) {
                PixelTag(text: "Interrupted", glyph: .warning, tint: AngelPalette.gold(scheme))
                Spacer(minLength: 0)
            }
            .padding(.top, 1)
        }
    }
}

// MARK: - Computed reasoning rows

struct ReasoningRow: View {
    let item: ReasoningItem
    var standalone: Bool = false
    @State private var expanded = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Group {
            if standalone {
                row
                    .pixelPanel(fill: AngelPalette.surface(scheme), corner: 4, shadowOffset: 1.5)
            } else {
                row
            }
        }
    }

    private var row: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                AngelHaptics.tap()
                withAnimation(.snappy(duration: 0.2)) { expanded.toggle() }
            } label: {
                HStack(spacing: 7) {
                    Text("✦")
                        .font(AngelFont.mono(size: 12, weight: .bold))
                        .foregroundStyle(AngelPalette.lavender(scheme))
                    Text("COMPUTED")
                        .font(AngelFont.tag(10.5))
                        .tracking(0.7)
                        .foregroundStyle(AngelPalette.lavender(scheme).opacity(0.95))
                    if item.interrupted {
                        Text("INTERRUPTED")
                            .font(AngelFont.tag(9))
                            .tracking(0.4)
                            .foregroundStyle(AngelPalette.gold(scheme))
                    }
                    Spacer(minLength: 0)
                    PixelIcon(glyph: .chevronRight, size: 10, color: AngelPalette.muted(scheme))
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                }
                .padding(.horizontal, 11)
                .frame(minHeight: standalone ? 44 : 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(expanded ? "Hide computed reasoning" : "Show computed reasoning")

            if expanded {
                Text(item.text)
                    .font(AngelFont.mono(size: 12.5))
                    .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.88))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 10)
                    .overlay(alignment: .leading) {
                        Rectangle()
                            .fill(AngelPalette.lavender(scheme).opacity(0.5))
                            .frame(width: 2)
                    }
                    .padding(.horizontal, 11)
                    .padding(.bottom, 10)
            }
        }
    }
}

// MARK: - Work burst

struct WorkBurstRow: View {
    let burst: WorkBurst
    let approvals: [ChatApproval]
    let isExpanded: Bool
    var onToggle: () -> Void
    var onOpenFile: ((String) -> Void)? = nil
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }
    var onSelectTool: (ToolEntry) -> Void = { _ in }
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            header
            if isExpanded {
                expandedBody
            }
        }
    }

    // MARK: Header

    private var header: some View {
        Button {
            AngelHaptics.tap()
            onToggle()
        } label: {
            HStack(spacing: 8) {
                PixelIcon(
                    glyph: isExpanded ? .chevronDown : .chevronRight,
                    size: 10,
                    color: AngelPalette.muted(scheme))
                statusGlyph
                Text(compactLabel)
                    .font(AngelFont.tag(10.5))
                    .tracking(0.8)
                    .foregroundStyle(titleColor)
                    .lineLimit(1)
                if burst.failed > 0 && !burst.needsApproval && !burst.active {
                    PixelTag(text: "\(burst.failed) ERR", tint: AngelPalette.crimson(scheme))
                }
                Spacer(minLength: 8)
                if burst.stepCount > 0 {
                    PixelDNABar(
                        edits: burst.edits,
                        commands: burst.commands,
                        inspects: burst.reads + burst.searches,
                        thoughts: burst.thoughts,
                        failed: burst.failed,
                        width: 78,
                        height: 6)
                }
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: borderColor,
            corner: 4,
            shadowOffset: 1.5)
        .accessibilityLabel("\(burst.summaryTitle), \(isExpanded ? "expanded" : "collapsed")")
        .accessibilityHint(isExpanded ? "Collapse work details" : "Expand work details")
    }

    private var compactLabel: String {
        if burst.needsApproval { return "APPROVAL" }
        if burst.active { return "WORKING" }
        return "\(burst.stepCount) \(burst.stepCount == 1 ? "STEP" : "STEPS")"
    }

    @ViewBuilder private var statusGlyph: some View {
        if burst.needsApproval {
            PixelIcon(glyph: .shield, size: 12, color: AngelPalette.gold(scheme))
        } else if burst.active {
            PixelSpinner(size: 12, color: AngelPalette.lavender(scheme))
        } else if burst.failed > 0 {
            PixelIcon(glyph: .warning, size: 12, color: AngelPalette.crimson(scheme))
        } else {
            PixelIcon(glyph: .check, size: 12, color: AngelPalette.mint(scheme))
        }
    }

    private var titleColor: Color {
        if burst.needsApproval { return AngelPalette.gold(scheme) }
        if burst.active { return AngelPalette.lavender(scheme) }
        return AngelPalette.pearl(scheme)
    }

    private var borderColor: Color {
        if burst.needsApproval { return AngelPalette.gold(scheme).opacity(0.75) }
        if burst.failed > 0 { return AngelPalette.crimson(scheme).opacity(0.55) }
        return AngelPalette.border(scheme)
    }

    // MARK: Expanded body

    private var expandedBody: some View {
        HStack(alignment: .top, spacing: 8) {
            Rectangle()
                .fill(AngelPalette.lavender(scheme).opacity(0.35))
                .frame(width: 2)
            VStack(alignment: .leading, spacing: 6) {
                ForEach(burst.items) { item in
                    switch item {
                    case .reasoning(let reasoning):
                        ReasoningRow(item: reasoning)
                    case .tool(let tool):
                        ToolRow(
                            tool: tool,
                            approval: approvals.first { $0.id == tool.approvalID },
                            onOpenAttachment: onOpenAttachment,
                            onOpenFile: onOpenFile,
                            onSelect: onSelectTool)
                    default:
                        EmptyView()
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.leading, 6)
        .padding(.trailing, 2)
        .padding(.top, 2)
    }
}

// MARK: - Tool row

struct ToolRow: View {
    let tool: ToolEntry
    let approval: ChatApproval?
    var standalone: Bool = false
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }
    var onOpenFile: ((String) -> Void)? = nil
    var onSelect: (ToolEntry) -> Void = { _ in }
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Group {
            if standalone {
                row.pixelPanel(fill: AngelPalette.surface(scheme), corner: 4, shadowOffset: 1.5)
            } else {
                row
            }
        }
    }

    private var row: some View {
        Button {
            AngelHaptics.tap()
            onSelect(tool)
        } label: {
            HStack(spacing: 8) {
                statusGlyph
                PixelIcon(
                    glyph: ToolGlyphs.category(tool.name),
                    size: 13,
                    color: ToolGlyphs.categoryTint(tool.name, scheme: scheme))
                Text(tool.title)
                    .font(AngelFont.mono(size: 12.5, weight: .semibold))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .lineLimit(1)
                    .layoutPriority(1)
                if let target = targetText {
                    Text(target)
                        .font(AngelFont.mono(size: 12))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Spacer(minLength: 6)
                trailing
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .frame(minHeight: standalone ? 44 : 40)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(tool.title), \(tool.statusLabel)")
        .accessibilityHint("Shows tool details")
    }

    @ViewBuilder private var statusGlyph: some View {
        if approval != nil {
            PixelIcon(glyph: .shield, size: 11, color: AngelPalette.gold(scheme))
        } else if tool.review?.reviewing == true || tool.status.isActive {
            PixelSpinner(size: 11, color: AngelPalette.lavender(scheme))
        } else {
            PixelIcon(
                glyph: ToolGlyphs.status(tool.status, approval: nil),
                size: 10,
                color: ToolGlyphs.statusTint(tool.status, approval: nil, scheme: scheme))
        }
    }

    @ViewBuilder private var trailing: some View {
        if approval != nil {
            PixelTag(text: "Approve", glyph: .shield, tint: AngelPalette.gold(scheme))
        } else if tool.status.isFailure {
            Text(shortFailureLabel)
                .font(AngelFont.tag(9))
                .tracking(0.4)
                .foregroundStyle(AngelPalette.crimson(scheme))
                .lineLimit(1)
        } else if let duration = tool.output?.durationLabel {
            Text(duration)
                .font(AngelFont.mono(size: 10))
                .foregroundStyle(AngelPalette.muted(scheme))
                .lineLimit(1)
        }
    }

    private var targetText: String? {
        if let command = ChatTimeline.command(from: tool.arguments) { return "$ " + command }
        if let path = ChatTimeline.path(from: tool.arguments) { return path }
        if let summary = tool.summaryLine { return summary }
        return nil
    }

    private var shortFailureLabel: String {
        switch tool.status {
        case .invalidArguments: return "INVALID"
        case .failed: return "FAILED"
        case .timedOut: return "TIMED OUT"
        case .cancelled: return "CANCELLED"
        case .denied(let by): return by == "user" ? "DENIED" : "BLOCKED"
        default: return ""
        }
    }
}

// MARK: - Tool detail sheet

struct ToolDetailSheet: View {
    let tool: ToolEntry
    let approval: ChatApproval?
    var onOpenFile: ((String) -> Void)? = nil
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var viewedAttachment: SheetAttachment?

    var body: some View {
        NavigationStack {
            ScrollView {
                ToolDetailView(
                    tool: tool,
                    approval: approval,
                    onOpenAttachment: { attachment in
                        viewedAttachment = SheetAttachment(attachment: attachment)
                    },
                    onOpenFile: onOpenFile)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
            }
            .background(AngelPalette.canvas(scheme).ignoresSafeArea())
            .navigationTitle(tool.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .sheet(item: $viewedAttachment) { item in
            AttachmentViewer(attachment: item.attachment)
        }
    }
}

private struct SheetAttachment: Identifiable {
    let id = UUID()
    let attachment: ChatAttachment
}

struct ToolDetailView: View {
    let tool: ToolEntry
    let approval: ChatApproval?
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }
    var onOpenFile: ((String) -> Void)? = nil
    @Environment(\.colorScheme) private var scheme
    @State private var showArguments: Bool
    @State private var copied = false

    init(
        tool: ToolEntry,
        approval: ChatApproval?,
        onOpenAttachment: @escaping (ChatAttachment) -> Void = { _ in },
        onOpenFile: ((String) -> Void)? = nil
    ) {
        self.tool = tool
        self.approval = approval
        self.onOpenAttachment = onOpenAttachment
        self.onOpenFile = onOpenFile
        let structured = ChatDiffBuilder.preview(arguments: tool.arguments, output: tool.output) != nil
            || Self.isTerminal(tool.name)
        _showArguments = State(initialValue: tool.arguments != .null && !structured)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            header
            if let approval {
                approvalBanner(approval)
            }
            if let review = tool.review {
                reviewBanner(review)
            }
            if let preview = diffPreview, !preview.lines.isEmpty {
                diffSection(preview)
            }
            if Self.isTerminal(tool.name) {
                terminalSection
            } else if Self.isFileTool(tool.name) {
                fileSection
            } else {
                outputSection
            }
            writtenSection
            attachmentsSection
            if tool.output?.truncated != nil {
                Text("The tool truncated this output.")
                    .font(AngelFont.mono(size: 10))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
            argumentsDisclosure
            if isEmptyDetail {
                Text(tool.status.isActive ? "Waiting for the call to finish…" : "No details were recorded.")
                    .font(AngelFont.mono(size: 11))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: Header

    private var header: some View {
        HStack(alignment: .center, spacing: 8) {
            PixelIcon(
                glyph: ToolGlyphs.category(tool.name),
                size: 16,
                color: ToolGlyphs.categoryTint(tool.name, scheme: scheme))
            VStack(alignment: .leading, spacing: 1) {
                Text(tool.title)
                    .font(AngelFont.display(size: 15, weight: .bold))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .lineLimit(1)
                Text(tool.name.isEmpty ? "tool" : tool.name)
                    .font(AngelFont.mono(size: 10))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .lineLimit(1)
            }
            Spacer(minLength: 6)
            VStack(alignment: .trailing, spacing: 2) {
                PixelTag(
                    text: tool.statusLabel,
                    glyph: ToolGlyphs.status(tool.status, approval: approval),
                    tint: ToolGlyphs.statusTint(tool.status, approval: approval, scheme: scheme))
                if let duration = tool.output?.durationLabel {
                    Text(duration)
                        .font(AngelFont.mono(size: 10))
                        .foregroundStyle(AngelPalette.muted(scheme))
                }
            }
            copyButton
        }
        .padding(10)
        .pixelPanel(fill: AngelPalette.surface(scheme), corner: 4, shadowOffset: 1.5)
    }

    private var copyButton: some View {
        Button {
            AngelHaptics.tap()
            ChatPasteboard.copy(copyText)
            copied = true
            Task { @MainActor in
                try? await Task.sleep(nanoseconds: 1_500_000_000)
                copied = false
            }
        } label: {
            HStack(spacing: 4) {
                PixelIcon(
                    glyph: copied ? .check : .copy,
                    size: 9,
                    color: copied ? AngelPalette.mint(scheme) : AngelPalette.lavender(scheme))
                Text(copied ? "COPIED" : "COPY")
                    .font(AngelFont.tag(9))
                    .tracking(0.5)
                    .foregroundStyle(copied ? AngelPalette.mint(scheme) : AngelPalette.lavender(scheme))
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 5)
            .background(
                RoundedRectangle(cornerRadius: 2, style: .circular)
                    .fill(AngelPalette.recessed(scheme))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 2, style: .circular)
                    .strokeBorder(AngelPalette.border(scheme), lineWidth: 1)
            )
        }
        .buttonStyle(ChatPixelPressButtonStyle())
        .accessibilityLabel(copied ? "Copied" : "Copy tool details")
    }

    private var copyText: String {
        if let text = tool.output?.text, !text.isEmpty { return text }
        if tool.arguments != .null { return tool.arguments.prettyJSON() }
        return tool.statusLabel
    }

    // MARK: Banners

    private func approvalBanner(_ approval: ChatApproval) -> some View {
        HStack(alignment: .top, spacing: 8) {
            PixelIcon(glyph: .shield, size: 13, color: AngelPalette.gold(scheme))
            VStack(alignment: .leading, spacing: 2) {
                Text("WAITING FOR YOUR APPROVAL")
                    .font(AngelFont.tag(9.5))
                    .tracking(0.6)
                    .foregroundStyle(AngelPalette.gold(scheme))
                if let reason = approval.reason, !reason.isEmpty {
                    Text(reason)
                        .font(AngelFont.mono(size: 11))
                        .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.86))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .pixelPanel(
            fill: AngelPalette.gold(scheme).opacity(scheme == .dark ? 0.12 : 0.09),
            border: AngelPalette.gold(scheme).opacity(0.7),
            corner: 4,
            shadowOffset: 0)
    }

    private func reviewBanner(_ review: ToolReviewInfo) -> some View {
        HStack(alignment: .top, spacing: 8) {
            PixelIcon(
                glyph: review.reviewing ? .refresh : .shield,
                size: 13,
                color: AngelPalette.lavender(scheme))
            VStack(alignment: .leading, spacing: 2) {
                Text(reviewTitle(review))
                    .font(AngelFont.mono(size: 11, weight: .semibold))
                    .foregroundStyle(AngelPalette.lavender(scheme))
                if let reason = review.reason, !reason.isEmpty {
                    Text(reason)
                        .font(AngelFont.mono(size: 11))
                        .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.86))
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let error = review.error, !error.isEmpty {
                    Text(error)
                        .font(AngelFont.mono(size: 11))
                        .foregroundStyle(AngelPalette.crimson(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .pixelPanel(
            fill: AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.12 : 0.09),
            border: AngelPalette.lavender(scheme).opacity(0.55),
            corner: 4,
            shadowOffset: 0)
    }

    private func reviewTitle(_ review: ToolReviewInfo) -> String {
        if review.reviewing { return "Auto-review is checking this call…" }
        if review.error != nil { return "Auto-review failed" }
        switch review.decision {
        case "allow": return "Auto-review allowed this call"
        case "deny": return "Auto-review denied this call"
        case "ask": return "Auto-review asked for you"
        default: return "Auto-review finished"
        }
    }

    // MARK: Diff

    private var diffPreview: ToolDiffPreview? {
        ChatDiffBuilder.preview(arguments: tool.arguments, output: tool.output)
    }

    private func diffSection(_ preview: ToolDiffPreview) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                sectionHeader("Diff", detail: preview.path)
                Text("+\(preview.additions)")
                    .font(AngelFont.mono(size: 10, weight: .semibold))
                    .foregroundStyle(AngelPalette.mint(scheme))
                Text("-\(preview.deletions)")
                    .font(AngelFont.mono(size: 10, weight: .semibold))
                    .foregroundStyle(AngelPalette.crimson(scheme))
                if let path = preview.path, onOpenFile != nil {
                    openFileButton(path)
                }
            }
            DiffLinesView(preview: preview)
        }
    }

    // MARK: Terminal

    private var terminalSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                PixelTag(text: "Terminal", glyph: .terminal, tint: AngelPalette.cerulean(scheme))
                if let exit = tool.output?.exitCode {
                    PixelTag(
                        text: "exit \(exit)",
                        glyph: exit == 0 ? .check : .cross,
                        tint: exit == 0 ? AngelPalette.mint(scheme) : AngelPalette.crimson(scheme))
                }
                Spacer(minLength: 0)
            }
            if let command = ChatTimeline.command(from: tool.arguments) {
                HStack(alignment: .top, spacing: 5) {
                    Text("$")
                        .font(AngelFont.mono(size: 11.5, weight: .bold))
                        .foregroundStyle(AngelPalette.gold(scheme))
                    Text(command)
                        .font(AngelFont.mono(size: 11.5, weight: .semibold))
                        .foregroundStyle(AngelPalette.pearl(scheme))
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .pixelPanel(fill: AngelPalette.recessed(scheme), corner: 4, shadowOffset: 0)
            }
            if let output = tool.output, !output.text.isEmpty {
                ANSIOutputView(text: Self.clipped(output.text))
            } else if tool.status.isActive {
                Text("Waiting for output…")
                    .font(AngelFont.mono(size: 11))
                    .foregroundStyle(AngelPalette.muted(scheme))
            } else {
                Text("No output")
                    .font(AngelFont.mono(size: 11))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
            if let annotation = tool.output?.annotation, !annotation.isEmpty {
                Text(annotation)
                    .font(AngelFont.mono(size: 10.5))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
    }

    // MARK: File tools

    private var fileSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let path = filePath {
                HStack(spacing: 6) {
                    PixelIcon(glyph: .file, size: 11, color: AngelPalette.cerulean(scheme))
                    Text(path)
                        .font(AngelFont.mono(size: 11.5, weight: .semibold))
                        .foregroundStyle(AngelPalette.pearl(scheme))
                        .lineLimit(2)
                        .truncationMode(.middle)
                    Spacer(minLength: 4)
                    if onOpenFile != nil {
                        openFileButton(path)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .pixelPanel(fill: AngelPalette.surface(scheme), corner: 4, shadowOffset: 0)
            }
            if let output = tool.output {
                if !output.text.isEmpty {
                    CodeOutputView(text: Self.clipped(output.text))
                } else if tool.name == "write", output.diff == nil,
                          let content = Self.stringArgument(tool.arguments, "content") {
                    CodeOutputView(text: Self.clipped(content))
                }
            } else if tool.name == "write",
                      let content = Self.stringArgument(tool.arguments, "content") {
                CodeOutputView(text: Self.clipped(content))
            } else if tool.status.isActive {
                Text("Waiting for output…")
                    .font(AngelFont.mono(size: 11))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
    }

    private static func stringArgument(_ arguments: JSONValue, _ key: String) -> String? {
        guard case .object(let object) = arguments,
              case .string(let value)? = object[key],
              !value.isEmpty
        else { return nil }
        return value
    }

    private var filePath: String? {
        ChatTimeline.path(from: tool.arguments)
            ?? tool.output?.diff?.path
            ?? tool.output?.written.first
    }

    // MARK: Generic output

    @ViewBuilder private var outputSection: some View {
        if let output = tool.output {
            if !output.text.isEmpty {
                VStack(alignment: .leading, spacing: 5) {
                    sectionHeader("Output", detail: output.exitCode.map { "exit \($0)" })
                    ANSIOutputView(text: Self.clipped(output.text))
                }
            }
            if let annotation = output.annotation, !annotation.isEmpty {
                Text(annotation)
                    .font(AngelFont.mono(size: 10.5))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        } else if tool.status.isActive {
            Text("Waiting for the call to finish…")
                .font(AngelFont.mono(size: 11))
                .foregroundStyle(AngelPalette.muted(scheme))
        }
    }

    // MARK: Written files

    @ViewBuilder private var writtenSection: some View {
        if let written = tool.output?.written, !written.isEmpty {
            VStack(alignment: .leading, spacing: 5) {
                sectionHeader("Files Written")
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(written, id: \.self) { path in
                        HStack(spacing: 6) {
                            PixelIcon(glyph: .file, size: 10, color: AngelPalette.mint(scheme))
                            Text(path)
                                .font(AngelFont.mono(size: 11))
                                .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.9))
                                .lineLimit(2)
                                .truncationMode(.middle)
                            Spacer(minLength: 4)
                            if onOpenFile != nil {
                                openFileButton(path)
                            }
                        }
                    }
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .pixelPanel(fill: AngelPalette.recessed(scheme), corner: 4, shadowOffset: 0)
            }
        }
    }

    // MARK: Attachments

    @ViewBuilder private var attachmentsSection: some View {
        if let attachments = tool.output?.attachments, !attachments.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(Array(attachments.enumerated()), id: \.offset) { _, attachment in
                    Button { onOpenAttachment(attachment) } label: {
                        AttachmentThumbnail(attachment: attachment)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    // MARK: Raw arguments & metadata disclosure

    private var argumentsDisclosure: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                AngelHaptics.tap()
                withAnimation(.snappy(duration: 0.2)) { showArguments.toggle() }
            } label: {
                HStack(spacing: 5) {
                    PixelIcon(glyph: .chevronRight, size: 8, color: AngelPalette.lavender(scheme))
                        .rotationEffect(.degrees(showArguments ? 90 : 0))
                    Text("ARGUMENTS & METADATA")
                        .font(AngelFont.tag(9.5))
                        .tracking(0.6)
                        .foregroundStyle(AngelPalette.lavender(scheme))
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(showArguments ? "Hide arguments" : "Show arguments")

            if showArguments {
                VStack(alignment: .leading, spacing: 8) {
                    metadataRows
                    if tool.arguments != .null {
                        Text(tool.arguments.prettyJSON())
                            .font(AngelFont.mono(size: 11))
                            .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.9))
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .pixelPanel(fill: AngelPalette.recessed(scheme), corner: 4, shadowOffset: 0)
            }
        }
    }

    private var metadataRows: some View {
        VStack(alignment: .leading, spacing: 2) {
            metadataRow("tool", tool.name.isEmpty ? "tool" : tool.name)
            metadataRow("call", tool.callID)
            metadataRow("status", tool.statusLabel)
            if let exit = tool.output?.exitCode { metadataRow("exit", "\(exit)") }
            if let duration = tool.output?.durationLabel { metadataRow("duration", duration) }
            if let annotation = tool.output?.annotation, !annotation.isEmpty {
                metadataRow("note", annotation)
            }
            if tool.output?.truncated != nil { metadataRow("output", "truncated") }
        }
    }

    private func metadataRow(_ key: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Text(key.uppercased())
                .font(AngelFont.tag(8.5))
                .tracking(0.5)
                .foregroundStyle(AngelPalette.muted(scheme))
                .frame(width: 62, alignment: .leading)
            Text(value)
                .font(AngelFont.mono(size: 10.5))
                .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.85))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    // MARK: Shared bits

    private var isEmptyDetail: Bool {
        tool.arguments == .null && tool.output == nil && tool.review == nil && approval == nil
    }

    private func sectionHeader(_ title: String, detail: String? = nil) -> some View {
        HStack(spacing: 6) {
            Text(title.uppercased())
                .font(AngelFont.tag(9.5))
                .tracking(0.7)
                .foregroundStyle(AngelPalette.muted(scheme))
            if let detail {
                Text(detail)
                    .font(AngelFont.mono(size: 10))
                    .foregroundStyle(AngelPalette.muted(scheme).opacity(0.85))
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            Spacer(minLength: 0)
        }
    }

    private func openFileButton(_ path: String) -> some View {
        Button {
            AngelHaptics.tap()
            onOpenFile?(path)
        } label: {
            HStack(spacing: 3) {
                PixelIcon(glyph: .file, size: 9, color: AngelPalette.cerulean(scheme))
                Text("OPEN FILE")
                    .font(AngelFont.tag(9))
                    .tracking(0.5)
                    .foregroundStyle(AngelPalette.cerulean(scheme))
            }
            .padding(.horizontal, 5)
            .padding(.vertical, 3)
            .background(
                RoundedRectangle(cornerRadius: 2, style: .circular)
                    .fill(AngelPalette.cerulean(scheme).opacity(0.12))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 2, style: .circular)
                    .strokeBorder(AngelPalette.cerulean(scheme).opacity(0.5), lineWidth: 1)
            )
        }
        .buttonStyle(ChatPixelPressButtonStyle())
        .accessibilityLabel("Open \(path)")
    }

    private static func isTerminal(_ name: String) -> Bool {
        ChatTimeline.category(of: name) == .command
    }

    private static func isFileTool(_ name: String) -> Bool {
        name == "read" || name == "write"
    }

    static func clipped(_ text: String) -> String {
        guard text.count > ChatLimits.maxToolOutputCharacters else { return text }
        let prefix = text.prefix(ChatLimits.maxToolOutputCharacters)
        let remaining = text.count - ChatLimits.maxToolOutputCharacters
        return "\(prefix)\n… \(remaining) more characters"
    }
}

// MARK: - Diff & ANSI output views

struct DiffLinesView: View {
    let preview: ToolDiffPreview
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(preview.lines.enumerated()), id: \.offset) { _, line in
                    lineView(line)
                }
            }
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .pixelPanel(fill: AngelPalette.recessed(scheme), corner: 4, shadowOffset: 0)
    }

    private func lineView(_ line: DiffLine) -> some View {
        Text(line.text)
            .font(AngelFont.mono(size: 11.5, weight: line.kind == .hunk ? .semibold : .regular))
            .foregroundStyle(color(for: line.kind))
            .textSelection(.enabled)
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, 8)
            .padding(.vertical, 1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(background(for: line.kind))
    }

    private func color(for kind: DiffLine.Kind) -> Color {
        switch kind {
        case .hunk: return AngelPalette.gold(scheme)
        case .context: return AngelPalette.muted(scheme)
        case .addition: return AngelPalette.mint(scheme)
        case .deletion: return AngelPalette.crimson(scheme)
        }
    }

    private func background(for kind: DiffLine.Kind) -> Color {
        switch kind {
        case .hunk: return AngelPalette.gold(scheme).opacity(0.08)
        case .context: return .clear
        case .addition: return AngelPalette.mint(scheme).opacity(0.10)
        case .deletion: return AngelPalette.crimson(scheme).opacity(0.10)
        }
    }
}

struct ANSIOutputView: View {
    let text: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Text(ANSIAttributedText.make(text, scheme: scheme))
                .textSelection(.enabled)
                .fixedSize(horizontal: true, vertical: true)
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .pixelPanel(fill: AngelPalette.recessed(scheme), corner: 4, shadowOffset: 0)
    }
}

struct CodeOutputView: View {
    let text: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Text(text)
                .font(AngelFont.mono(size: 11.5))
                .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.92))
                .textSelection(.enabled)
                .fixedSize(horizontal: true, vertical: true)
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .pixelPanel(fill: AngelPalette.recessed(scheme), corner: 4, shadowOffset: 0)
    }
}

/// Maps parsed ANSI SGR runs onto angelcore palette colors.
enum ANSIAttributedText {
    static func make(_ text: String, scheme: ColorScheme) -> AttributedString {
        let runs = ANSIParser.parse(text)
        var result = AttributedString()
        for run in runs {
            var piece = AttributedString(run.text)
            var font = AngelFont.mono(size: 11.5, weight: run.style.bold ? .bold : .regular)
            if run.style.italic { font = font.italic() }
            piece.font = font
            let base = color(for: run.style.foreground, scheme: scheme)
            piece.foregroundColor = run.style.dim ? base.opacity(0.62) : base
            if run.style.underline { piece.underlineStyle = .single }
            result.append(piece)
        }
        return result
    }

    static func color(for ansi: ANSIColor?, scheme: ColorScheme) -> Color {
        guard let ansi else { return AngelPalette.pearl(scheme) }
        switch ansi {
        case .standard(let index):
            return base(index, scheme: scheme)
        case .bright(let index):
            return base(index, scheme: scheme)
        case .indexed(let value):
            switch ANSIParser.colorIndex(value) {
            case .standard(let index), .bright(let index):
                return base(index, scheme: scheme)
            default:
                return AngelPalette.pearl(scheme)
            }
        case .rgb(let red, let green, let blue):
            return Color(
                red: Double(red) / 255,
                green: Double(green) / 255,
                blue: Double(blue) / 255)
        }
    }

    private static func base(_ index: Int, scheme: ColorScheme) -> Color {
        switch index {
        case 0: return AngelPalette.muted(scheme)
        case 1: return AngelPalette.crimson(scheme)
        case 2: return AngelPalette.mint(scheme)
        case 3: return AngelPalette.gold(scheme)
        case 4: return AngelPalette.cerulean(scheme)
        case 5: return AngelPalette.lavender(scheme)
        case 6: return AngelPalette.cerulean(scheme)
        default: return AngelPalette.pearl(scheme)
        }
    }
}

// MARK: - Notices, compaction, status, model switches, errors

struct NoticeRowView: View {
    let row: NoticeRow
    @State private var expanded: Bool
    @Environment(\.colorScheme) private var scheme

    init(row: NoticeRow) {
        self.row = row
        _expanded = State(initialValue: row.presentation.expandedByDefault)
    }

    private var isWorkerMessage: Bool {
        row.notice.kind.hasPrefix("subagent") || row.notice.kind == "worker"
    }

    var body: some View {
        Group {
            if row.presentation.body.isEmpty {
                compactChip
            } else if isWorkerMessage {
                workerMessageBlock
            } else {
                expandableCard
            }
        }
        .frame(maxWidth: .infinity, alignment: row.presentation.body.isEmpty ? .center : .leading)
    }

    private var compactChip: some View {
        HStack(spacing: 6) {
            PixelIcon(glyph: glyph, size: 12, color: tint)
            Text(row.presentation.label)
                .font(AngelFont.tag(10))
                .tracking(0.6)
                .foregroundStyle(AngelPalette.muted(scheme))
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(
            RoundedRectangle(cornerRadius: 4, style: .circular)
                .fill(AngelPalette.recessed(scheme))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 4, style: .circular)
                .strokeBorder(AngelPalette.border(scheme), lineWidth: 1)
        )
        .accessibilityElement(children: .combine)
    }

    /// Full editorial left-rail block for worker/subagent reports, matching
    /// User and Celeste messages in column alignment, comfortable hit target,
    /// and readable Markdown body.
    private var workerMessageBlock: some View {
        let railColor = tint
        return TranscriptMessageBlock(rail: railColor) {
            Button {
                AngelHaptics.tap()
                withAnimation(.snappy(duration: 0.2)) { expanded.toggle() }
            } label: {
                HStack(spacing: 7) {
                    PixelIcon(glyph: glyph, size: 13, color: railColor)
                    Text(row.presentation.label.uppercased())
                        .font(AngelFont.tag(10))
                        .tracking(0.8)
                        .foregroundStyle(railColor)
                        .lineLimit(1)
                    PixelTag(
                        text: row.notice.kind == "worker" ? "WARNING" : "WORKER",
                        tint: railColor
                    )
                    Spacer(minLength: 6)
                    PixelIcon(glyph: .chevronRight, size: 10, color: AngelPalette.muted(scheme))
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                }
                .frame(minHeight: 34)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(row.presentation.label)
            .accessibilityHint(expanded ? "Collapse worker message" : "Expand worker message")

            if expanded {
                MarkdownView(text: row.presentation.body)
                    .padding(.top, 2)
            }
        }
    }

    private var expandableCard: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                AngelHaptics.tap()
                withAnimation(.snappy(duration: 0.2)) { expanded.toggle() }
            } label: {
                HStack(spacing: 8) {
                    PixelIcon(glyph: glyph, size: 12, color: tint)
                    Text(row.presentation.label)
                        .font(AngelFont.mono(size: 12, weight: .semibold))
                        .foregroundStyle(AngelPalette.pearl(scheme))
                        .lineLimit(1)
                    Spacer(minLength: 6)
                    PixelIcon(glyph: .chevronRight, size: 10, color: AngelPalette.muted(scheme))
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                }
                .padding(.horizontal, 12)
                .frame(minHeight: 42)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(row.presentation.label)
            .accessibilityHint(expanded ? "Collapse" : "Expand")

            if expanded {
                Text(row.presentation.body)
                    .font(AngelFont.mono(size: 12.5))
                    .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.88))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 12)
                    .padding(.bottom, 11)
            }
        }
        .pixelPanel(fill: AngelPalette.surface(scheme), corner: 4, shadowOffset: 1.5)
    }

    private var glyph: PixelGlyph {
        let kind = row.notice.kind
        if kind.hasPrefix("subagent") { return .workers }
        switch kind {
        case "worker": return .warning
        case "queue": return .chat
        case "steer": return .bolt
        case "retry": return .refresh
        case "model": return .sliders
        default: return .antenna
        }
    }

    private var tint: Color {
        let kind = row.notice.kind
        if kind.hasPrefix("subagent") { return AngelPalette.cerulean(scheme) }
        switch kind {
        case "worker", "queue": return AngelPalette.gold(scheme)
        case "steer", "retry", "model": return AngelPalette.cerulean(scheme)
        default: return AngelPalette.muted(scheme)
        }
    }
}

struct CompactionRowView: View {
    let row: CompactionRow
    @State private var expanded = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                line
                HStack(spacing: 5) {
                    if row.isRunning {
                        PixelSpinner(size: 11, color: AngelPalette.lavender(scheme))
                    } else {
                        PixelIcon(glyph: glyph, size: 10, color: isFailure ? AngelPalette.crimson(scheme) : AngelPalette.lavender(scheme))
                    }
                    Text(title)
                        .font(AngelFont.tag(9.5))
                        .tracking(0.5)
                        .foregroundStyle(isFailure ? AngelPalette.crimson(scheme) : AngelPalette.muted(scheme))
                        .lineLimit(1)
                }
                .layoutPriority(1)
                line
            }
            if expanded && hasDetails {
                VStack(alignment: .leading, spacing: 6) {
                    if let instructions = row.instructions, !instructions.isEmpty {
                        Text("INSTRUCTIONS · \(instructions)")
                            .font(AngelFont.mono(size: 11))
                            .foregroundStyle(AngelPalette.muted(scheme))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    switch row.outcome {
                    case .completed(let summary, _, let tokens)?:
                        if !summary.isEmpty {
                            Text(summary)
                                .font(AngelFont.mono(size: 11.5))
                                .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.86))
                                .textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        if tokens > 0 {
                            Text("~\(tokens) tokens after compaction")
                                .font(AngelFont.mono(size: 10))
                                .foregroundStyle(AngelPalette.muted(scheme))
                        }
                    case .failed(let error)?:
                        Text(error)
                            .font(AngelFont.mono(size: 11.5))
                            .foregroundStyle(AngelPalette.crimson(scheme))
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    default:
                        EmptyView()
                    }
                }
                .padding(9)
                .frame(maxWidth: .infinity, alignment: .leading)
                .pixelPanel(fill: AngelPalette.recessed(scheme), corner: 4, shadowOffset: 0)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture {
            guard hasDetails else { return }
            AngelHaptics.tap()
            withAnimation(.snappy(duration: 0.2)) { expanded.toggle() }
        }
        .accessibilityElement(children: .combine)
        .accessibilityHint(hasDetails ? "Tap to show compaction details" : "")
    }

    private var line: some View {
        Rectangle()
            .fill(AngelPalette.border(scheme).opacity(0.7))
            .frame(height: 1)
    }

    private var hasDetails: Bool {
        if let instructions = row.instructions, !instructions.isEmpty { return true }
        switch row.outcome {
        case .completed, .failed: return true
        default: return false
        }
    }

    private var isFailure: Bool {
        switch row.outcome {
        case .failed: return true
        default: return false
        }
    }

    private var glyph: PixelGlyph {
        switch row.outcome {
        case .failed?: return .warning
        case .cancelled?: return .cross
        default: return .compress
        }
    }

    private var title: String {
        switch row.outcome {
        case nil:
            return row.automatic ? "AUTO-COMPACTING CONVERSATION…" : "COMPACTING CONVERSATION…"
        case .completed(_, let covered, _)?:
            return "COMPACTED \(covered) MESSAGE\(covered == 1 ? "" : "S")"
        case .failed?:
            return "COMPACTION FAILED"
        case .cancelled?:
            return "COMPACTION CANCELLED"
        case .unknown?:
            return "COMPACTION"
        }
    }
}

struct StatusRowView: View {
    let row: StatusRow
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            HStack(spacing: 6) {
                PixelIcon(glyph: .sliders, size: 13, color: AngelPalette.lavender(scheme))
                Text("STATUS REPORT")
                    .font(AngelFont.tag(10))
                    .tracking(0.8)
                    .foregroundStyle(AngelPalette.lavender(scheme))
                Spacer(minLength: 4)
                if case .requested = row.state {
                    PixelSpinner(size: 11, color: AngelPalette.lavender(scheme))
                }
            }
            switch row.state {
            case .requested:
                Text("Celeste is putting together a status report…")
                    .font(AngelFont.mono(size: 11.5))
                    .foregroundStyle(AngelPalette.muted(scheme))
            case .failed(let error):
                Text(error)
                    .font(AngelFont.mono(size: 11.5))
                    .foregroundStyle(AngelPalette.crimson(scheme))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            case .received(let report):
                if !report.summary.isEmpty {
                    MarkdownView(text: report.summary, baseFont: AngelFont.body(.subheadline))
                }
                if !report.completed.isEmpty {
                    section("Completed", report.completed, .check, AngelPalette.mint(scheme))
                }
                if !report.in_progress.isEmpty {
                    section("In Progress", report.in_progress, .refresh, AngelPalette.lavender(scheme))
                }
                if !report.blockers.isEmpty {
                    section("Blockers", report.blockers, .warning, AngelPalette.crimson(scheme))
                }
                if !report.next_steps.isEmpty {
                    section("Next Steps", report.next_steps, .chevronRight, AngelPalette.cerulean(scheme))
                }
            }
        }
        .padding(11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.lavender(scheme).opacity(0.4),
            corner: 4,
            shadowOffset: 2)
    }

    private func section(_ title: String, _ items: [String], _ glyph: PixelGlyph, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title.uppercased())
                .font(AngelFont.tag(9))
                .tracking(0.7)
                .foregroundStyle(AngelPalette.muted(scheme))
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    PixelIcon(glyph: glyph, size: 9, color: tint)
                    Text(
                        ChatInlineMarkdown.attributed(
                            item,
                            font: AngelFont.body(.footnote),
                            codeFont: AngelFont.mono(size: 11),
                            foreground: AngelPalette.pearl(scheme).opacity(0.9),
                            accent: AngelPalette.lavender(scheme))
                    )
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}

struct ConfiguredRowView: View {
    let row: ConfiguredRow
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 5) {
            PixelIcon(glyph: .sliders, size: 10, color: AngelPalette.muted(scheme))
            Text(label)
                .font(AngelFont.tag(9.5))
                .tracking(0.5)
                .foregroundStyle(AngelPalette.muted(scheme))
                .lineLimit(1)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(
            RoundedRectangle(cornerRadius: 3, style: .circular)
                .fill(AngelPalette.recessed(scheme))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 3, style: .circular)
                .strokeBorder(AngelPalette.border(scheme), lineWidth: 1)
        )
        .frame(maxWidth: .infinity, alignment: .center)
        .accessibilityElement(children: .combine)
    }

    private var label: String {
        var parts: [String] = []
        if !row.provider.isEmpty && !row.model.isEmpty {
            parts.append("\(row.provider) · \(row.model)")
        } else if !row.model.isEmpty {
            parts.append(row.model)
        }
        if let reasoning = row.reasoning { parts.append(reasoning.label) }
        if parts.isEmpty { return "MODEL CONFIGURED" }
        return "USING \(parts.joined(separator: " · "))".uppercased()
    }
}

struct ErrorRowView: View {
    let row: ErrorRow
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            PixelIcon(glyph: .warning, size: 13, color: AngelPalette.crimson(scheme))
            VStack(alignment: .leading, spacing: 2) {
                Text("SOMETHING WENT WRONG")
                    .font(AngelFont.tag(9.5))
                    .tracking(0.7)
                    .foregroundStyle(AngelPalette.crimson(scheme))
                Text(row.message)
                    .font(AngelFont.mono(size: 11.5))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.leading, 11)
        .padding(.trailing, 10)
        .padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(AngelPalette.crimson(scheme).opacity(scheme == .dark ? 0.10 : 0.07))
        .overlay(alignment: .leading) {
            Rectangle()
                .fill(AngelPalette.crimson(scheme))
                .frame(width: 3)
        }
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .circular))
        .overlay {
            RoundedRectangle(cornerRadius: 4, style: .circular)
                .strokeBorder(AngelPalette.crimson(scheme).opacity(0.4), lineWidth: 1)
        }
    }
}

// MARK: - Live turn (bEd-style streaming lifecycle)

/// Mirrors bEd's `ambient::live_phase`: a single calm status phrase describing
/// the active turn step without flashing transient tool-draft chips or
/// auto-expanding computing blocks.
struct ChatLivePhase: Equatable, Sendable {
    enum Tone: Equatable, Sendable {
        case thinking
        case tool
        case streaming
        case compacting
        case approval
        case stopping
    }

    let label: String
    let tone: Tone

    static func resolve(_ transcript: ChatTranscript) -> ChatLivePhase? {
        if case .compaction(let row) = transcript.entries.last, row.isRunning {
            return ChatLivePhase(label: "Compacting context…", tone: .compacting)
        }
        guard transcript.active else { return nil }
        if transcript.cancelling {
            return ChatLivePhase(label: "Stopping…", tone: .stopping)
        }
        if transcript.hasPendingApproval {
            return ChatLivePhase(label: "Waiting for approval…", tone: .approval)
        }
        if let subagents = transcript.subagents, subagents.waiting, subagents.running > 0 {
            let count = subagents.running
            let noun = count == 1 ? "worker" : "workers"
            return ChatLivePhase(label: "Waiting on \(count) \(noun)…", tone: .thinking)
        }
        if let runningTool = transcript.entries.reversed().compactMap({ entry -> ToolEntry? in
            guard case .tool(let tool) = entry, tool.isRunning else { return nil }
            return tool
        }).first {
            return ChatLivePhase(label: runningToolLabel(runningTool), tone: .tool)
        }
        if !transcript.live.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return ChatLivePhase(label: "Responding…", tone: .streaming)
        }
        return ChatLivePhase(label: "Computing…", tone: .thinking)
    }

    private static func runningToolLabel(_ tool: ToolEntry) -> String {
        switch tool.name.lowercased() {
        case "bash", "shell": "Running bash…"
        case "edit", "write": "Editing file…"
        case "read", "view_image": "Reading file…"
        case "web_search", "web_fetch": "Searching web…"
        case "spawn_worker", "spawn_agent": "Spawning worker…"
        case "wait_worker", "wait_agent": "Waiting on worker…"
        default: "Running \(tool.title.lowercased())…"
        }
    }
}

struct ChatLiveSection: View {
    let transcript: ChatTranscript
    var showsAssistantHeader: Bool = true
    @Environment(\.colorScheme) private var scheme

    private var streamingText: String {
        transcript.live.text.trimmingCharacters(in: .newlines)
    }

    var body: some View {
        let phase = ChatLivePhase.resolve(transcript)
        let hasStreamingText = !streamingText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let hasSubagents = (transcript.subagents?.instances.isEmpty == false)

        if hasStreamingText || hasSubagents || phase != nil {
            VStack(alignment: .leading, spacing: 10) {
                if hasStreamingText {
                    let lavender = AngelPalette.lavender(scheme)
                    TranscriptMessageBlock(rail: lavender) {
                        if showsAssistantHeader {
                            HStack(spacing: 6) {
                                AnimatedCelesteMark(size: 17, isAnimating: transcript.active)
                                Text("CELESTE")
                                    .font(AngelFont.tag(10))
                                    .tracking(0.9)
                                    .foregroundStyle(lavender)
                                Spacer(minLength: 0)
                            }
                        }
                        MarkdownView(text: streamingText)
                    }
                }

                if let subagents = transcript.subagents, !subagents.instances.isEmpty {
                    SubagentStrip(snapshot: subagents)
                }

                if let phase {
                    phaseLine(phase)
                }
            }
        }
    }

    private func phaseLine(_ phase: ChatLivePhase) -> some View {
        let color = phaseColor(phase.tone)
        return HStack(spacing: 8) {
            PixelSpinner(size: 13, color: color)
            Text(phase.label.uppercased())
                .font(AngelFont.tag(10))
                .tracking(0.8)
                .foregroundStyle(color)
                .lineLimit(1)
            Spacer(minLength: 0)
        }
        .padding(.vertical, 4)
        .padding(.horizontal, 2)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(phase.label)
    }

    private func phaseColor(_ tone: ChatLivePhase.Tone) -> Color {
        switch tone {
        case .thinking, .streaming: AngelPalette.lavender(scheme)
        case .tool, .compacting: AngelPalette.cerulean(scheme)
        case .approval: AngelPalette.gold(scheme)
        case .stopping: AngelPalette.crimson(scheme)
        }
    }
}

struct SubagentStrip: View {
    let snapshot: SubagentSnapshot
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(snapshot.instances.prefix(6)) { instance in
                    HStack(spacing: 6) {
                        if instance.running {
                            PixelSpinner(size: 10, color: AngelPalette.lavender(scheme))
                        } else {
                            PixelIcon(glyph: .workers, size: 10, color: AngelPalette.muted(scheme))
                        }
                        VStack(alignment: .leading, spacing: 1) {
                            Text((instance.role.isEmpty ? "WORKER" : instance.role).uppercased())
                                .font(AngelFont.tag(8.5))
                                .tracking(0.5)
                                .foregroundStyle(AngelPalette.lavender(scheme))
                                .lineLimit(1)
                            Text(instance.task)
                                .font(AngelFont.mono(size: 9.5))
                                .foregroundStyle(AngelPalette.muted(scheme))
                                .lineLimit(1)
                                .frame(maxWidth: 140, alignment: .leading)
                        }
                        if instance.queued > 0 {
                            Text("+\(instance.queued)")
                                .font(AngelFont.mono(size: 9.5, weight: .semibold))
                                .foregroundStyle(AngelPalette.muted(scheme))
                        }
                    }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 6)
                    .pixelPanel(fill: AngelPalette.surface(scheme), corner: 10, shadowOffset: 0)
                }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(snapshot.running) worker\(snapshot.running == 1 ? "" : "s") running")
    }
}
