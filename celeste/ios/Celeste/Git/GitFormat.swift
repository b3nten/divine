import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

/// Semantic styling for the change kinds reported by the server. Colours are
/// system colours so they adapt to light and dark appearances.
enum GitChangeStyle {
    case modified
    case added
    case deleted
    case renamed
    case copied
    case typechange
    case untracked
    case conflicted
    case clean

    init(kind: String?) {
        switch kind {
        case "modified": self = .modified
        case "added": self = .added
        case "deleted": self = .deleted
        case "renamed": self = .renamed
        case "copied": self = .copied
        case "typechange": self = .typechange
        case "untracked": self = .untracked
        case "conflicted": self = .conflicted
        default: self = .clean
        }
    }

    var label: String {
        switch self {
        case .modified: "Modified"
        case .added: "Added"
        case .deleted: "Deleted"
        case .renamed: "Renamed"
        case .copied: "Copied"
        case .typechange: "Type Changed"
        case .untracked: "Untracked"
        case .conflicted: "Conflict"
        case .clean: "Unchanged"
        }
    }

    var shortLabel: String {
        switch self {
        case .modified: "M"
        case .added: "A"
        case .deleted: "D"
        case .renamed: "R"
        case .copied: "C"
        case .typechange: "T"
        case .untracked: "U"
        case .conflicted: "!"
        case .clean: "·"
        }
    }

    var symbol: String {
        switch self {
        case .modified: "pencil.circle.fill"
        case .added: "plus.circle.fill"
        case .deleted: "minus.circle.fill"
        case .renamed: "arrow.triangle.turn.up.right.circle.fill"
        case .copied: "doc.on.doc.fill"
        case .typechange: "arrow.left.arrow.right.circle.fill"
        case .untracked: "questionmark.circle.fill"
        case .conflicted: "exclamationmark.triangle.fill"
        case .clean: "checkmark.circle.fill"
        }
    }

    var tint: Color {
        switch self {
        case .modified: .orange
        case .added, .untracked: .green
        case .deleted, .conflicted: .red
        case .renamed, .copied: .purple
        case .typechange: .teal
        case .clean: .secondary
        }
    }
}

/// Deeper diff colours for light mode and brighter ones for dark mode, so
/// added and removed lines stay legible on tinted rows in both appearances.
enum GitPalette {
    static func add(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 0.45, green: 0.90, blue: 0.60)
            : Color(red: 0.04, green: 0.40, blue: 0.19)
    }

    static func delete(_ scheme: ColorScheme) -> Color {
        scheme == .dark
            ? Color(red: 1.0, green: 0.52, blue: 0.50)
            : Color(red: 0.66, green: 0.09, blue: 0.11)
    }
}

/// Colours and markers for unified diff lines.
enum GitDiffStyle {
    static func foreground(for kind: String, scheme: ColorScheme) -> Color {
        switch kind {
        case "add": GitPalette.add(scheme)
        case "delete": GitPalette.delete(scheme)
        case "meta": .secondary
        default: .primary
        }
    }

    static func markerTint(for kind: String, scheme: ColorScheme) -> Color {
        switch kind {
        case "add": GitPalette.add(scheme)
        case "delete": GitPalette.delete(scheme)
        default: .secondary
        }
    }

    static func background(for kind: String, scheme: ColorScheme) -> Color {
        switch kind {
        case "add": Color.green.opacity(scheme == .dark ? 0.18 : 0.13)
        case "delete": Color.red.opacity(scheme == .dark ? 0.18 : 0.12)
        default: Color.clear
        }
    }

    static func marker(for kind: String) -> String {
        switch kind {
        case "add": "+"
        case "delete": "−"
        default: " "
        }
    }
}

enum GitPasteboard {
    static func copy(_ text: String) {
        #if canImport(UIKit)
        UIPasteboard.general.string = text
        #endif
    }
}

/// Small coloured badge showing a change kind as a letter.
struct GitChangeBadge: View {
    let style: GitChangeStyle
    var size: CGFloat = 28

    var body: some View {
        Text(style.shortLabel)
            .font(.system(size: size * 0.42, weight: .bold, design: .monospaced))
            .foregroundStyle(style.tint)
            .frame(width: size, height: size)
            .background(style.tint.opacity(0.15), in: RoundedRectangle(cornerRadius: size * 0.28, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// `+n −m` counts for a diff, or a small "Binary" label.
struct GitStatLabel: View {
    @Environment(\.colorScheme) private var colorScheme
    let stat: GitDiffStat?

    var body: some View {
        if let stat {
            if stat.binary {
                Text("Binary")
                    .font(.system(.caption2, design: .rounded).weight(.medium))
                    .foregroundStyle(.secondary)
            } else if stat.additions > 0 || stat.deletions > 0 {
                HStack(spacing: 4) {
                    if stat.additions > 0 {
                        Text("+\(stat.additions)")
                            .foregroundStyle(GitPalette.add(colorScheme))
                    }
                    if stat.deletions > 0 {
                        Text("−\(stat.deletions)")
                            .foregroundStyle(GitPalette.delete(colorScheme))
                    }
                }
                .font(.system(.caption, design: .monospaced).weight(.medium))
                .lineLimit(1)
            }
        }
    }
}

/// Capsule for a branch, tag or remote decoration from `git log`.
struct GitRefChip: View {
    let text: String
    var highlighted = false

    var body: some View {
        Text(label)
            .font(.system(.caption2, design: .rounded).weight(.semibold))
            .foregroundStyle(highlighted ? Color.accentColor : Color.secondary)
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(
                (highlighted ? Color.accentColor : Color.secondary).opacity(0.13),
                in: Capsule()
            )
            .lineLimit(1)
    }

    private var label: String {
        text.replacingOccurrences(of: " -> ", with: " → ")
    }
}

/// Section heading with a count badge and optional trailing action.
struct GitSectionHeader<Trailing: View>: View {
    let title: String
    let count: Int
    let tint: Color
    let trailing: () -> Trailing

    init(title: String, count: Int, tint: Color, @ViewBuilder trailing: @escaping () -> Trailing) {
        self.title = title
        self.count = count
        self.tint = tint
        self.trailing = trailing
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(title.uppercased())
                .font(.system(.caption, design: .rounded).weight(.bold))
                .foregroundStyle(.secondary)
            Text("\(count)")
                .font(.system(.caption2, design: .rounded).weight(.bold))
                .foregroundStyle(tint)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(tint.opacity(0.15), in: Capsule())
            Spacer(minLength: 8)
            trailing()
        }
    }
}

extension GitSectionHeader where Trailing == EmptyView {
    init(title: String, count: Int, tint: Color) {
        self.init(title: title, count: count, tint: tint) { EmptyView() }
    }
}

/// Inline refresh failure with a retry action.
struct GitErrorBanner: View {
    let message: String
    let retry: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            Text("Couldn't refresh: \(message)")
                .font(.footnote)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button("Retry", action: retry)
                .font(.footnote.weight(.semibold))
                .buttonStyle(.plain)
                .foregroundStyle(.tint)
        }
    }
}
