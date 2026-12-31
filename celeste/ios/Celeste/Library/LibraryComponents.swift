import SwiftUI

// Reusable pieces of the library UI: emblems, rows, cards and banners.

// MARK: - Pixel glyph mapping

/// Maps the SF Symbol names used across the library to crisp pixel glyphs.
/// Unmapped names fall back to the system symbol so new call sites still work.
enum LibraryGlyphMap {
    static func glyph(for symbol: String) -> PixelGlyph? {
        switch symbol {
        case "folder", "folder.fill", "folder.badge.plus", "folder.badge.questionmark", "internaldrive.fill":
            return .folder
        case "sparkles", "sparkle", "sparkle.magnifyingglass":
            return .sparkle
        case "moon.stars.fill", "moon.stars":
            return .celeste
        case "terminal":
            return .terminal
        case "antenna.radiowaves.left.and.right", "wifi.slash", "point.3.connected.trianglepath.dotted",
             "rectangle.portrait.and.arrow.right":
            return .antenna
        case "bubble.left.and.bubble.right", "bubble.left.and.bubble.right.fill":
            return .chat
        case "exclamationmark.bubble":
            return .warning
        case "square.stack.3d.up.fill", "square.stack.3d.up":
            return .folder
        case "arrow.triangle.branch":
            return .gitBranch
        case "square.and.pencil":
            return .write
        case "pencil":
            return .edit
        case "trash":
            return .cross
        case "arrow.clockwise":
            return .refresh
        case "xmark", "xmark.circle", "xmark.circle.fill":
            return .cross
        case "checkmark", "checkmark.circle.fill":
            return .check
        case "exclamationmark.triangle", "exclamationmark.triangle.fill", "exclamationmark.circle.fill":
            return .warning
        case "lock", "lock.fill":
            return .lock
        case "plus", "plus.circle", "plus.circle.fill":
            return .plus
        case "star", "star.fill":
            return .star4
        case "chevron.right", "arrow.right":
            return .chevronRight
        case "chevron.down":
            return .chevronDown
        case "doc.on.doc":
            return .copy
        case "paperclip":
            return .paperclip
        case "sliders.horizontal.3", "cpu":
            return .sliders
        case "person.2", "person.2.fill":
            return .workers
        case "keyboard", "tv":
            return .keyboard
        case "bolt", "bolt.fill":
            return .bolt
        case "shield", "shield.fill":
            return .shield
        case "eye":
            return .eye
        case "arrow.up", "arrow.up.circle.fill":
            return .arrowUp
        case "arrow.down":
            return .arrowDown
        case "stop.fill":
            return .stop
        case "qrcode.viewfinder":
            return .search
        case "gyroscope":
            return .refresh
        default:
            return nil
        }
    }
}

/// Renders a pixel glyph when the SF Symbol name is mapped, otherwise falls
/// back to the system symbol. Passing `color: nil` inherits the foreground.
struct LibrarySymbolIcon: View {
    let symbol: String
    var size: CGFloat = 12
    var color: Color? = nil

    var body: some View {
        if let glyph = LibraryGlyphMap.glyph(for: symbol) {
            PixelIcon(glyph: glyph, size: size, color: color)
        } else if let color {
            Image(systemName: symbol)
                .font(.system(size: size * 0.9, weight: .semibold))
                .foregroundStyle(color)
                .accessibilityHidden(true)
        } else {
            Image(systemName: symbol)
                .font(.system(size: size * 0.9, weight: .semibold))
                .accessibilityHidden(true)
        }
    }
}

// MARK: - Emblems and small labels

/// Luminous crystal-glass emblem housing a crisp nearest-neighbor pixel glyph.
/// Optionally carries a tiny gold pixel star corner accent — the library's
/// celestial mark.
struct LibraryEmblem: View {
    let symbol: String
    var tint: Color? = nil
    var size: CGFloat = 44
    var sparkle: Bool = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let radius = max(9, (size * 0.26).rounded())
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        ZStack {
            shape.fill(fill.opacity(scheme == .dark ? 0.85 : 0.92))
            shape.fill(
                LinearGradient(
                    stops: [
                        .init(color: Color.white.opacity(scheme == .dark ? 0.18 : 0.34), location: 0.0),
                        .init(color: .clear, location: 0.55),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            )
            glyph
        }
        .frame(width: size, height: size)
        .overlay {
            shape.strokeBorder(
                LinearGradient(
                    colors: [
                        Color.white.opacity(scheme == .dark ? 0.35 : 0.72),
                        border.opacity(0.65),
                    ],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                ),
                lineWidth: 1
            )
        }
        .overlay(alignment: .topTrailing) {
            if sparkle {
                let badgeShape = RoundedRectangle(cornerRadius: 4, style: .continuous)
                ZStack {
                    badgeShape.fill(AngelPalette.gold(scheme))
                    PixelIcon(glyph: .star4, size: sparkleSize * 0.62, color: sparkleInk)
                }
                .frame(width: sparkleSize, height: sparkleSize)
                .overlay(
                    badgeShape.strokeBorder(Color.white.opacity(0.55), lineWidth: 0.75)
                )
                .offset(x: size * 0.10, y: -size * 0.10)
                .accessibilityHidden(true)
            }
        }
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private var glyph: some View {
        if let pixel = LibraryGlyphMap.glyph(for: symbol) {
            PixelIcon(glyph: pixel, size: glyphSize, color: .white)
        } else {
            Image(systemName: symbol)
                .font(.system(size: size * 0.42, weight: .semibold))
                .symbolRenderingMode(.hierarchical)
                .foregroundStyle(.white)
        }
    }

    /// Snap pixel icons to a 12px grid so every bitmap cell stays crisp.
    private var glyphSize: CGFloat {
        let snapped = (size * 0.48 / 12).rounded() * 12
        return min(size * 0.72, max(12, snapped))
    }

    private var sparkleSize: CGFloat { max(14, size * 0.34) }

    private var sparkleInk: Color {
        scheme == .dark ? AngelPalette.canvas(scheme) : .white
    }

    private var fill: Color {
        if let tint { return tint }
        return scheme == .dark
            ? Color(red: 0.25, green: 0.14, blue: 0.43)
            : Color(red: 0.38, green: 0.21, blue: 0.60)
    }

    private var border: Color {
        if let tint { return tint.opacity(0.9) }
        return scheme == .dark
            ? AngelPalette.lavender(scheme).opacity(0.85)
            : Color(red: 0.78, green: 0.63, blue: 0.96)
    }
}

/// Small tracked uppercase label used above titles.
struct LibraryOverline: View {
    let text: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Text(text.uppercased())
            .font(AngelFont.tag(10))
            .tracking(1.2)
            .foregroundStyle(AngelPalette.muted(scheme))
    }
}

/// List section header with a pixel star, uppercase monospaced title and
/// optional compact `PixelTag` count badge on the trailing side.
struct LibrarySectionHeader: View {
    let title: String
    let symbol: String
    var count: Int? = nil
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 6) {
            PixelIcon(glyph: .star4, size: 10, color: AngelPalette.gold(scheme))
            Text(title.uppercased())
                .font(AngelFont.tag(11))
                .tracking(1.1)
                .foregroundStyle(AngelPalette.lavender(scheme))
                .lineLimit(1)
            Spacer(minLength: 6)
            if let count {
                PixelTag(text: "\(count)", tint: AngelPalette.lavender(scheme))
            }
        }
        .textCase(nil)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text(count.map { "\(title), \($0)" } ?? title))
    }
}

/// Compact crisp pixel-bordered chip for policy, main-thread and count labels.
struct LibraryChip: View {
    let text: String
    let symbol: String
    let tint: Color
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 4) {
            LibrarySymbolIcon(symbol: symbol, size: 9, color: tint)
            Text(text.uppercased())
                .font(AngelFont.tag(9.5))
                .tracking(0.6)
                .foregroundStyle(tint)
                .lineLimit(1)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 2.5)
        .background(
            RoundedRectangle(cornerRadius: 2, style: .circular)
                .fill(tint.opacity(scheme == .dark ? 0.16 : 0.11))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 2, style: .circular)
                .strokeBorder(tint.opacity(0.42), lineWidth: 1)
        )
        .fixedSize(horizontal: true, vertical: false)
        .accessibilityElement(children: .combine)
    }
}

struct LibraryHostStatusPill: View {
    let status: LibraryHostStatus
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let statusTint = tint
        HStack(spacing: 5) {
            Rectangle()
                .fill(statusTint)
                .frame(width: 6, height: 6)
            Text(title.uppercased())
                .font(AngelFont.tag(9.5))
                .tracking(0.6)
                .foregroundStyle(statusTint)
                .lineLimit(1)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 2.5)
        .background(
            RoundedRectangle(cornerRadius: 2, style: .circular)
                .fill(statusTint.opacity(scheme == .dark ? 0.16 : 0.11))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 2, style: .circular)
                .strokeBorder(statusTint.opacity(0.42), lineWidth: 1)
        )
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
        case .connecting: AngelPalette.gold(scheme)
        case .connected: AngelPalette.mint(scheme)
        case .unreachable: AngelPalette.crimson(scheme)
        }
    }
}

// MARK: - Host summary

struct LibraryHostCard: View {
    let host: String
    let status: LibraryHostStatus
    let onDisconnect: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            HStack(alignment: .center, spacing: 12) {
                LibraryEmblem(
                    symbol: "antenna.radiowaves.left.and.right",
                    size: 44,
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
            Rectangle()
                .fill(AngelPalette.border(scheme).opacity(0.55))
                .frame(height: 1)
            HStack(spacing: 8) {
                PixelTag(text: "Pinned TLS", glyph: .lock, tint: AngelPalette.mint(scheme))
                Text("PRIVATE NETWORK")
                    .font(AngelFont.tag(9.5))
                    .tracking(0.6)
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                Spacer(minLength: 6)
                Button(role: .destructive, action: onDisconnect) {
                    HStack(spacing: 5) {
                        PixelIcon(glyph: .antenna, size: 10, color: AngelPalette.crimson(scheme))
                        Text("DISCONNECT")
                            .font(AngelFont.tag(9.5))
                            .tracking(0.5)
                            .foregroundStyle(AngelPalette.crimson(scheme))
                    }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .background(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(AngelPalette.crimson(scheme).opacity(scheme == .dark ? 0.16 : 0.10))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(AngelPalette.crimson(scheme).opacity(0.45), lineWidth: 0.75)
                    )
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("Disconnect"))
            }
        }
        .padding(14)
        .background {
            let heroShape = RoundedRectangle(cornerRadius: 16, style: .continuous)
            PixelHolofoilOverlay(
                cornerRadius: 16,
                capsule: false,
                intensityScale: 0.45,
                animated: true
            )
            .clipShape(heroShape)
        }
        .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }
}

// MARK: - Rows

struct LibraryWorkspaceRow: View {
    let workspace: Workspace
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let bound = LibrarySupport.isBound(workspace)
        HStack(spacing: 11) {
            LibraryEmblem(
                symbol: bound ? "folder.fill" : "folder.badge.questionmark",
                tint: bound ? nil : AngelPalette.muted(scheme),
                size: 38
            )
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(workspace.name)
                        .font(.library(.body, .semibold))
                        .lineLimit(1)
                    if !bound {
                        LibraryChip(
                            text: "Unbound",
                            symbol: "folder.badge.questionmark",
                            tint: AngelPalette.gold(scheme)
                        )
                    }
                }
                if let directory = workspace.directory, bound {
                    Text(directory)
                        .font(.libraryMono(.caption))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .lineLimit(1)
                        .truncationMode(.middle)
                } else {
                    Text("No folder on the host")
                        .font(AngelFont.mono(.caption))
                        .foregroundStyle(AngelPalette.muted(scheme))
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }
}

/// Session row for the workspace screen: pixel chat badge, monospaced
/// session identifier and a `MAIN` tag when the session has a main thread.
struct LibrarySessionRow: View {
    let session: SessionInfo
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 10) {
            LibraryEmblem(symbol: "bubble.left.and.bubble.right", size: 32)
            VStack(alignment: .leading, spacing: 3) {
                Text(session.title)
                    .font(.library(.body, .medium))
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                HStack(spacing: 5) {
                    Text("SESSION #\(session.id)")
                        .font(AngelFont.tag(9))
                        .tracking(0.5)
                        .foregroundStyle(AngelPalette.muted(scheme))
                    if session.main_thread_id != nil {
                        PixelTag(text: "Main", glyph: .star4, tint: AngelPalette.gold(scheme))
                    }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }
}

struct LibraryConversationTitle: View {
    let title: String

    var body: some View {
        Text(title)
            .font(.library(.body, .medium))
            .lineLimit(2)
            .multilineTextAlignment(.leading)
            .padding(.vertical, 5)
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
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(spacing: 14) {
            LibraryEmblem(symbol: symbol, size: 58, sparkle: true)
            VStack(spacing: 6) {
                Text(title)
                    .font(AngelFont.display(.title3, weight: .bold))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .multilineTextAlignment(.center)
                Text(message)
                    .font(AngelFont.body(.subheadline))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if action != nil || secondaryAction != nil {
                VStack(spacing: 10) {
                    if let action {
                        Button(action: action) {
                            HStack(spacing: 7) {
                                if let actionSymbol {
                                    LibrarySymbolIcon(symbol: actionSymbol, size: 11)
                                }
                                Text(actionTitle ?? "Continue")
                                    .lineLimit(1)
                                    .minimumScaleFactor(0.85)
                            }
                            .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(LibraryPixelButtonStyle(prominent: true))
                    }
                    if let secondaryAction {
                        Button(action: secondaryAction) {
                            HStack(spacing: 7) {
                                if let secondarySymbol {
                                    LibrarySymbolIcon(symbol: secondarySymbol, size: 11)
                                }
                                Text(secondaryTitle ?? "Cancel")
                                    .lineLimit(1)
                                    .minimumScaleFactor(0.85)
                            }
                            .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(LibraryPixelButtonStyle(prominent: false))
                    }
                }
                .padding(.top, 4)
            }
        }
        .padding(.vertical, 24)
        .padding(.horizontal, 20)
        .frame(maxWidth: .infinity)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.42 : 0.5),
            corner: 6,
            shadowOffset: 4
        )
    }
}

struct LibraryErrorRow: View {
    let message: String
    var retry: (() -> Void)? = nil
    var dismiss: (() -> Void)? = nil
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .top, spacing: 9) {
            PixelIcon(glyph: .warning, size: 14, color: AngelPalette.crimson(scheme))
            Text(message)
                .font(AngelFont.body(.footnote))
                .foregroundStyle(AngelPalette.pearl(scheme))
                .fixedSize(horizontal: false, vertical: true)
                .multilineTextAlignmentLeading()
            Spacer(minLength: 8)
            if let retry {
                Button("Retry", action: retry)
                    .font(AngelFont.tag(10))
                    .buttonStyle(.plain)
                    .foregroundStyle(AngelPalette.cerulean(scheme))
            }
            if let dismiss {
                Button(action: dismiss) {
                    PixelIcon(glyph: .cross, size: 10, color: AngelPalette.muted(scheme))
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("Dismiss"))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.crimson(scheme).opacity(0.55),
            corner: 4,
            shadowOffset: 2
        )
        .overlay(alignment: .leading) {
            Rectangle()
                .fill(AngelPalette.crimson(scheme))
                .frame(width: 2)
                .padding(.vertical, 2)
        }
    }
}

struct LibraryNoticeRow: View {
    let notice: LibraryNotice
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .top, spacing: 9) {
            PixelIcon(glyph: .check, size: 14, color: AngelPalette.mint(scheme))
            Text(notice.message)
                .font(AngelFont.body(.footnote))
                .foregroundStyle(AngelPalette.pearl(scheme))
                .fixedSize(horizontal: false, vertical: true)
                .multilineTextAlignmentLeading()
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.mint(scheme).opacity(0.55),
            corner: 4,
            shadowOffset: 2
        )
        .overlay(alignment: .leading) {
            Rectangle()
                .fill(AngelPalette.mint(scheme))
                .frame(width: 2)
                .padding(.vertical, 2)
        }
    }
}

// MARK: - Retro pixel buttons

/// Crisp pixel-beveled button style: 3pt corners, 1px border, top bevel
/// highlight, hard 2px pixel shadow when prominent and a 1px press shift.
struct LibraryPixelButtonStyle: ButtonStyle {
    var prominent: Bool = true
    var tint: Color? = nil
    var compact: Bool = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        let base = tint ?? AngelPalette.lavender(scheme)
        let shape = RoundedRectangle(cornerRadius: compact ? 10 : 12, style: .continuous)
        let foreground: Color = prominent
            ? (scheme == .dark ? AngelPalette.canvas(scheme) : .white)
            : AngelPalette.pearl(scheme)
        let fill: Color = prominent
            ? base.opacity(scheme == .dark ? 0.92 : 0.95)
            : AngelPalette.surface(scheme).opacity(scheme == .dark ? 0.46 : 0.58)
        let rim = LinearGradient(
            colors: prominent
                ? [Color.white.opacity(scheme == .dark ? 0.55 : 0.65), base.opacity(0.65)]
                : [AngelPalette.glassRimTop(scheme), base.opacity(scheme == .dark ? 0.42 : 0.34)],
            startPoint: .topLeading,
            endPoint: .bottomTrailing
        )
        return configuration.label
            .font(AngelFont.display(compact ? .caption : .subheadline, weight: .bold))
            .tracking(0.6)
            .foregroundStyle(foreground)
            .padding(.horizontal, compact ? 10 : 14)
            .padding(.vertical, compact ? 8 : 10)
            .background {
                ZStack {
                    shape.fill(fill)
                    shape.fill(
                        LinearGradient(
                            stops: [
                                .init(
                                    color: Color.white.opacity(
                                        prominent
                                            ? (scheme == .dark ? 0.22 : 0.28)
                                            : (scheme == .dark ? 0.10 : 0.55)
                                    ),
                                    location: 0.0
                                ),
                                .init(color: .clear, location: 0.55),
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                }
            }
            .overlay(shape.strokeBorder(rim, lineWidth: 1))
            .opacity(isEnabled ? (configuration.isPressed ? 0.82 : 1) : 0.45)
            .scaleEffect(configuration.isPressed ? 0.985 : 1)
            .animation(.snappy(duration: 0.14), value: configuration.isPressed)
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
