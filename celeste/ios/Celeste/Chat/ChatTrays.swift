import SwiftUI

// Composer-adjacent surfaces: the approval card, the queued-message strip,
// transient banners and the connection pill. They sit above the input so
// they stay visible no matter where the transcript is scrolled.

struct ApprovalTray: View {
    let approvals: [ChatApproval]
    let onDecide: (UInt64, Bool) -> Void

    var body: some View {
        if let first = approvals.first {
            ApprovalCard(
                approval: first,
                position: approvals.count > 1 ? (1, approvals.count) : nil,
                onDecide: onDecide)
            .transition(.move(edge: .bottom).combined(with: .opacity))
        }
    }
}

struct ApprovalCard: View {
    let approval: ChatApproval
    let position: (Int, Int)?
    let onDecide: (UInt64, Bool) -> Void
    @State private var showArguments: Bool

    init(approval: ChatApproval, position: (Int, Int)?, onDecide: @escaping (UInt64, Bool) -> Void) {
        self.approval = approval
        self.position = position
        self.onDecide = onDecide
        _showArguments = State(
            initialValue: approval.call.arguments != .null
                && approval.call.arguments.argumentSummary == nil)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 9) {
                ZStack {
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .fill(Color.orange.opacity(0.16))
                    Image(systemName: ToolPresentation.symbol(approval.call.name))
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(.orange)
                }
                .frame(width: 32, height: 32)

                VStack(alignment: .leading, spacing: 1) {
                    Text("Allow \(ToolPresentation.displayName(approval.call.name))?")
                        .font(.system(.subheadline, design: .rounded).weight(.semibold))
                        .lineLimit(1)
                    HStack(spacing: 5) {
                        if let subagent = approval.subagent, !subagent.isEmpty {
                            Text(subagent)
                            Text("·")
                        }
                        Text("Celeste wants to run a tool")
                    }
                    .font(.system(.caption, design: .rounded))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                }

                Spacer(minLength: 4)

                if let position {
                    Text("\(position.0) of \(position.1)")
                        .font(.system(.caption2, design: .rounded).weight(.semibold))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Capsule().fill(Color.primary.opacity(0.06)))
                }
            }

            if let summary = approval.call.arguments.argumentSummary, !summary.isEmpty {
                Text(summary)
                    .font(.system(size: 12.5, design: .monospaced))
                    .foregroundStyle(.primary)
                    .lineLimit(3)
                    .truncationMode(.middle)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .background(
                        RoundedRectangle(cornerRadius: 11, style: .continuous)
                            .fill(Color.primary.opacity(0.05))
                    )
            }

            if approval.call.arguments != .null {
                Button {
                    withAnimation(.snappy(duration: 0.2)) { showArguments.toggle() }
                } label: {
                    HStack(spacing: 4) {
                        Text(showArguments ? "Hide arguments" : "Show arguments")
                        Image(systemName: "chevron.right")
                            .font(.system(size: 8.5, weight: .bold))
                            .rotationEffect(.degrees(showArguments ? 90 : 0))
                    }
                    .font(.system(.caption, design: .rounded).weight(.semibold))
                    .foregroundStyle(Color.accentColor)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                if showArguments {
                    ScrollView(.vertical, showsIndicators: true) {
                        Text(approval.call.arguments.prettyJSON())
                            .font(.system(size: 11.5, design: .monospaced))
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(maxHeight: 160)
                    .padding(10)
                    .background(
                        RoundedRectangle(cornerRadius: 11, style: .continuous)
                            .fill(Color.primary.opacity(0.05))
                    )
                }
            }

            if let reason = approval.reason, !reason.isEmpty {
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: "text.bubble")
                        .font(.system(size: 11, weight: .semibold))
                    Text(reason)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .font(.system(.caption, design: .rounded))
                .foregroundStyle(.secondary)
            }

            HStack(spacing: 10) {
                Button {
                    onDecide(approval.id, false)
                } label: {
                    HStack(spacing: 6) {
                        if approval.deciding == false {
                            ProgressView().controlSize(.small)
                        } else {
                            Image(systemName: "xmark")
                        }
                        Text("Deny")
                    }
                    .font(.system(.subheadline, design: .rounded).weight(.semibold))
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.glass)
                .tint(.red)
                .disabled(approval.deciding != nil)

                Button {
                    onDecide(approval.id, true)
                } label: {
                    HStack(spacing: 6) {
                        if approval.deciding == true {
                            ProgressView().controlSize(.small)
                        } else {
                            Image(systemName: "checkmark")
                        }
                        Text("Allow")
                    }
                    .font(.system(.subheadline, design: .rounded).weight(.semibold))
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.glassProminent)
                .tint(.accentColor)
                .disabled(approval.deciding != nil)
            }
        }
        .padding(14)
        .background(
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .fill(.regularMaterial)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .strokeBorder(Color.orange.opacity(0.35), lineWidth: 1)
        )
        .shadow(color: .black.opacity(0.12), radius: 16, x: 0, y: 6)
        .accessibilityElement(children: .contain)
    }
}

struct QueueTray: View {
    let queue: [WirePendingMessage]
    let onDrop: (UInt64) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(queue, id: \.id) { item in
                    HStack(spacing: 8) {
                        Image(systemName: item.isInterjection ? "bolt.fill" : "text.append")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(Color.accentColor)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(item.isInterjection ? "Steer · queued" : "Queued")
                                .font(.system(size: 10, weight: .semibold, design: .rounded))
                                .foregroundStyle(.secondary)
                            Text(item.text.replacingOccurrences(of: "\n", with: " "))
                                .font(.system(.caption, design: .rounded))
                                .foregroundStyle(.primary)
                                .lineLimit(1)
                                .frame(maxWidth: 210, alignment: .leading)
                        }
                        Button {
                            onDrop(item.id)
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 16))
                                .foregroundStyle(.secondary)
                                .frame(width: 24, height: 24)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Remove queued message")
                    }
                    .padding(.leading, 10)
                    .padding(.trailing, 6)
                    .padding(.vertical, 7)
                    .background(
                        RoundedRectangle(cornerRadius: 15, style: .continuous)
                            .fill(.thinMaterial)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 15, style: .continuous)
                            .strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.7)
                    )
                }
            }
            .padding(.horizontal, 1)
            .padding(.vertical, 1)
        }
    }
}

struct ChatBannerView: View {
    let banner: ChatBanner
    let onDismiss: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 9) {
            Image(systemName: symbol)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(tint)
            Text(banner.message)
                .font(.system(.footnote, design: .rounded).weight(.medium))
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            if banner.kind != .info {
                Button {
                    onDismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10.5, weight: .bold))
                        .foregroundStyle(.secondary)
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Dismiss message")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .fill(tint.opacity(0.11))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(tint.opacity(0.28), lineWidth: 0.8)
        )
        .transition(.move(edge: .top).combined(with: .opacity))
        .accessibilityElement(children: .combine)
    }

    private var symbol: String {
        switch banner.kind {
        case .error: "exclamationmark.triangle.fill"
        case .info: "checkmark.circle.fill"
        case .connection: "wifi.exclamationmark"
        }
    }

    private var tint: Color {
        switch banner.kind {
        case .error: .red
        case .info: .green
        case .connection: .orange
        }
    }
}

struct ConnectionStatusPill: View {
    let phase: ChatConnectionPhase

    var body: some View {
        switch phase {
        case .connecting:
            pill("Connecting to Celeste…")
        case .reconnecting(let attempt):
            pill(attempt <= 1 ? "Reconnecting…" : "Reconnecting (attempt \(attempt))…")
        default:
            EmptyView()
        }
    }

    private func pill(_ text: String) -> some View {
        HStack(spacing: 7) {
            ProgressView().controlSize(.mini)
            Text(text)
                .font(.system(.caption, design: .rounded).weight(.semibold))
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(Capsule().fill(.thinMaterial))
        .overlay(Capsule().strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.6))
        .accessibilityElement(children: .combine)
    }
}
