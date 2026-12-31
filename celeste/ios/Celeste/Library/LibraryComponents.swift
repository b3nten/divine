import SwiftUI

// Reusable pieces of the library UI: emblems, rows, cards and banners.

// MARK: - Emblems and small labels

/// Rounded-square emblem with the blue-iris aurora gradient. Optionally carries
/// a small gold sparkle — the library's restrained celestial mark.
struct LibraryEmblem: View {
    let symbol: String
    var tint: Color? = nil
    var size: CGFloat = 44
    var sparkle: Bool = false

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
                .fill(fill)
            Image(systemName: symbol)
                .font(.system(size: size * 0.42, weight: .semibold))
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(.white)
        }
        .frame(width: size, height: size)
        .overlay(alignment: .topTrailing) {
            if sparkle {
                Image(systemName: "sparkle")
                    .font(.system(size: max(7, size * 0.22), weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: max(15, size * 0.34), height: max(15, size * 0.34))
                    .background(LibraryTheme.gold, in: Circle())
                    .overlay(Circle().strokeBorder(.white.opacity(0.7), lineWidth: 0.8))
                    .offset(x: size * 0.12, y: -size * 0.12)
                    .accessibilityHidden(true)
            }
        }
        .shadow(color: shadowTint.opacity(0.26), radius: size * 0.16, x: 0, y: size * 0.08)
        .accessibilityHidden(true)
    }

    private var fill: AnyShapeStyle {
        if let tint {
            return AnyShapeStyle(
                LinearGradient(
                    colors: [tint, tint.opacity(0.72)],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
            )
        }
        return AnyShapeStyle(LibraryTheme.emblem)
    }

    private var shadowTint: Color { tint ?? LibraryTheme.iris }
}

/// Small tracked uppercase label used above titles.
struct LibraryOverline: View {
    let text: String

    var body: some View {
        Text(text.uppercased())
            .font(.system(.caption2, design: .rounded, weight: .bold))
            .tracking(1.1)
            .foregroundStyle(.secondary)
    }
}

/// List section header with a tiny celestial glyph and optional count badge.
struct LibrarySectionHeader: View {
    let title: String
    let symbol: String
    var count: Int? = nil

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: symbol)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(LibraryTheme.iris)
                .accessibilityHidden(true)
            Text(title)
                .font(.system(.subheadline, design: .rounded, weight: .semibold))
                .foregroundStyle(.secondary)
            if let count {
                Text("\(count)")
                    .font(.system(.caption, design: .rounded, weight: .semibold).monospacedDigit())
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1)
                    .background(Color.primary.opacity(0.07), in: Capsule())
            }
        }
        .textCase(nil)
    }
}

/// Compact capsule for policy, main-thread and count labels.
struct LibraryChip: View {
    let text: String
    let symbol: String
    let tint: Color

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: symbol)
                .font(.system(size: 9, weight: .bold))
                .foregroundStyle(tint)
            Text(text)
                .font(.system(.caption2, design: .rounded, weight: .semibold))
                .foregroundStyle(.primary)
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(tint.opacity(0.14), in: Capsule())
        .fixedSize(horizontal: true, vertical: false)
        .accessibilityElement(children: .combine)
    }
}

struct LibraryHostStatusPill: View {
    let status: LibraryHostStatus

    var body: some View {
        HStack(spacing: 5) {
            Circle()
                .fill(tint)
                .frame(width: 6, height: 6)
            Text(title)
                .font(.system(.caption2, design: .rounded, weight: .semibold))
                .foregroundStyle(.primary)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(tint.opacity(0.15), in: Capsule())
        .fixedSize(horizontal: true, vertical: false)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("Host \(title)"))
    }

    private var title: String {
        switch status {
        case .connecting: "Connecting"
        case .connected: "Connected"
        case .unreachable: "Unreachable"
        }
    }

    private var tint: Color {
        switch status {
        case .connecting: .blue
        case .connected: .green
        case .unreachable: .orange
        }
    }
}

// MARK: - Host summary

struct LibraryHostCard: View {
    let host: String
    let status: LibraryHostStatus
    let onDisconnect: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack(alignment: .center, spacing: 13) {
                LibraryEmblem(
                    symbol: "antenna.radiowaves.left.and.right",
                    size: 46,
                    sparkle: true
                )
                VStack(alignment: .leading, spacing: 3) {
                    LibraryOverline(text: "Celeste host")
                    Text(host)
                        .font(.libraryMono(.callout, .semibold))
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                        .textSelection(.enabled)
                }
                Spacer(minLength: 6)
                LibraryHostStatusPill(status: status)
            }
            Divider().opacity(0.5)
            HStack(spacing: 8) {
                Label("Pinned TLS · Private network", systemImage: "lock.fill")
                    .font(.system(.caption, design: .rounded, weight: .medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                Spacer(minLength: 6)
                Button(role: .destructive, action: onDisconnect) {
                    Label("Disconnect", systemImage: "wifi.slash")
                        .font(.system(.footnote, design: .rounded, weight: .semibold))
                }
                .buttonStyle(.glass)
                .controlSize(.small)
            }
        }
        .padding(.vertical, 4)
    }
}

// MARK: - Rows

struct LibraryWorkspaceRow: View {
    let workspace: Workspace

    var body: some View {
        let bound = LibrarySupport.isBound(workspace)
        HStack(spacing: 12) {
            LibraryEmblem(
                symbol: bound ? "folder.fill" : "folder.badge.questionmark",
                tint: bound ? nil : .gray,
                size: 40
            )
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(workspace.name)
                        .font(.library(.body, .semibold))
                        .lineLimit(1)
                    if !bound {
                        LibraryChip(text: "Unbound", symbol: "folder.badge.questionmark", tint: .orange)
                    }
                }
                if let directory = workspace.directory, bound {
                    Text(directory)
                        .font(.libraryMono(.caption))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                } else {
                    Text("No folder on the host")
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }
}

struct LibrarySessionRow: View {
    let session: SessionInfo

    var body: some View {
        HStack(spacing: 12) {
            LibraryEmblem(symbol: "moon.stars.fill", size: 40)
            VStack(alignment: .leading, spacing: 3) {
                Text(session.title)
                    .font(.library(.body, .semibold))
                    .lineLimit(3)
                    .multilineTextAlignment(.leading)
                HStack(spacing: 5) {
                    if session.main_thread_id != nil {
                        Image(systemName: "star.fill")
                            .font(.system(size: 9, weight: .bold))
                            .foregroundStyle(LibraryTheme.gold)
                        Text("Main thread")
                    } else {
                        Image(systemName: "sparkles")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(LibraryTheme.iris)
                        Text("No threads yet")
                    }
                }
                .font(.system(.caption, design: .rounded))
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }
}

struct LibraryThreadRow: View {
    let thread: ThreadInfo
    let isMain: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            LibraryEmblem(
                symbol: emblemSymbol,
                tint: isMain ? LibraryTheme.gold : nil,
                size: 38
            )
            VStack(alignment: .leading, spacing: 5) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(thread.title)
                        .font(.library(.body, .semibold))
                        .lineLimit(3)
                        .multilineTextAlignmentLeading()
                    if isMain {
                        Image(systemName: "star.fill")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(LibraryTheme.gold)
                            .accessibilityLabel(Text("Main thread"))
                    }
                }
                Text("\(LibraryProvider.displayName(thread.options.provider)) · \(thread.options.model)")
                    .font(.libraryMono(.caption))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                HStack(spacing: 5) {
                    LibraryChip(
                        text: LibraryPermission.title(for: thread.permission),
                        symbol: LibraryPermission.symbol(for: thread.permission),
                        tint: LibraryPermission.tint(for: thread.permission)
                    )
                    LibraryChip(
                        text: LibraryApproval.title(for: thread.approval),
                        symbol: LibraryApproval.symbol(for: thread.approval),
                        tint: LibraryApproval.tint(for: thread.approval)
                    )
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }

    private var emblemSymbol: String {
        if isMain { return "star.fill" }
        if thread.parent_thread_id != nil { return "arrow.triangle.branch" }
        return "bubble.left.fill"
    }
}

struct LibraryExploreTile: View {
    let title: String
    let symbol: String
    let tint: Color
    var enabled: Bool = true

    var body: some View {
        VStack(spacing: 8) {
            LibraryEmblem(symbol: symbol, tint: enabled ? tint : .gray, size: 38)
            Text(title)
                .font(.system(.subheadline, design: .rounded, weight: .semibold))
                .foregroundStyle(enabled ? Color.primary : Color.secondary)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 13)
        .padding(.horizontal, 6)
        .background(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .fill(enabled ? tint.opacity(0.09) : Color.primary.opacity(0.035))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(
                    enabled ? tint.opacity(0.2) : Color.primary.opacity(0.06),
                    lineWidth: 1
                )
        )
        .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .accessibilityElement(children: .combine)
        .accessibilityHint(enabled ? Text("Opens \(title)") : Text("Needs a folder bound to this workspace"))
    }
}

// MARK: - Header cards

struct LibraryWorkspaceHeader: View {
    let workspace: Workspace

    var body: some View {
        if let directory = workspace.directory, LibrarySupport.isBound(workspace) {
            HStack(alignment: .top, spacing: 12) {
                LibraryEmblem(symbol: "folder.fill", size: 40)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Folder on host")
                        .font(.system(.caption, design: .rounded, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Text(directory)
                        .font(.libraryMono(.footnote))
                        .foregroundStyle(.primary)
                        .lineLimit(3)
                        .truncationMode(.middle)
                        .multilineTextAlignmentLeading()
                        .textSelection(.enabled)
                }
                Spacer(minLength: 0)
            }
            .padding(.vertical, 2)
        } else {
            HStack(alignment: .top, spacing: 12) {
                LibraryEmblem(symbol: "folder.badge.questionmark", tint: .gray, size: 40)
                VStack(alignment: .leading, spacing: 3) {
                    Text("No folder bound")
                        .font(.library(.subheadline, .semibold))
                    Text("Sessions and chat still work. Files, Git and Terminal need a folder bound on the host.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .multilineTextAlignmentLeading()
                }
                Spacer(minLength: 0)
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                Color.orange.opacity(0.10),
                in: RoundedRectangle(cornerRadius: 12, style: .continuous)
            )
        }
    }
}

struct LibrarySessionHeader: View {
    let session: SessionInfo
    var onContinue: (() -> Void)? = nil

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack(alignment: .top, spacing: 14) {
                LibraryEmblem(symbol: "moon.stars.fill", size: 48, sparkle: true)
                Text(session.title)
                    .font(.system(.title2, design: .rounded, weight: .bold))
                    .lineLimit(4)
                    .fixedSize(horizontal: false, vertical: true)
                    .multilineTextAlignmentLeading()
                Spacer(minLength: 0)
            }
            if let onContinue {
                Button(action: onContinue) {
                    Label("Continue in Chat", systemImage: "bubble.left.and.bubble.right.fill")
                        .font(.system(.body, design: .rounded, weight: .semibold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 2)
                }
                .buttonStyle(.glassProminent)
                .controlSize(.large)
            }
        }
        .padding(.vertical, 4)
    }
}

struct LibraryThreadHeader: View {
    let thread: ThreadInfo
    let isMain: Bool
    let onOpenChat: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack(alignment: .top, spacing: 14) {
                LibraryEmblem(
                    symbol: emblemSymbol,
                    tint: isMain ? LibraryTheme.gold : nil,
                    size: 48,
                    sparkle: isMain
                )
                VStack(alignment: .leading, spacing: 3) {
                    LibraryOverline(text: overline)
                    Text(thread.title)
                        .font(.system(.title2, design: .rounded, weight: .bold))
                        .lineLimit(4)
                        .fixedSize(horizontal: false, vertical: true)
                        .multilineTextAlignmentLeading()
                }
                Spacer(minLength: 0)
            }
            Button(action: onOpenChat) {
                Label("Continue in Chat", systemImage: "bubble.left.and.bubble.right.fill")
                    .font(.system(.body, design: .rounded, weight: .semibold))
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 2)
            }
            .buttonStyle(.glassProminent)
            .controlSize(.large)
        }
        .padding(.vertical, 4)
    }

    private var emblemSymbol: String {
        if isMain { return "star.fill" }
        if thread.parent_thread_id != nil { return "arrow.triangle.branch" }
        return "bubble.left.fill"
    }

    private var overline: String {
        if isMain { return "Main thread" }
        return thread.parent_thread_id != nil ? "Forked thread" : "Thread"
    }
}

// MARK: - Cards, rows and banners

struct LibraryEmptyCard: View {
    let symbol: String
    let title: String
    let message: String
    var actionTitle: String? = nil
    var actionSymbol: String? = nil
    var action: (() -> Void)? = nil
    var secondaryTitle: String? = nil
    var secondarySymbol: String? = nil
    var secondaryAction: (() -> Void)? = nil

    var body: some View {
        VStack(spacing: 14) {
            ZStack {
                Circle()
                    .fill(LibraryTheme.softAurora)
                    .frame(width: 80, height: 80)
                Circle()
                    .strokeBorder(LibraryTheme.iris.opacity(0.22), lineWidth: 1)
                    .frame(width: 80, height: 80)
                Image(systemName: symbol)
                    .font(.system(size: 31, weight: .semibold))
                    .symbolRenderingMode(.hierarchical)
                    .foregroundStyle(LibraryTheme.aurora)
                Image(systemName: "sparkle")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(LibraryTheme.gold)
                    .offset(x: 31, y: -30)
            }
            .accessibilityHidden(true)
            VStack(spacing: 6) {
                Text(title)
                    .font(.system(.title3, design: .rounded, weight: .semibold))
                    .multilineTextAlignment(.center)
                Text(message)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if action != nil || secondaryAction != nil {
                VStack(spacing: 10) {
                    if let action {
                        Button(action: action) {
                            if let actionSymbol {
                                Label(actionTitle ?? "Continue", systemImage: actionSymbol)
                            } else {
                                Text(actionTitle ?? "Continue")
                            }
                        }
                        .buttonStyle(.glassProminent)
                        .controlSize(.large)
                    }
                    if let secondaryAction {
                        Button(action: secondaryAction) {
                            if let secondarySymbol {
                                Label(secondaryTitle ?? "Cancel", systemImage: secondarySymbol)
                            } else {
                                Text(secondaryTitle ?? "Cancel")
                            }
                        }
                        .buttonStyle(.glass)
                        .controlSize(.large)
                    }
                }
                .padding(.top, 4)
            }
        }
        .padding(.vertical, 26)
        .padding(.horizontal, 22)
        .frame(maxWidth: .infinity)
    }
}

struct LibraryErrorRow: View {
    let message: String
    var retry: (() -> Void)? = nil
    var dismiss: (() -> Void)? = nil

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 9) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.footnote)
                .foregroundStyle(.orange)
            Text(message)
                .font(.footnote)
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
                .multilineTextAlignmentLeading()
            Spacer(minLength: 8)
            if let retry {
                Button("Retry", action: retry)
                    .font(.footnote.weight(.semibold))
                    .buttonStyle(.plain)
                    .foregroundStyle(.tint)
            }
            if let dismiss {
                Button(action: dismiss) {
                    Image(systemName: "xmark")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("Dismiss"))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

struct LibraryNoticeRow: View {
    let notice: LibraryNotice

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 9) {
            Image(systemName: "checkmark.circle.fill")
                .font(.footnote)
                .foregroundStyle(.green)
            Text(notice.message)
                .font(.footnote)
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
                .multilineTextAlignmentLeading()
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(Color.green.opacity(0.12), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

struct LibraryActionRow: View {
    let symbol: String
    let title: String
    let detail: String
    var tint: Color = LibraryTheme.iris
    var destructive: Bool = false
    var enabled: Bool = true

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 15, weight: .semibold))
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(enabled ? (destructive ? Color.red : tint) : Color.secondary)
                .frame(width: 34, height: 34)
                .background(
                    (enabled ? (destructive ? Color.red : tint) : Color.secondary).opacity(0.12),
                    in: RoundedRectangle(cornerRadius: 10, style: .continuous)
                )
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.library(.subheadline, .semibold))
                    .foregroundStyle(destructive && enabled ? Color.red : (enabled ? Color.primary : Color.secondary))
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .multilineTextAlignmentLeading()
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .opacity(enabled ? 1 : 0.6)
        .accessibilityElement(children: .combine)
    }
}

struct LibraryInfoRow: View {
    let title: String
    let symbol: String
    let value: String
    var monospacedValue: Bool = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(LibraryTheme.iris)
                .frame(width: 20)
                .accessibilityHidden(true)
            Text(title)
                .font(.system(.subheadline, design: .rounded))
                .foregroundStyle(.secondary)
            Spacer(minLength: 12)
            Text(value)
                .font(monospacedValue ? .libraryMono(.footnote, .medium) : .library(.subheadline, .semibold))
                .foregroundStyle(.primary)
                .multilineTextAlignment(.trailing)
                .lineLimit(3)
                .truncationMode(.middle)
        }
        .accessibilityElement(children: .combine)
    }
}

struct LibraryLoadingRow: View {
    let message: String

    var body: some View {
        HStack(spacing: 10) {
            ProgressView()
            Text(message)
                .font(.library(.subheadline))
                .foregroundStyle(.secondary)
            Spacer(minLength: 0)
        }
        .padding(.vertical, 6)
    }
}

// MARK: - Policy editor

/// Permission and approval pickers with plain-language descriptions. Shared by
/// the new-thread composer and the thread detail screen.
struct LibraryPolicyPicker: View {
    @Binding var permission: String
    @Binding var approval: String
    var permissionNote: String? = nil

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            row(
                title: "Permission",
                symbol: LibraryPermission.symbol(for: permission),
                tint: LibraryPermission.tint(for: permission),
                detail: LibraryPermission.detail(for: permission),
                detailIsWarning: false
            ) {
                Picker("Permission", selection: $permission) {
                    ForEach(LibraryPermission.choices(including: permission)) { choice in
                        Label(choice.title, systemImage: choice.symbol).tag(choice.value)
                    }
                }
                .pickerStyle(.menu)
                .labelsHidden()
                .fixedSize(horizontal: true, vertical: false)
            }
            Divider().opacity(0.5)
            row(
                title: "Approval",
                symbol: LibraryApproval.symbol(for: approval),
                tint: LibraryApproval.tint(for: approval),
                detail: LibraryApproval.detail(for: approval),
                detailIsWarning: LibraryApproval.isRisky(approval)
            ) {
                Picker("Approval", selection: $approval) {
                    ForEach(LibraryApproval.choices(including: approval)) { choice in
                        Label(choice.title, systemImage: choice.symbol).tag(choice.value)
                    }
                }
                .pickerStyle(.menu)
                .labelsHidden()
                .fixedSize(horizontal: true, vertical: false)
            }
            if let permissionNote {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(systemName: "info.circle")
                        .font(.caption)
                        .foregroundStyle(LibraryTheme.iris)
                    Text(permissionNote)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .multilineTextAlignmentLeading()
                }
            }
        }
        .padding(.vertical, 2)
    }

    private func row<Control: View>(
        title: String,
        symbol: String,
        tint: Color,
        detail: String,
        detailIsWarning: Bool,
        @ViewBuilder control: () -> Control
    ) -> some View {
        HStack(alignment: .center, spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 14, weight: .semibold))
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(tint)
                .frame(width: 34, height: 34)
                .background(tint.opacity(0.12), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .font(.library(.subheadline, .semibold))
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(detailIsWarning ? Color.red : Color.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .multilineTextAlignmentLeading()
            }
            Spacer(minLength: 8)
            control()
        }
    }
}

// MARK: - Layout helpers

extension View {
    /// Left-aligned multiline text without repeating the modifier.
    func multilineTextAlignmentLeading() -> some View {
        multilineTextAlignment(.leading)
    }

    /// A list row that floats directly on the list background — used for
    /// banners and empty states so they aren't drawn inside a second card.
    func libraryFloatingRow() -> some View {
        listRowBackground(Color.clear).listRowSeparator(.hidden)
    }
}
