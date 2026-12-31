#if canImport(UIKit)
import UIKit

/// Angelcore CRT phosphor palette. Follows the system appearance: deep
/// midnight-plum CRT glass with luminous phosphor inks in dark mode, and
/// warm pearl parchment with saturated jewel inks in light mode.
enum TerminalTheme {
    // Midnight-plum CRT glass #0B0714 / warm pearl parchment #F7F3FC.
    static let background = dynamic(
        dark: UIColor(red: 0.043, green: 0.027, blue: 0.078, alpha: 1),
        light: UIColor(red: 0.969, green: 0.953, blue: 0.988, alpha: 1))
    // Pearl-white phosphor #EFE8FA / deep plum ink #231736.
    static let foreground = dynamic(
        dark: UIColor(red: 0.937, green: 0.910, blue: 0.980, alpha: 1),
        light: UIColor(red: 0.137, green: 0.090, blue: 0.212, alpha: 1))
    // Luminous champagne gold #F9CF6F / royal violet #6E39A8.
    static let cursor = dynamic(
        dark: UIColor(red: 0.976, green: 0.812, blue: 0.435, alpha: 1),
        light: UIColor(red: 0.431, green: 0.224, blue: 0.659, alpha: 1))
    // Translucent angelcore lavender #B87CF5.
    static let selection = dynamic(
        dark: rgb(0xB8, 0x7C, 0xF5).withAlphaComponent(0.34),
        light: rgb(0xB8, 0x7C, 0xF5).withAlphaComponent(0.24))
    private static let ansi: [UIColor] = [
        dynamic(dark: rgb(0x1C, 0x14, 0x2D), light: rgb(0x2A, 0x1F, 0x3D)), // black
        dynamic(dark: rgb(0xF2, 0x6B, 0x8A), light: rgb(0xBD, 0x1E, 0x4E)), // red (rose-crimson)
        dynamic(dark: rgb(0x7A, 0xE5, 0xB5), light: rgb(0x0E, 0x7A, 0x4A)), // green (phosphor mint)
        dynamic(dark: rgb(0xF7, 0xCA, 0x6B), light: rgb(0x8A, 0x5D, 0x00)), // yellow (champagne gold)
        dynamic(dark: rgb(0x78, 0xBD, 0xF8), light: rgb(0x1A, 0x5C, 0xB8)), // blue (celestial cerulean)
        dynamic(dark: rgb(0xCE, 0x96, 0xFA), light: rgb(0x6E, 0x39, 0xA8)), // magenta (angelic lavender)
        dynamic(dark: rgb(0x7C, 0xE6, 0xEE), light: rgb(0x0A, 0x6C, 0x78)), // cyan (starlight aqua)
        dynamic(dark: rgb(0xDD, 0xD2, 0xF0), light: rgb(0x6B, 0x5A, 0x85)), // white
        dynamic(dark: rgb(0x6F, 0x5D, 0x90), light: rgb(0x8A, 0x77, 0xA6)), // bright black
        dynamic(dark: rgb(0xFF, 0x94, 0xAE), light: rgb(0xD6, 0x2A, 0x5C)), // bright red
        dynamic(dark: rgb(0xA8, 0xF5, 0xD2), light: rgb(0x0F, 0x8A, 0x55)), // bright green
        dynamic(dark: rgb(0xFF, 0xE3, 0x9C), light: rgb(0x9E, 0x6A, 0x00)), // bright yellow
        dynamic(dark: rgb(0xA6, 0xD8, 0xFF), light: rgb(0x23, 0x73, 0xD0)), // bright blue
        dynamic(dark: rgb(0xE5, 0xBE, 0xFF), light: rgb(0x81, 0x49, 0xC4)), // bright magenta
        dynamic(dark: rgb(0xB4, 0xF5, 0xFA), light: rgb(0x0D, 0x7F, 0x8D)), // bright cyan
        dynamic(dark: rgb(0xFF, 0xFF, 0xFF), light: rgb(0x23, 0x17, 0x36)), // bright white
    ]

    static func foregroundColor(for color: TerminalColor) -> UIColor {
        resolved(color, defaultColor: foreground)
    }

    static func backgroundColor(for color: TerminalColor) -> UIColor {
        resolved(color, defaultColor: background)
    }

    private static func resolved(_ color: TerminalColor, defaultColor: UIColor) -> UIColor {
        switch color {
        case .default:
            return defaultColor
        case .indexed(let index):
            if Int(index) < ansi.count { return ansi[Int(index)] }
            let rgb = TerminalPalette.rgb(for: index)
            return UIColor(
                red: CGFloat(rgb.r) / 255,
                green: CGFloat(rgb.g) / 255,
                blue: CGFloat(rgb.b) / 255,
                alpha: 1)
        case .rgb(let r, let g, let b):
            return UIColor(
                red: CGFloat(r) / 255,
                green: CGFloat(g) / 255,
                blue: CGFloat(b) / 255,
                alpha: 1)
        }
    }

    private static func dynamic(dark: UIColor, light: UIColor) -> UIColor {
        UIColor { traits in
            traits.userInterfaceStyle == .dark ? dark : light
        }
    }

    private static func rgb(_ r: UInt8, _ g: UInt8, _ b: UInt8) -> UIColor {
        UIColor(red: CGFloat(r) / 255, green: CGFloat(g) / 255, blue: CGFloat(b) / 255, alpha: 1)
    }
}

/// Fixed-pitch font set and grid geometry for the terminal surface.
struct TerminalMetrics {
    let regular: UIFont
    let bold: UIFont
    let italic: UIFont
    let boldItalic: UIFont
    let cellWidth: CGFloat
    let cellHeight: CGFloat
    let baselineFromTop: CGFloat
    let horizontalPadding: CGFloat
    let verticalPadding: CGFloat

    init(fontSize: CGFloat = 13, horizontalPadding: CGFloat = 8, verticalPadding: CGFloat = 8) {
        regular = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        bold = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .bold)

        let italicTraits = regular.fontDescriptor.withSymbolicTraits(.traitItalic)
        italic = italicTraits.map { UIFont(descriptor: $0, size: fontSize) } ?? regular

        let boldItalicTraits = bold.fontDescriptor.withSymbolicTraits([.traitBold, .traitItalic])
        boldItalic = boldItalicTraits.map { UIFont(descriptor: $0, size: fontSize) } ?? bold

        let sample = "0000000000" as NSString
        cellWidth = max(1, sample.size(withAttributes: [.font: regular]).width / 10)
        cellHeight = max(1, ceil(regular.lineHeight) + 2)
        baselineFromTop = (cellHeight - regular.lineHeight) / 2 + regular.ascender
        self.horizontalPadding = horizontalPadding
        self.verticalPadding = verticalPadding
    }

    func font(bold isBold: Bool, italic isItalic: Bool) -> UIFont {
        switch (isBold, isItalic) {
        case (true, true): return boldItalic
        case (true, false): return bold
        case (false, true): return italic
        default: return regular
        }
    }

    /// Fits as many whole cells as possible inside the bounds, clamped to the
    /// same limits the server enforces.
    func gridSize(for size: CGSize) -> (cols: Int, rows: Int) {
        guard size.width > 0, size.height > 0 else { return (1, 1) }
        let usableWidth = max(0, size.width - horizontalPadding * 2)
        let usableHeight = max(0, size.height - verticalPadding * 2)
        let cols = Int(floor(usableWidth / cellWidth))
        let rows = Int(floor(usableHeight / cellHeight))
        return (
            min(max(cols, TerminalSize.minCols), TerminalSize.maxCols),
            min(max(rows, TerminalSize.minRows), TerminalSize.maxRows))
    }

    func contentHeight(lines: Int) -> CGFloat {
        verticalPadding * 2 + CGFloat(max(0, lines)) * cellHeight
    }

    func contentWidth(cols: Int) -> CGFloat {
        horizontalPadding * 2 + CGFloat(max(0, cols)) * cellWidth
    }

    /// Rect in top-left-origin canvas coordinates.
    func cellRect(line: Int, col: Int, width: Int = 1) -> CGRect {
        CGRect(
            x: horizontalPadding + CGFloat(col) * cellWidth,
            y: verticalPadding + CGFloat(line) * cellHeight,
            width: cellWidth * CGFloat(max(1, width)),
            height: cellHeight)
    }

    /// Maps a touch in canvas coordinates to a grid cell, clamped to the
    /// document so dragging past an edge keeps extending the selection.
    func cell(at point: CGPoint, lineCount: Int, cols: Int) -> (line: Int, col: Int)? {
        guard lineCount > 0, cols > 0 else { return nil }
        let line = Int(floor((point.y - verticalPadding) / cellHeight))
        let col = Int(floor((point.x - horizontalPadding) / cellWidth))
        return (
            min(max(line, 0), lineCount - 1),
            min(max(col, 0), cols - 1))
    }
}
#endif
