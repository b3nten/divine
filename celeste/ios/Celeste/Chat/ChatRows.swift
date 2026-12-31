import SwiftUI

// Transcript rows. Each entry kind gets a row tuned for scanning: user
// bubbles, full-width assistant Markdown, compact tool cards that expand in
// place, and quiet inline records for notices, compactions and model switches.

struct ChatEntryRow: View {
    let entry: ChatEntry
    let approvals: [ChatApproval]
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }

    var body: some View {
        switch entry {
        case .user(let bubble):
            UserBubbleRow(bubble: bubble, onOpenAttachment: onOpenAttachment)
        case .assistant(let bubble):
            AssistantBubbleRow(bubble: bubble)
        case .tool(let tool):
            ToolRow(
                tool: tool,
                approval: approvals.first { $0.id == tool.approvalID },
                onOpenAttachment: onOpenAttachment)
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

// MARK: - User

struct UserBubbleRow: View {
    let bubble: UserBubble
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        HStack(alignment: .bottom) {
            Spacer(minLength: 44)
            VStack(alignment: .trailing, spacing: 8) {
                if !bubble.attachments.isEmpty {
                    VStack(alignment: .trailing, spacing: 6) {
                        ForEach(Array(bubble.attachments.enumerated()), id: \.offset) { _, attachment in
                            Button { onOpenAttachment(attachment) } label: {
                                AttachmentThumbnail(attachment: attachment, tinted: true)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                if !bubble.text.isEmpty {
                    Text(bubble.text)
                        .font(.system(.body, design: .rounded))
                        .foregroundStyle(.white)
                        .textSelection(.enabled)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(bubbleBackground)
            .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
            .shadow(color: Color.accentColor.opacity(colorScheme == .dark ? 0.0 : 0.16), radius: 10, x: 0, y: 4)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }

    private var bubbleBackground: some View {
        LinearGradient(
            colors: [
                Color(red: 0.60, green: 0.27, blue: 0.56),
                HaloMood.compacting.palette.base,
            ],
            startPoint: .topLeading,
            endPoint: .bottomTrailing)
        .overlay(alignment: .topLeading) {
            RadialGradient(
                colors: [Color.white.opacity(0.09), .clear],
                center: .topLeading,
                startRadius: 0,
                endRadius: 170)
        }
    }
}

struct AttachmentThumbnail: View {
    let attachment: ChatAttachment
    var tinted = false

    var body: some View {
        if attachment.isImage, let image = ChatImageCache.image(for: attachment) {
            Image(platformImage: image)
                .resizable()
                .scaledToFill()
                .frame(width: 190, height: 142)
                .clipShape(RoundedRectangle(cornerRadius: 15, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 15, style: .continuous)
                        .strokeBorder(Color.white.opacity(tinted ? 0.28 : 0.10), lineWidth: 0.8)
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

    var body: some View {
        HStack(spacing: 9) {
            Image(systemName: attachment.isPDF ? "doc.richtext" : "doc")
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(onLight ? Color.white : Color.accentColor)
            VStack(alignment: .leading, spacing: 1) {
                Text(attachment.displayName)
                    .font(.system(.footnote, design: .rounded).weight(.semibold))
                    .foregroundStyle(onLight ? Color.white : Color.primary)
                    .lineLimit(1)
                Text(attachment.byteCountText)
                    .font(.system(.caption2, design: .rounded))
                    .foregroundStyle(onLight ? Color.white.opacity(0.75) : Color.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 8)
        .frame(maxWidth: 230)
        .background(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .fill(onLight ? Color.white.opacity(0.16) : Color.primary.opacity(0.05))
        )
    }
}

// MARK: - Assistant

struct AssistantBubbleRow: View {
    let bubble: AssistantBubble

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                CelesteMark(size: 21)
                Text("Celeste")
                    .font(.system(.footnote, design: .rounded).weight(.semibold))
                    .foregroundStyle(.secondary)
                if bubble.interrupted {
                    Text("· Interrupted")
                        .font(.system(.caption, design: .rounded).weight(.medium))
                        .foregroundStyle(.orange)
                }
            }
            ForEach(Array(bubble.parts.enumerated()), id: \.offset) { _, part in
                switch part {
                case .text(let text):
                    MarkdownView(text: text)
                case .reasoning(let text):
                    ReasoningBlock(text: text, isStreaming: false)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.trailing, 8)
    }
}

struct ReasoningBlock: View {
    let text: String
    var isStreaming = false
    @State private var expanded: Bool

    init(text: String, isStreaming: Bool = false) {
        self.text = text
        self.isStreaming = isStreaming
        _expanded = State(initialValue: isStreaming)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                withAnimation(.snappy(duration: 0.22)) { expanded.toggle() }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "sparkles")
                        .font(.system(size: 11.5, weight: .semibold))
                        .symbolEffect(.pulse, options: .repeating, isActive: isStreaming && !expanded)
                    Text(isStreaming ? (expanded ? "Thinking" : "Thinking…") : "Thought process")
                        .font(.system(.caption, design: .rounded).weight(.semibold))
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9, weight: .bold))
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                }
                .foregroundStyle(.secondary)
                .padding(.vertical, 5)
                .padding(.horizontal, 10)
                .background(Capsule().fill(Color.primary.opacity(0.055)))
                .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(expanded ? "Hide thought process" : "Show thought process")

            if expanded {
                Text(text)
                    .font(.system(.footnote, design: .rounded))
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 12)
                    .overlay(alignment: .leading) {
                        RoundedRectangle(cornerRadius: 1.5, style: .continuous)
                            .fill(Color.accentColor.opacity(0.35))
                            .frame(width: 2.5)
                    }
                    .padding(.bottom, 2)
            }
        }
    }
}

// MARK: - Tools

struct ToolRow: View {
    let tool: ToolEntry
    let approval: ChatApproval?
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }
    @State private var expanded = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(.snappy(duration: 0.22)) { expanded.toggle() }
            } label: {
                HStack(alignment: .center, spacing: 10) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .fill(statusColor.opacity(0.14))
                        Image(systemName: tool.symbol)
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(statusColor)
                    }
                    .frame(width: 32, height: 32)

                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(tool.title)
                                .font(.system(.subheadline, design: .rounded).weight(.semibold))
                                .foregroundStyle(.primary)
                            statusBadge
                        }
                        if let summary = tool.summaryLine {
                            Text(summary)
                                .font(.system(.caption, design: .monospaced))
                                .foregroundStyle(.secondary)
                                .lineLimit(expanded ? 3 : 1)
                                .truncationMode(.middle)
                        }
                    }

                    Spacer(minLength: 6)

                    if tool.isRunning {
                        ProgressView().controlSize(.mini)
                    }
                    Image(systemName: "chevron.right")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.tertiary)
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 9)
                .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(tool.title), \(tool.statusLabel)")
            .accessibilityHint(expanded ? "Collapse tool details" : "Expand tool details")

            if expanded {
                ToolDetailView(tool: tool, approval: approval, onOpenAttachment: onOpenAttachment)
                    .padding(.horizontal, 12)
                    .padding(.top, 2)
                    .padding(.bottom, 12)
            }
        }
        .background(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .fill(Color.primary.opacity(colorScheme == .dark ? 0.075 : 0.045))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(borderColor, lineWidth: 0.8)
        )
    }

    private var statusColor: Color {
        if approval != nil { return .orange }
        if tool.review?.reviewing == true { return .purple }
        switch tool.status {
        case .pending, .running: return .accentColor
        case .ok: return .green
        case .invalidArguments, .failed, .denied: return .red
        case .timedOut, .cancelled: return .orange
        }
    }

    private var borderColor: Color {
        if approval != nil { return Color.orange.opacity(0.45) }
        if tool.status.isFailure { return Color.red.opacity(0.28) }
        return Color.primary.opacity(0.06)
    }

    private var statusBadge: some View {
        Text(tool.statusLabel)
            .font(.system(size: 10.5, weight: .semibold, design: .rounded))
            .foregroundStyle(statusColor)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(Capsule().fill(statusColor.opacity(0.13)))
            .lineLimit(1)
    }
}

struct ToolDetailView: View {
    let tool: ToolEntry
    let approval: ChatApproval?
    var onOpenAttachment: (ChatAttachment) -> Void = { _ in }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let approval {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "hand.raised.fill")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(.orange)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Waiting for your approval")
                            .font(.system(.caption, design: .rounded).weight(.semibold))
                        if let reason = approval.reason, !reason.isEmpty {
                            Text(reason)
                                .font(.system(.caption, design: .rounded))
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(Color.orange.opacity(0.10))
                )
            }

            if let review = tool.review {
                reviewView(review)
            }

            if tool.arguments != .null {
                section("Arguments") {
                    Text(tool.arguments.prettyJSON())
                        .font(.system(size: 12, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }

            if let output = tool.output {
                if !output.text.isEmpty {
                    section(output.exitCode.map { "Output · exit \($0)" } ?? "Output") {
                        ScrollView(.vertical, showsIndicators: true) {
                            Text(Self.clipped(output.text))
                                .font(.system(size: 12, design: .monospaced))
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxHeight: 260)
                    }
                }
                if let diff = output.diff {
                    section("Changes") {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(diff.path)
                                .font(.system(size: 12, weight: .medium, design: .monospaced))
                                .lineLimit(2)
                            Text(diffSummary(diff))
                                .font(.system(.caption, design: .rounded))
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                if !output.written.isEmpty {
                    section("Files written") {
                        VStack(alignment: .leading, spacing: 3) {
                            ForEach(output.written, id: \.self) { path in
                                Text(path)
                                    .font(.system(size: 12, design: .monospaced))
                                    .lineLimit(2)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                if !output.attachments.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(Array(output.attachments.enumerated()), id: \.offset) { _, attachment in
                            Button { onOpenAttachment(attachment) } label: {
                                AttachmentThumbnail(attachment: attachment)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                if output.truncated != nil {
                    Text("The tool truncated this output.")
                        .font(.system(.caption2, design: .rounded))
                        .foregroundStyle(.tertiary)
                }
            }

            if tool.arguments == .null, tool.output == nil, tool.review == nil, approval == nil {
                Text(tool.status.isActive ? "Waiting for the call to finish…" : "No details were recorded.")
                    .font(.system(.caption, design: .rounded))
                    .foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder
    private func reviewView(_ review: ToolReviewInfo) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: review.reviewing ? "checkmark.shield" : "shield.lefthalf.filled")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.purple)
            VStack(alignment: .leading, spacing: 2) {
                Text(reviewTitle(review))
                    .font(.system(.caption, design: .rounded).weight(.semibold))
                if let reason = review.reason, !reason.isEmpty {
                    Text(reason)
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let error = review.error, !error.isEmpty {
                    Text(error)
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.red)
                }
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Color.purple.opacity(0.09))
        )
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

    @ViewBuilder
    private func section<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(title.uppercased())
                .font(.system(size: 10, weight: .semibold, design: .rounded))
                .tracking(0.7)
                .foregroundStyle(.secondary)
            content()
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: 11, style: .continuous)
                        .fill(Color.primary.opacity(0.045))
                )
        }
    }

    private func diffSummary(_ diff: ToolDiffInfo) -> String {
        let before = diff.before.isEmpty ? 0 : diff.before.split(separator: "\n", omittingEmptySubsequences: false).count
        let after = diff.after.isEmpty ? 0 : diff.after.split(separator: "\n", omittingEmptySubsequences: false).count
        let delta = after - before
        let sign = delta > 0 ? "+" : ""
        return "\(before) → \(after) lines (\(sign)\(delta))"
    }

    static func clipped(_ text: String) -> String {
        guard text.count > ChatLimits.maxToolOutputCharacters else { return text }
        let prefix = text.prefix(ChatLimits.maxToolOutputCharacters)
        let remaining = text.count - ChatLimits.maxToolOutputCharacters
        return "\(prefix)\n… \(remaining) more characters"
    }
}

// MARK: - Notices, compaction, status, model switches, errors

struct NoticeRowView: View {
    let row: NoticeRow
    @State private var expanded: Bool

    init(row: NoticeRow) {
        self.row = row
        _expanded = State(initialValue: row.presentation.expandedByDefault)
    }

    var body: some View {
        Group {
            if row.presentation.body.isEmpty {
                compactChip
            } else {
                expandableCard
            }
        }
        .frame(maxWidth: .infinity, alignment: row.presentation.body.isEmpty ? .center : .leading)
    }

    private var compactChip: some View {
        HStack(spacing: 6) {
            Image(systemName: symbol)
                .font(.system(size: 10.5, weight: .semibold))
            Text(row.presentation.label)
                .font(.system(.caption, design: .rounded).weight(.semibold))
        }
        .foregroundStyle(.secondary)
        .padding(.horizontal, 11)
        .padding(.vertical, 6)
        .background(Capsule().fill(Color.primary.opacity(0.055)))
        .accessibilityElement(children: .combine)
    }

    private var expandableCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                withAnimation(.snappy(duration: 0.2)) { expanded.toggle() }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: symbol)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(tint)
                    Text(row.presentation.label)
                        .font(.system(.caption, design: .rounded).weight(.semibold))
                        .foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(.tertiary)
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 8)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(row.presentation.label)
            .accessibilityHint(expanded ? "Collapse" : "Expand")

            if expanded {
                Text(row.presentation.body)
                    .font(.system(.footnote, design: .rounded))
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 12)
                    .padding(.bottom, 10)
            }
        }
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(Color.primary.opacity(0.045))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.06), lineWidth: 0.75)
        )
    }

    private var symbol: String {
        let kind = row.notice.kind
        if kind.hasPrefix("subagent") { return "person.2" }
        switch kind {
        case "worker": return "exclamationmark.triangle"
        case "queue": return "text.badge.xmark"
        case "steer": return "bolt"
        case "retry": return "arrow.clockwise"
        case "model": return "cpu"
        case "turn": return "stop.circle"
        default: return "bell"
        }
    }

    private var tint: Color {
        let kind = row.notice.kind
        if kind.hasPrefix("subagent") { return .purple }
        switch kind {
        case "worker", "queue": return .orange
        case "steer", "retry", "model": return .accentColor
        default: return .secondary
        }
    }
}

struct CompactionRowView: View {
    let row: CompactionRow
    @State private var expanded = false

    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                line
                HStack(spacing: 5) {
                    if row.isRunning {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: symbol)
                            .font(.system(size: 11, weight: .semibold))
                    }
                    Text(title)
                        .font(.system(.caption, design: .rounded).weight(.semibold))
                }
                .foregroundStyle(isFailure ? Color.red : Color.secondary)
                .lineLimit(1)
                .layoutPriority(1)
                line
            }
            if expanded && hasDetails {
                VStack(alignment: .leading, spacing: 6) {
                    if let instructions = row.instructions, !instructions.isEmpty {
                        Text("Instructions: \(instructions)")
                            .font(.system(.caption, design: .rounded))
                            .foregroundStyle(.secondary)
                    }
                    switch row.outcome {
                    case .completed(let summary, _, let tokens)?:
                        Text(summary)
                            .font(.system(.footnote, design: .rounded))
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                        if tokens > 0 {
                            Text("~\(tokens) tokens after compaction")
                                .font(.system(.caption2, design: .rounded))
                                .foregroundStyle(.tertiary)
                        }
                    case .failed(let error)?:
                        Text(error)
                            .font(.system(.footnote, design: .rounded))
                            .foregroundStyle(.red)
                            .textSelection(.enabled)
                    default:
                        EmptyView()
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(Color.primary.opacity(0.04))
                )
            }
        }
        .contentShape(Rectangle())
        .onTapGesture {
            guard hasDetails else { return }
            withAnimation(.snappy(duration: 0.2)) { expanded.toggle() }
        }
        .accessibilityElement(children: .combine)
        .accessibilityHint(hasDetails ? "Tap to show compaction details" : "")
    }

    private var line: some View {
        Rectangle()
            .fill(Color.primary.opacity(0.08))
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

    private var symbol: String {
        switch row.outcome {
        case .completed?: return "rectangle.compress.vertical"
        case .failed?: return "exclamationmark.triangle"
        case .cancelled?: return "xmark.circle"
        default: return "rectangle.compress.vertical"
        }
    }

    private var title: String {
        switch row.outcome {
        case nil:
            return row.automatic ? "Auto-compacting conversation…" : "Compacting conversation…"
        case .completed(_, let covered, _)?:
            return "Compacted \(covered) message\(covered == 1 ? "" : "s")"
        case .failed?:
            return "Compaction failed"
        case .cancelled?:
            return "Compaction cancelled"
        case .unknown?:
            return "Compaction"
        }
    }
}

struct StatusRowView: View {
    let row: StatusRow

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: "checklist")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Color.accentColor)
                Text("Status Report")
                    .font(.system(.subheadline, design: .rounded).weight(.semibold))
                Spacer()
                if case .requested = row.state {
                    ProgressView().controlSize(.mini)
                }
            }
            switch row.state {
            case .requested:
                Text("Celeste is putting together a status report…")
                    .font(.system(.footnote, design: .rounded))
                    .foregroundStyle(.secondary)
            case .failed(let error):
                Text(error)
                    .font(.system(.footnote, design: .rounded))
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
            case .received(let report):
                if !report.summary.isEmpty {
                    MarkdownView(text: report.summary, baseFont: .system(.subheadline, design: .rounded))
                }
                if !report.completed.isEmpty {
                    section("Completed", report.completed, "checkmark.circle.fill", .green)
                }
                if !report.in_progress.isEmpty {
                    section("In Progress", report.in_progress, "circle.dotted", .accentColor)
                }
                if !report.blockers.isEmpty {
                    section("Blockers", report.blockers, "exclamationmark.triangle.fill", .orange)
                }
                if !report.next_steps.isEmpty {
                    section("Next Steps", report.next_steps, "arrow.right.circle.fill", .secondary)
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .fill(Color.primary.opacity(0.05))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(Color.accentColor.opacity(0.18), lineWidth: 0.8)
        )
    }

    private func section(_ title: String, _ items: [String], _ symbol: String, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(title.uppercased())
                .font(.system(size: 10, weight: .semibold, design: .rounded))
                .tracking(0.7)
                .foregroundStyle(.secondary)
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                HStack(alignment: .firstTextBaseline, spacing: 7) {
                    Image(systemName: symbol)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(tint)
                    Text(
                        ChatInlineMarkdown.attributed(
                            item,
                            font: .system(.footnote, design: .rounded),
                            codeFont: .system(.caption, design: .monospaced))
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

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "cpu")
                .font(.system(size: 10.5, weight: .semibold))
            Text(label)
                .font(.system(.caption, design: .rounded).weight(.semibold))
                .lineLimit(1)
        }
        .foregroundStyle(.secondary)
        .padding(.horizontal, 11)
        .padding(.vertical, 6)
        .background(Capsule().fill(Color.primary.opacity(0.055)))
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
        if parts.isEmpty { return "Model configured" }
        return "Using \(parts.joined(separator: " · "))"
    }
}

struct ErrorRowView: View {
    let row: ErrorRow

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(.red)
            VStack(alignment: .leading, spacing: 2) {
                Text("Something went wrong")
                    .font(.system(.caption, design: .rounded).weight(.semibold))
                    .foregroundStyle(.red)
                Text(row.message)
                    .font(.system(.footnote, design: .rounded))
                    .foregroundStyle(.primary)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .fill(Color.red.opacity(0.08))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(Color.red.opacity(0.22), lineWidth: 0.8)
        )
    }
}

// MARK: - Live turn

struct ChatLiveSection: View {
    let transcript: ChatTranscript

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if transcript.live.hasContent {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 6) {
                        CelesteMark(size: 21)
                        Text("Celeste")
                            .font(.system(.footnote, design: .rounded).weight(.semibold))
                            .foregroundStyle(.secondary)
                        if transcript.active { TypingDots() }
                    }
                    if !transcript.live.reasoning.isEmpty {
                        ReasoningBlock(
                            text: transcript.live.reasoning,
                            isStreaming: transcript.active && transcript.live.text.isEmpty)
                    }
                    if !transcript.live.text.isEmpty {
                        MarkdownView(text: transcript.live.text)
                    }
                    if !transcript.live.toolDrafts.isEmpty {
                        ToolDraftStrip(drafts: transcript.live.toolDrafts)
                    }
                    if transcript.cancelling {
                        Text("Stopping…")
                            .font(.system(.caption, design: .rounded).weight(.medium))
                            .foregroundStyle(.secondary)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.trailing, 8)
            }

            if let subagents = transcript.subagents, !subagents.instances.isEmpty {
                SubagentStrip(snapshot: subagents)
            }

            if transcript.isThinking {
                HStack(spacing: 8) {
                    CelesteMark(size: 16)
                    Text(thinkingLabel)
                        .font(.system(.subheadline, design: .rounded).weight(.medium))
                        .foregroundStyle(.secondary)
                    TypingDots()
                }
                .padding(.vertical, 4)
                .accessibilityElement(children: .combine)
            }
        }
    }

    private var thinkingLabel: String {
        if transcript.hasPendingApproval { return "Waiting for your approval…" }
        if transcript.cancelling { return "Stopping…" }
        if let subagents = transcript.subagents, subagents.waiting { return "Waiting for workers…" }
        if transcript.live.reasoningRequested { return "Thinking…" }
        return "Working…"
    }
}

struct ToolDraftStrip: View {
    let drafts: [ToolDraft]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(drafts) { draft in
                    HStack(spacing: 5) {
                        Image(systemName: draft.symbol)
                            .font(.system(size: 10.5, weight: .semibold))
                        Text(draft.title)
                            .font(.system(.caption2, design: .rounded).weight(.semibold))
                        if let summary = draft.arguments.argumentSummary, !summary.isEmpty {
                            Text(summary)
                                .font(.system(.caption2, design: .monospaced))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                                .frame(maxWidth: 140, alignment: .leading)
                        }
                    }
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .background(Capsule().fill(Color.primary.opacity(0.055)))
                }
            }
        }
    }
}

struct SubagentStrip: View {
    let snapshot: SubagentSnapshot

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(snapshot.instances.prefix(6)) { instance in
                    HStack(spacing: 6) {
                        if instance.running {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "pause.circle")
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(.secondary)
                        }
                        VStack(alignment: .leading, spacing: 0) {
                            Text(instance.role.isEmpty ? "Worker" : instance.role)
                                .font(.system(.caption2, design: .rounded).weight(.semibold))
                            Text(instance.task)
                                .font(.system(size: 10, design: .rounded))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                                .frame(maxWidth: 130, alignment: .leading)
                        }
                        if instance.queued > 0 {
                            Text("+\(instance.queued)")
                                .font(.system(.caption2, design: .rounded).weight(.semibold))
                                .foregroundStyle(.secondary)
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .background(Capsule().fill(Color.primary.opacity(0.055)))
                    .overlay(Capsule().strokeBorder(Color.primary.opacity(0.06), lineWidth: 0.6))
                }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(snapshot.running) worker\(snapshot.running == 1 ? "" : "s") running")
    }
}
