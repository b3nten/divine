import Foundation

/// Modifiers carried by a hardware keyboard event or a key-bar tap.
struct TerminalModifiers: OptionSet, Hashable, Sendable {
    let rawValue: UInt8

    init(rawValue: UInt8) { self.rawValue = rawValue }

    static let shift = TerminalModifiers(rawValue: 1 << 0)
    static let option = TerminalModifiers(rawValue: 1 << 1)
    static let control = TerminalModifiers(rawValue: 1 << 2)
    static let command = TerminalModifiers(rawValue: 1 << 3)
}

/// Keys that have a terminal escape sequence rather than a literal character.
enum TerminalKey: Equatable, Sendable {
    case up, down, left, right
    case home, end, pageUp, pageDown, insert, deleteForward
    case escape, tab, backtab, enter, backspace
    case function(Int)
}

/// Translates user input into the bytes a PTY expects. Kept free of UIKit so
/// the exact sequences can be covered by unit tests.
enum TerminalInput {
    static let maxPasteBytes = 192 * 1024
    static let bracketedPasteStart = "\u{1b}[200~"
    static let bracketedPasteEnd = "\u{1b}[201~"

    /// Terminals send carriage return for Enter and for every newline in a
    /// paste, regardless of which convention the clipboard or keyboard used.
    static func normalizeNewlines(_ text: String) -> String {
        var scalars = String.UnicodeScalarView()
        scalars.reserveCapacity(text.unicodeScalars.count)
        var iterator = text.unicodeScalars.makeIterator()
        var pending: Unicode.Scalar?
        while let scalar = pending ?? iterator.next() {
            pending = nil
            if scalar == "\r" {
                if let next = iterator.next() {
                    if next != "\n" { pending = next }
                }
                scalars.append("\r")
            } else if scalar == "\n" {
                scalars.append("\r")
            } else {
                scalars.append(scalar)
            }
        }
        return String(scalars)
    }

    /// The C0 byte produced by holding Control with a printable key, if any.
    static func controlByte(for scalar: Unicode.Scalar) -> UInt8? {
        switch scalar.value {
        case 0x61...0x7A: return UInt8(scalar.value - 0x60) // a...z -> 0x01...0x1A
        case 0x41...0x5A: return UInt8(scalar.value - 0x40) // A...Z -> 0x01...0x1A
        case 0x20, 0x40, 0x32: return 0x00 // space, @, 2
        case 0x5B, 0x33: return 0x1B // [, 3
        case 0x5C, 0x34: return 0x1C // \
        case 0x5D, 0x35: return 0x1D // ]
        case 0x5E, 0x36: return 0x1E // ^, 6
        case 0x5F, 0x2D, 0x2F, 0x37: return 0x1F // _, -, /, 7
        case 0x3F, 0x38: return 0x7F // ?, 8
        default: return nil
        }
    }

    /// Literal text from the software keyboard, hardware keyboard, dictation
    /// or paste. Sticky Option becomes a Meta prefix; sticky Control folds the
    /// first character into its C0 byte.
    static func text(_ text: String, modifiers: TerminalModifiers = []) -> Data {
        let normalized = normalizeNewlines(text)
        guard !normalized.isEmpty else { return Data() }
        var scalars = Array(normalized.unicodeScalars)
        let first = scalars.removeFirst()
        let rest = String(String.UnicodeScalarView(scalars))

        var bytes: [UInt8] = []
        if modifiers.contains(.option) { bytes.append(0x1B) }
        if modifiers.contains(.control), let control = controlByte(for: first) {
            bytes.append(control)
        } else {
            bytes.append(contentsOf: String(Character(first)).utf8)
        }
        bytes.append(contentsOf: rest.utf8)
        return Data(bytes)
    }

    /// Clipboard contents, optionally wrapped for bracketed paste mode.
    static func paste(_ text: String, bracketed: Bool) -> Data {
        guard !text.isEmpty else { return Data() }
        let body = normalizeNewlines(text)
        guard bracketed else { return Data(body.utf8) }
        return Data((bracketedPasteStart + body + bracketedPasteEnd).utf8)
    }

    /// Keeps a single paste below the server's input backlog ceiling. Cuts on
    /// a Unicode scalar boundary so no replacement character is introduced.
    static func boundedPasteText(_ text: String, maxBytes: Int = maxPasteBytes) -> String {
        guard maxBytes > 0 else { return "" }
        var result = String.UnicodeScalarView()
        var used = 0
        for scalar in text.unicodeScalars {
            let width: Int
            switch scalar.value {
            case 0..<0x80: width = 1
            case 0x80..<0x800: width = 2
            case 0x800..<0x10000: width = 3
            default: width = 4
            }
            if used + width > maxBytes { break }
            result.append(scalar)
            used += width
        }
        return String(result)
    }

    /// Encodes a non-character key. Arrow/Home/End honour DECCKM
    /// (application cursor keys); modified keys use xterm's CSI 1;m form.
    static func key(
        _ key: TerminalKey,
        modifiers: TerminalModifiers = [],
        applicationCursor: Bool = false
    ) -> Data {
        let modifier = modifierParameter(modifiers)
        let modified = modifier > 1
        let esc = "\u{1b}"

        switch key {
        case .up, .down, .left, .right, .home, .end:
            let final: String
            switch key {
            case .up: final = "A"
            case .down: final = "B"
            case .right: final = "C"
            case .left: final = "D"
            case .home: final = "H"
            default: final = "F"
            }
            if modified { return Data("\(esc)[1;\(modifier)\(final)".utf8) }
            return Data((applicationCursor ? "\(esc)O\(final)" : "\(esc)[\(final)").utf8)

        case .insert, .deleteForward, .pageUp, .pageDown, .function:
            let number: Int
            switch key {
            case .insert: number = 2
            case .deleteForward: number = 3
            case .pageUp: number = 5
            case .pageDown: number = 6
            case .function(let n):
                switch n {
                case 1...4:
                    let letter = ["P", "Q", "R", "S"][n - 1]
                    return Data((modified ? "\(esc)[1;\(modifier)\(letter)" : "\(esc)O\(letter)").utf8)
                case 5: number = 15
                case 6: number = 17
                case 7: number = 18
                case 8: number = 19
                case 9: number = 20
                case 10: number = 21
                case 11: number = 23
                case 12: number = 24
                default: return Data()
                }
            default: return Data()
            }
            return Data((modified ? "\(esc)[\(number);\(modifier)~" : "\(esc)[\(number)~").utf8)

        case .escape:
            return Data((modifiers.contains(.option) ? "\(esc)\(esc)" : esc).utf8)

        case .enter:
            return Data((modifiers.contains(.option) ? "\(esc)\r" : "\r").utf8)

        case .backspace:
            var bytes: [UInt8] = []
            if modifiers.contains(.option) { bytes.append(0x1B) }
            bytes.append(modifiers.contains(.control) ? 0x08 : 0x7F)
            return Data(bytes)

        case .tab:
            if modifiers.contains(.shift) { return Data("\(esc)[Z".utf8) }
            return Data((modifiers.contains(.option) ? "\(esc)\t" : "\t").utf8)

        case .backtab:
            return Data("\(esc)[Z".utf8)
        }
    }

    /// xterm's modifier parameter: 1 + Shift(1) + Option(2) + Control(4).
    static func modifierParameter(_ modifiers: TerminalModifiers) -> Int {
        var value = 1
        if modifiers.contains(.shift) { value += 1 }
        if modifiers.contains(.option) { value += 2 }
        if modifiers.contains(.control) { value += 4 }
        return value
    }
}
