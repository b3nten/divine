import SwiftUI

// Composer-adjacent surfaces: the approval card, the queued-message strip,
// transient banners and the connection pill. They sit above the input so
// they stay visible no matter where the transcript is scrolled. Styled as
// retro pixel angelcore HUD chrome.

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

// MARK: - Approval Card

struct ApprovalCard: View {
    let approval: ChatApproval
    let position: (Int, Int)?
    let onDecide: (UInt64, Bool) -> Void
    @State private var showArguments: Bool
    @Environment(\.colorScheme) private var colorScheme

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
            header

            if let summary = approval.call.arguments.argumentSummary, !summary.isEmpty {
                Text(summary)
                    .font(AngelFont.mono(size: 12, weight: .medium))
                    .foregroundStyle(AngelPalette.pearl(colorScheme))
                    .lineLimit(3)
                    .truncationMode(.middle)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 7)
                    .pixelRecessed()
            }

            if approval.call.arguments != .null {
                argumentsSection
            }

            if let reason = approval.reason, !reason.isEmpty {
                HStack(alignment: .top, spacing: 6) {
                    PixelIcon(glyph: .chat, size: 11, color: AngelPalette.muted(colorScheme))
                    Text(reason)
                        .font(AngelFont.mono(size: 11.5))
                        .foregroundStyle(AngelPalette.muted(colorScheme))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }

            actionRow
        }
        .padding(14)
        .pixelPanel(
            fill: AngelPalette.surface(colorScheme),
            border: AngelPalette.gold(colorScheme),
            corner: 14,
            shadowOffset: 0)
        .overlay {
            GoldPulseBorderOverlay(cornerRadius: 14, borderWidth: 1.75)
        }
        .accessibilityElement(children: .contain)
    }

    private var header: some View {
        HStack(alignment: .center, spacing: 8) {
            PixelIcon(glyph: .shield, size: 16, color: AngelPalette.gold(colorScheme))

            VStack(alignment: .leading, spacing: 3) {
                Text("✦ APPROVAL REQUIRED")
                    .font(AngelFont.tag(10))
                    .tracking(0.8)
                    .foregroundStyle(AngelPalette.gold(colorScheme))
                    .lineLimit(1)
                HStack(spacing: 5) {
                    Text(ToolPresentation.displayName(approval.call.name))
                        .font(AngelFont.mono(size: 12, weight: .semibold))
                        .foregroundStyle(AngelPalette.pearl(colorScheme))
                        .lineLimit(1)
                    if let subagent = approval.subagent, !subagent.isEmpty {
                        PixelTag(
                            text: subagent,
                            glyph: .workers,
                            tint: AngelPalette.lavender(colorScheme))
                    }
                }
            }

            Spacer(minLength: 4)

            if let position {
                PixelTag(
                    text: "\(position.0) of \(position.1)",
                    tint: AngelPalette.muted(colorScheme))
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .pixelRecessed()
    }

    private var argumentsSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                AngelHaptics.tap()
                withAnimation(.snappy(duration: 0.2)) { showArguments.toggle() }
            } label: {
                HStack(spacing: 4) {
                    Text(showArguments ? "HIDE ARGUMENTS" : "SHOW ARGUMENTS")
                    PixelIcon(
                        glyph: .chevronRight,
                        size: 8,
                        color: AngelPalette.lavender(colorScheme))
                        .rotationEffect(.degrees(showArguments ? 90 : 0))
                }
                .font(AngelFont.tag(9.5))
                .tracking(0.5)
                .foregroundStyle(AngelPalette.lavender(colorScheme))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showArguments {
                ScrollView(.vertical, showsIndicators: true) {
                    Text(approval.call.arguments.prettyJSON())
                        .font(AngelFont.mono(size: 11.5))
                        .foregroundStyle(AngelPalette.pearl(colorScheme))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 160)
                .padding(9)
                .pixelRecessed()
            }
        }
    }

    private var actionRow: some View {
        HStack(spacing: 10) {
            ApprovalActionButton(
                title: "DENY",
                glyph: .cross,
                tint: AngelPalette.crimson(colorScheme),
                busy: approval.deciding == false,
                disabled: approval.deciding != nil
            ) {
                AngelHaptics.tap()
                onDecide(approval.id, false)
            }
            .accessibilityLabel("Deny")

            ApprovalActionButton(
                title: "ALLOW",
                glyph: .check,
                tint: AngelPalette.mint(colorScheme),
                iconColor: colorScheme == .dark ? AngelPalette.canvas(colorScheme) : .white,
                fill: AngelPalette.mint(colorScheme),
                busy: approval.deciding == true,
                disabled: approval.deciding != nil
            ) {
                AngelHaptics.confirm()
                onDecide(approval.id, true)
            }
            .accessibilityLabel("Allow")
        }
    }
}

private struct ApprovalActionButton: View {
    let title: String
    let glyph: PixelGlyph
    let tint: Color
    var iconColor: Color? = nil
    var fill: Color? = nil
    var busy: Bool = false
    var disabled: Bool = false
    let action: () -> Void
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 4, style: .circular)
        let ink = iconColor ?? tint
        Button(action: action) {
            HStack(spacing: 5) {
                if busy {
                    PixelSpinner(size: 11, color: ink)
                } else {
                    PixelIcon(glyph: glyph, size: 11, color: ink)
                }
                Text(title)
                    .font(AngelFont.tag(10))
                    .tracking(0.8)
                    .foregroundStyle(ink)
            }
            .padding(.vertical, 9)
            .frame(maxWidth: .infinity)
            .background {
                ZStack {
                    shape
                        .fill(AngelPalette.pixelShadow(colorScheme))
                        .offset(x: 2, y: 2)
                    shape.fill(AngelPalette.surface(colorScheme))
                    shape
                        .fill(fill ?? tint.opacity(colorScheme == .dark ? 0.18 : 0.12))
                }
            }
            .overlay {
                shape
                    .strokeBorder(tint, lineWidth: 1)
                    .overlay(alignment: .top) {
                        Rectangle()
                            .fill(Color.white.opacity(colorScheme == .dark ? 0.18 : 0.5))
                            .frame(height: 1)
                            .padding(.horizontal, 2)
                            .padding(.top, 1)
                    }
            }
        }
        .buttonStyle(ChatPixelPressButtonStyle())
        .disabled(disabled)
        .opacity(disabled ? 0.45 : 1)
    }
}

// MARK: - Queue Tray

struct QueueTray: View {
    let queue: [WirePendingMessage]
    let onDrop: (UInt64) -> Void
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(queue, id: \.id) { item in
                    HStack(spacing: 8) {
                        PixelTag(
                            text: item.isInterjection ? "STEER" : "SAY",
                            glyph: item.isInterjection ? .bolt : .chat,
                            tint: item.isInterjection
                                ? AngelPalette.gold(colorScheme)
                                : AngelPalette.lavender(colorScheme))
                        Text(item.text.replacingOccurrences(of: "\n", with: " "))
                            .font(AngelFont.mono(size: 11, weight: .medium))
                            .foregroundStyle(AngelPalette.pearl(colorScheme))
                            .lineLimit(1)
                            .frame(maxWidth: 190, alignment: .leading)
                        Button {
                            AngelHaptics.tap()
                            onDrop(item.id)
                        } label: {
                            PixelIcon(glyph: .cross, size: 8, color: AngelPalette.muted(colorScheme))
                                .frame(width: 16, height: 16)
                                .background(
                                    RoundedRectangle(cornerRadius: 2, style: .circular)
                                        .fill(AngelPalette.recessed(colorScheme))
                                )
                                .overlay(
                                    RoundedRectangle(cornerRadius: 2, style: .circular)
                                        .strokeBorder(AngelPalette.border(colorScheme), lineWidth: 1)
                                )
                                .frame(width: 26, height: 26)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Remove queued message")
                    }
                    .padding(.leading, 8)
                    .padding(.trailing, 6)
                    .padding(.vertical, 6)
                    .pixelPanel(
                        fill: AngelPalette.surface(colorScheme),
                        border: AngelPalette.border(colorScheme),
                        corner: 4,
                        shadowOffset: 2)
                }
            }
            .padding(.horizontal, 1)
            .padding(.vertical, 2)
        }
    }
}

// MARK: - Banner

struct ChatBannerView: View {
    let banner: ChatBanner
    let onDismiss: () -> Void
    let onRetry: (() -> Void)?
    @Environment(\.colorScheme) private var colorScheme

    init(banner: ChatBanner, onDismiss: @escaping () -> Void, onRetry: (() -> Void)? = nil) {
        self.banner = banner
        self.onDismiss = onDismiss
        self.onRetry = onRetry
    }

    var body: some View {
        HStack(alignment: .center, spacing: 8) {
            PixelIcon(glyph: glyph, size: 13, color: tint)

            Text(banner.message)
                .font(AngelFont.mono(size: 11.5, weight: .medium))
                .foregroundStyle(AngelPalette.pearl(colorScheme))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)

            if let onRetry, banner.kind != .info {
                Button {
                    AngelHaptics.tap()
                    onRetry()
                } label: {
                    HStack(spacing: 3) {
                        PixelIcon(glyph: .refresh, size: 9, color: tint)
                        Text("RETRY")
                            .font(AngelFont.tag(9))
                            .tracking(0.6)
                            .foregroundStyle(tint)
                    }
                    .padding(.horizontal, 6)
                    .padding(.vertical, 4)
                    .background(
                        RoundedRectangle(cornerRadius: 2, style: .circular)
                            .fill(tint.opacity(colorScheme == .dark ? 0.18 : 0.12))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 2, style: .circular)
                            .strokeBorder(tint.opacity(0.7), lineWidth: 1)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(ChatPixelPressButtonStyle())
                .accessibilityLabel("Retry")
            }

            if banner.kind != .info {
                Button {
                    AngelHaptics.tap()
                    onDismiss()
                } label: {
                    PixelIcon(glyph: .cross, size: 8, color: AngelPalette.muted(colorScheme))
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Dismiss message")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .pixelPanel(
            fill: AngelPalette.recessed(colorScheme),
            border: tint.opacity(0.85),
            corner: 4,
            shadowOffset: 2)
        .transition(.move(edge: .top).combined(with: .opacity))
        .accessibilityElement(children: .contain)
    }

    private var glyph: PixelGlyph {
        switch banner.kind {
        case .error: .warning
        case .info: .check
        case .connection: .antenna
        }
    }

    private var tint: Color {
        switch banner.kind {
        case .error: AngelPalette.crimson(colorScheme)
        case .info: AngelPalette.mint(colorScheme)
        case .connection: AngelPalette.gold(colorScheme)
        }
    }
}

// MARK: - Connection Status Pill

struct ConnectionStatusPill: View {
    let phase: ChatConnectionPhase
    @Environment(\.colorScheme) private var colorScheme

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
        HStack(spacing: 6) {
            PixelSpinner(size: 12, color: AngelPalette.lavender(colorScheme))
            Rectangle()
                .fill(AngelPalette.gold(colorScheme))
                .frame(width: 4, height: 4)
            Text(text)
                .font(AngelFont.tag(10))
                .tracking(0.5)
                .foregroundStyle(AngelPalette.muted(colorScheme))
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .pixelPanel(
            fill: AngelPalette.surface(colorScheme),
            border: AngelPalette.border(colorScheme),
            corner: 3,
            shadowOffset: 1)
        .accessibilityElement(children: .combine)
    }
}

// MARK: - Recessed Pixel Box

private struct PixelRecessedBox: ViewModifier {
    var corner: CGFloat = 3
    @Environment(\.colorScheme) private var colorScheme

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: corner, style: .circular)
        content
            .background(shape.fill(AngelPalette.recessed(colorScheme)))
            .overlay(shape.strokeBorder(AngelPalette.border(colorScheme), lineWidth: 1))
    }
}

private extension View {
    func pixelRecessed(corner: CGFloat = 3) -> some View {
        modifier(PixelRecessedBox(corner: corner))
    }
}
