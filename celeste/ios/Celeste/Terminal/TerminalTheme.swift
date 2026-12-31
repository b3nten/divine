#if canImport(UIKit)
import UIKit

/// Terminal colors follow the system appearance: a near-black canvas in dark
/// mode and a soft paper canvas in light mode, with readable ANSI palettes.
enum TerminalTheme {
    static let background = dynamic(
        dark: UIColor(red: 0.043, green: 0.055, blue: 0.078, alpha: 1),
        light: UIColor(red: 0.965, green: 0.969, blue: 0.976, alpha: 1))
    static let foreground = dynamic(
        dark: UIColor(red: 0.902, green: 0.914, blue: 0.937, alpha: 1),
        light: UIColor(red: 0.114, green: 0.129, blue: 0.161, alpha: 1))
    static let cursor = dynamic(
        dark: UIColor(red: 0.486, green: 0.541, blue: 1.0, alpha: 1),
        light: UIColor(red: 0.310, green: 0.365, blue: 1.0, alpha: 1))
    static let selection = dynamic(
        dark: UIColor(red: 0.486, green: 0.541, blue: 1.0, alpha: 0.34),
        light: UIColor(red: 0.310, green: 0.365, blue: 1.0, alpha: 0.24))
    private static let ansi: [UIColor] = [
        dynamic(dark: rgb(0x1E, 0x21, 0x27), light: rgb(0x24, 0x29, 0x2F)), // black
        dynamic(dark: rgb(0xE0, 0x6C, 0x75), light: rgb(0xCF, 0x22, 0x2E)), // red
        dynamic(dark: rgb(0x98, 0xC3, 0x79), light: rgb(0x11, 0x63, 0x29)), // green
        dynamic(dark: rgb(0xE5, 0xC0, 0x7E), light: rgb(0x9A, 0x67, 0x00)), // yellow
        dynamic(dark: rgb(0x61, 0xAF, 0xEF), light: rgb(0x09, 0x69, 0xDA)), // blue
        dynamic(dark: rgb(0xC6, 0x78, 0xDD), light: rgb(0x82, 0x50, 0xDF)), // magenta
        dynamic(dark: rgb(0x56, 0xB6, 0xC2), light: rgb(0x1B, 0x7C, 0x83)), // cyan
        dynamic(dark: rgb(0xAB, 0xB2, 0xBF), light: rgb(0x6E, 0x77, 0x81)), // white
        dynamic(dark: rgb(0x5C, 0x63, 0x70), light: rgb(0x8C, 0x95, 0x9F)), // bright black
        dynamic(dark: rgb(0xFF, 0x7A, 0x85), light: rgb(0xA4, 0x0E, 0x26)), // bright red
        dynamic(dark: rgb(0xB5, 0xE8, 0x90), light: rgb(0x1A, 0x7F, 0x37)), // bright green
        dynamic(dark: rgb(0xFF, 0xD6, 0x8A), light: rgb(0x7D, 0x4E, 0x00)), // bright yellow
        dynamic(dark: rgb(0x7C, 0xC4, 0xFF), light: rgb(0x05, 0x50, 0xAE)), // bright blue
        dynamic(dark: rgb(0xDE, 0x9B, 0xFF), light: rgb(0x66, 0x39, 0xBA)), // bright magenta
        dynamic(dark: rgb(0x7A, 0xD9, 0xE5), light: rgb(0x0F, 0x6F, 0x76)), // bright cyan
        dynamic(dark: rgb(0xFF, 0xFF, 0xFF), light: rgb(0x24, 0x29, 0x2F)), // bright white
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
