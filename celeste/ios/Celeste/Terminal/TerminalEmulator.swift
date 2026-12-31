import Foundation

// MARK: - Cells and attributes

enum TerminalColor: Hashable, Sendable {
    case `default`
    case indexed(UInt8)
    case rgb(UInt8, UInt8, UInt8)
}

struct TerminalAttributes: Hashable, Sendable {
    var foreground: TerminalColor = .default
    var background: TerminalColor = .default
    var bold = false
    var faint = false
    var italic = false
    var underline = false
    var blink = false
    var inverse = false
    var hidden = false
    var strikethrough = false

    static let `default` = TerminalAttributes()
}

struct TerminalCell: Hashable, Sendable {
    var text: String
    /// 2 for a wide glyph, 0 for the trailing half of one, 1 otherwise.
    var width: UInt8
    var attributes: TerminalAttributes

    static let defaultBlank = TerminalCell(text: " ", width: 1, attributes: .default)

    static func blank(background: TerminalColor = .default) -> TerminalCell {
        TerminalCell(text: " ", width: 1, attributes: TerminalAttributes(background: background))
    }

    var isContinuation: Bool { width == 0 }

    var isTrimmable: Bool {
        width == 1 && text == " " && attributes == .default
    }
}

struct TerminalLine: Equatable, Sendable {
    var cells: [TerminalCell]

    init(cells: [TerminalCell] = []) {
        self.cells = cells
    }

    init(cols: Int, blank: TerminalCell = .defaultBlank) {
        cells = Array(repeating: blank, count: max(0, cols))
    }

    func cell(at col: Int) -> TerminalCell {
        guard col >= 0, col < cells.count else { return .defaultBlank }
        return cells[col]
    }

    mutating func ensureWidth(_ width: Int) {
        if cells.count < width {
            cells.append(contentsOf: repeatElement(.defaultBlank, count: width - cells.count))
        } else if cells.count > width {
            cells.removeLast(cells.count - width)
        }
    }

    mutating func trimTrailingDefaults() {
        while let last = cells.last, last.isTrimmable {
            cells.removeLast()
        }
    }

    func string(trimTrailingSpaces: Bool = true) -> String {
        var text = ""
        text.reserveCapacity(cells.count)
        for cell in cells where !cell.isContinuation {
            text += cell.text.isEmpty ? " " : cell.text
        }
        if trimTrailingSpaces {
            while text.last == " " { text.removeLast() }
        }
        return text
    }
}

enum TerminalCursorStyle: Equatable, Sendable {
    case block(blink: Bool)
    case underline(blink: Bool)
    case bar(blink: Bool)

    var blinks: Bool {
        switch self {
        case .block(let blink), .underline(let blink), .bar(let blink): return blink
        }
    }
}

// MARK: - Width and palette

/// A small, dependency-free wcwidth approximation covering combining marks,
/// CJK, Hangul and emoji. Grapheme clusters are assembled by the emulator.
enum TerminalWidth {
    static func isRegionalIndicator(_ value: UInt32) -> Bool {
        (0x1F1E6...0x1F1FF).contains(value)
    }

    static func isEmojiModifier(_ value: UInt32) -> Bool {
        (0x1F3FB...0x1F3FF).contains(value)
    }

    static func scalarWidth(_ scalar: Unicode.Scalar) -> Int {
        let value = scalar.value
        if value == 0 { return 0 }
        if value < 0x20 || (0x7F...0x9F).contains(value) { return 0 }
        if isZeroWidth(value) { return 0 }
        if isWide(value) { return 2 }
        return 1
    }

    private static func isZeroWidth(_ value: UInt32) -> Bool {
        switch value {
        case 0x0300...0x036F, 0x0483...0x0489, 0x0591...0x05BD,
             0x05BF, 0x05C1...0x05C2, 0x05C4...0x05C5, 0x05C7,
             0x0610...0x061A, 0x064B...0x065F, 0x0670,
             0x06D6...0x06DC, 0x06DF...0x06E4, 0x06E7...0x06E8,
             0x06EA...0x06ED, 0x0711, 0x0730...0x074A,
             0x07A6...0x07B0, 0x07EB...0x07F3,
             0x0816...0x0819, 0x081B...0x0823, 0x0825...0x0827,
             0x0829...0x082D, 0x0859...0x085B, 0x08D3...0x08E1,
             0x08E3...0x0903, 0x093A...0x093C, 0x0941...0x0948,
             0x094D, 0x0951...0x0957, 0x0962...0x0963,
             0x0981...0x0983, 0x09BC, 0x09BE...0x09CD,
             0x0A01...0x0A03, 0x0A3C, 0x0A3E...0x0A4D,
             0x0A81...0x0A83, 0x0ABC, 0x0ABE...0x0ACD,
             0x0B01...0x0B03, 0x0B3C, 0x0B3E...0x0B4D,
             0x0B82, 0x0BBE...0x0BCD, 0x0BCA...0x0BCD,
             0x0C00...0x0C04, 0x0C3E...0x0C4D, 0x0C81...0x0C83,
             0x0CBC, 0x0CBE...0x0CCD, 0x0D00...0x0D03,
             0x0D3B...0x0D4D, 0x0D81...0x0D83, 0x0DCA...0x0DCD,
             0x0E31, 0x0E34...0x0E3A, 0x0E47...0x0E4E,
             0x0EB1, 0x0EB4...0x0EBC, 0x0EC8...0x0ECD,
             0x0F18...0x0F19, 0x0F35, 0x0F37, 0x0F39,
             0x0F71...0x0F7E, 0x0F80...0x0F84, 0x0F86...0x0F87,
             0x0F8D...0x0F97, 0x0F99...0x0FBC, 0x0FC6,
             0x1160...0x11FF,
             0x1AB0...0x1AFF, 0x1DC0...0x1DFF,
             0x200B...0x200F, 0x202A...0x202E, 0x2060...0x2064,
             0x2066...0x206F, 0x20D0...0x20FF, 0x20E3,
             0xFE00...0xFE0F, 0xFE20...0xFE2F, 0xFEFF,
             0x1F3FB...0x1F3FF, 0xE0100...0xE01EF:
            return true
        default:
            return false
        }
    }

    private static func isWide(_ value: UInt32) -> Bool {
        switch value {
        case 0x1100...0x115F, 0x231A...0x231B, 0x2329...0x232A,
             0x23E9...0x23EC, 0x23F0, 0x23F3, 0x25FD...0x25FE,
             0x2614...0x2615, 0x2648...0x2653, 0x267F, 0x2693,
             0x26A1, 0x26AA...0x26AB, 0x26BD...0x26BE,
             0x26C4...0x26C5, 0x26CE, 0x26D4, 0x26EA,
             0x26F2...0x26F3, 0x26F5, 0x26FA, 0x26FD, 0x2705,
             0x270A...0x270B, 0x2728, 0x274C, 0x274E,
             0x2753...0x2755, 0x2757, 0x2795...0x2797, 0x27B0,
             0x27BF, 0x2B1B...0x2B1C, 0x2B50, 0x2B55,
             0x2E80...0x303E, 0x3041...0x33FF, 0x3400...0x4DBF,
             0x4E00...0x9FFF, 0xA000...0xA4CF, 0xA960...0xA97F,
             0xAC00...0xD7A3, 0xF900...0xFAFF, 0xFE10...0xFE19,
             0xFE30...0xFE6F, 0xFF00...0xFF60, 0xFFE0...0xFFE6,
             0x1F000...0x1FAFF, 0x20000...0x3FFFD:
            return true
        default:
            return false
        }
    }
}

/// The standard 256-color palette. The theme overrides entries 0...15.
enum TerminalPalette {
    static func rgb(for index: UInt8) -> (r: UInt8, g: UInt8, b: UInt8) {
        switch index {
        case 0...15:
            let base: [(UInt8, UInt8, UInt8)] = [
                (0, 0, 0), (205, 0, 0), (0, 205, 0), (205, 205, 0),
                (0, 0, 238), (205, 0, 205), (0, 205, 205), (229, 229, 229),
                (127, 127, 127), (255, 0, 0), (0, 255, 0), (255, 255, 0),
                (92, 92, 255), (255, 0, 255), (0, 255, 255), (255, 255, 255),
            ]
            return base[Int(index)]
        case 16...231:
            let levels: [UInt8] = [0, 95, 135, 175, 215, 255]
            let n = Int(index) - 16
            return (levels[n / 36], levels[(n / 6) % 6], levels[n % 6])
        default:
            let level = UInt8(8 + (Int(index) - 232) * 10)
            return (level, level, level)
        }
    }
}

// MARK: - Screen buffers

private enum TerminalCharset {
    case ascii, decSpecial
}

private struct SavedCursor {
    var row: Int
    var col: Int
    var attributes: TerminalAttributes
    var originMode: Bool
    var g0: TerminalCharset
    var g1: TerminalCharset
    var activeCharset: Int
}

private struct Screen {
    var lines: [TerminalLine]
    var cursorRow = 0
    var cursorCol = 0
    var wrapPending = false
    var scrollTop = 0
    var scrollBottom: Int
    var originMode = false
    var savedCursor: SavedCursor?

    init(cols: Int, rows: Int) {
        lines = (0..<rows).map { _ in TerminalLine(cols: cols) }
        scrollBottom = max(0, rows - 1)
    }
}

// MARK: - CSI parameters

private struct CSIParam {
    var values: [Int?]

    var first: Int? { values.first ?? nil }
    func value(at index: Int) -> Int? {
        index < values.count ? values[index] : nil
    }
}

private struct CSIParameters {
    let marker: Unicode.Scalar?
    let groups: [CSIParam]
    let intermediates: String
    let final: Character

    init(raw: String, intermediates: String, final: Character) {
        var text = raw[...]
        if let first = text.unicodeScalars.first,
           first == "?" || first == ">" || first == "<" || first == "=" {
            marker = first
            text = text.dropFirst()
        } else {
            marker = nil
        }
        let parts = text.split(separator: ";", omittingEmptySubsequences: false)
        if parts.isEmpty {
            groups = [CSIParam(values: [])]
        } else {
            groups = parts.map { part in
                CSIParam(values: part.split(separator: ":", omittingEmptySubsequences: false).map { component in
                    // Clamp early so absurd parameters from a program cannot
                    // overflow cursor/erase arithmetic later.
                    guard let value = Int(component) else { return nil }
                    return min(max(value, 0), 1_000_000)
                })
            }
        }
        self.intermediates = intermediates
        self.final = final
    }

    /// Parameter with xterm's default for omitted or zero values.
    func count(_ index: Int, default fallback: Int = 1) -> Int {
        guard index < groups.count, let value = groups[index].first, value != 0 else {
            return fallback
        }
        return value
    }

    /// Raw parameter; zero stays zero.
    func number(_ index: Int, default fallback: Int = 0) -> Int {
        guard index < groups.count, let value = groups[index].first else { return fallback }
        return value
    }
}

// MARK: - UTF-8 decoding

private struct UTF8Decoder {
    private var needed = 0
    private var codepoint: UInt32 = 0
    private var minimum: UInt32 = 0

    mutating func push(_ byte: UInt8, _ emit: (Unicode.Scalar) -> Void) {
        if needed == 0 {
            switch byte {
            case 0x00...0x7F:
                emit(Unicode.Scalar(byte))
            case 0xC2...0xDF:
                needed = 1
                codepoint = UInt32(byte & 0x1F)
                minimum = 0x80
            case 0xE0...0xEF:
                needed = 2
                codepoint = UInt32(byte & 0x0F)
                minimum = 0x800
            case 0xF0...0xF4:
                needed = 3
                codepoint = UInt32(byte & 0x07)
                minimum = 0x10000
            default:
                emit(Unicode.Scalar(0xFFFD)!)
            }
            return
        }
        if byte & 0xC0 == 0x80 {
            codepoint = (codepoint << 6) | UInt32(byte & 0x3F)
            needed -= 1
            if needed == 0 {
                let value = codepoint
                let floor = minimum
                codepoint = 0
                if value >= floor, let scalar = Unicode.Scalar(value) {
                    emit(scalar)
                } else {
                    emit(Unicode.Scalar(0xFFFD)!)
                }
            }
            return
        }
        // A new lead byte arrived mid-sequence. Report the broken character
        // and reprocess this byte from a clean state.
        needed = 0
        codepoint = 0
        emit(Unicode.Scalar(0xFFFD)!)
        push(byte, emit)
    }
}

// MARK: - Emulator

/// A VT-style terminal screen: UTF-8/escape parsing, SGR colors, cursor and
/// scroll-region handling, main/alternate screens and bounded scrollback.
struct TerminalEmulator {
    private(set) var cols: Int
    private(set) var rows: Int
    private(set) var usingAlternate = false
    private(set) var title = ""
    private(set) var workingDirectory: String?
    private(set) var applicationCursorKeys = false
    private(set) var bracketedPasteMode = false
    private(set) var cursorVisible = true
    private(set) var cursorStyle: TerminalCursorStyle = .block(blink: true)
    private(set) var scrollbackDropped = 0
    private(set) var bellCount = 0

    let maxScrollbackLines: Int
    let maxScrollbackCells: Int

    private var main: Screen
    private var alt: Screen
    private var altInitialized = false
    private var altSavedCursor: SavedCursor?
    private var currentAttributes = TerminalAttributes.default
    private var autoWrap = true
    private var insertMode = false
    private var newlineMode = false
    private var charsets: [TerminalCharset] = [.ascii, .ascii]
    private var activeCharsetIndex = 0
    private var tabStops: [Bool]
    private var lastPrintedScalar: Unicode.Scalar?
    private var joinNext = false

    private var scrollbackStorage: [TerminalLine] = []
    private var scrollbackHead = 0
    private var scrollbackCells = 0

    private var responses: [UInt8] = []
    private var utf8Decoder = UTF8Decoder()
    private var parserState: ParserState = .ground
    private var escapeIntermediates = ""
    private var csiParameterBytes = ""
    private var csiIntermediates = ""
    private var oscScalars: [Unicode.Scalar] = []

    private enum ParserState {
        case ground, escape, csi, osc, oscEscape, string, stringEscape
    }

    init(
        cols: Int = 80,
        rows: Int = 24,
        maxScrollbackLines: Int = 5000,
        maxScrollbackCells: Int = 400_000
    ) {
        let width = min(max(cols, 1), 500)
        let height = min(max(rows, 1), 300)
        self.cols = width
        self.rows = height
        self.maxScrollbackLines = max(0, maxScrollbackLines)
        self.maxScrollbackCells = max(0, maxScrollbackCells)
        main = Screen(cols: width, rows: height)
        alt = Screen(cols: width, rows: height)
        tabStops = Self.defaultTabs(cols: width)
    }

    // MARK: Public view of the active screen

    var cursorRow: Int { active.cursorRow }
    var cursorCol: Int { active.cursorCol }
    var scrollbackCount: Int { scrollbackStorage.count - scrollbackHead }

    /// Lines the renderer should show: scrollback + active screen, or only the
    /// alternate screen while a full-screen app is running.
    var displayLineCount: Int { usingAlternate ? rows : scrollbackCount + rows }

    /// Index into `displayLine(at:)` for the cursor.
    var cursorDisplayLine: Int {
        usingAlternate ? active.cursorRow : scrollbackCount + active.cursorRow
    }

    func displayLine(at index: Int) -> TerminalLine {
        guard index >= 0, index < displayLineCount else { return TerminalLine() }
        if usingAlternate { return alt.lines[index] }
        if index < scrollbackCount {
            return scrollbackStorage[scrollbackHead + index]
        }
        let row = index - scrollbackCount
        return row < main.lines.count ? main.lines[row] : TerminalLine()
    }

    /// Text currently on the visible screen (not scrollback).
    func screenText() -> String {
        let first = usingAlternate ? 0 : scrollbackCount
        var lines: [String] = []
        lines.reserveCapacity(rows)
        for row in 0..<rows {
            lines.append(displayLine(at: first + row).string())
        }
        while let last = lines.last, last.isEmpty {
            lines.removeLast()
        }
        return lines.joined(separator: "\n")
    }

    /// Returns and clears any replies (DA, DSR) queued by the parser.
    mutating func takeResponses() -> Data {
        guard !responses.isEmpty else { return Data() }
        let data = Data(responses)
        responses.removeAll(keepingCapacity: true)
        return data
    }

    private var active: Screen {
        get { usingAlternate ? alt : main }
        set {
            if usingAlternate { alt = newValue } else { main = newValue }
        }
    }

    // MARK: Feed and parser

    mutating func feed(_ data: Data) {
        guard !data.isEmpty else { return }
        var decoder = utf8Decoder
        for byte in data {
            decoder.push(byte) { scalar in
                self.consume(scalar)
            }
        }
        utf8Decoder = decoder
    }

    private mutating func consume(_ scalar: Unicode.Scalar) {
        let value = scalar.value
        switch parserState {
        case .ground:
            switch value {
            case 0x1B:
                escapeIntermediates = ""
                parserState = .escape
            case 0x00..<0x20:
                executeControl(value)
            case 0x7F, 0x80...0x9F:
                break
            default:
                print(scalar)
            }

        case .escape:
            if value == 0x1B {
                escapeIntermediates = ""
            } else if value == 0x7F {
                break
            } else if value == 0x18 || value == 0x1A {
                parserState = .ground
            } else if value < 0x20 {
                executeControl(value)
            } else if (0x20...0x2F).contains(value) {
                if escapeIntermediates.unicodeScalars.count < 4 {
                    escapeIntermediates.unicodeScalars.append(scalar)
                }
            } else if value == 0x5B { // [
                csiParameterBytes = ""
                csiIntermediates = ""
                parserState = .csi
            } else if value == 0x5D { // ]
                oscScalars.removeAll(keepingCapacity: true)
                parserState = .osc
            } else if value == 0x50 || value == 0x58 || value == 0x5E || value == 0x5F {
                // DCS, SOS, PM and APC strings carry no meaning for this
                // emulator; consume them through their ST terminator.
                parserState = .string
            } else if (0x30...0x7E).contains(value) {
                let intermediates = escapeIntermediates
                escapeIntermediates = ""
                parserState = .ground
                dispatchEscape(final: Character(scalar), intermediates: intermediates)
            } else {
                parserState = .ground
            }

        case .csi:
            if value == 0x1B {
                escapeIntermediates = ""
                parserState = .escape
            } else if value == 0x7F {
                break
            } else if value == 0x18 || value == 0x1A {
                parserState = .ground
            } else if value < 0x20 {
                executeControl(value)
            } else if (0x30...0x3F).contains(value) {
                if csiParameterBytes.unicodeScalars.count < 256 {
                    csiParameterBytes.unicodeScalars.append(scalar)
                }
            } else if (0x20...0x2F).contains(value) {
                if csiIntermediates.unicodeScalars.count < 8 {
                    csiIntermediates.unicodeScalars.append(scalar)
                }
            } else if (0x40...0x7E).contains(value) {
                let raw = csiParameterBytes
                let intermediates = csiIntermediates
                csiParameterBytes = ""
                csiIntermediates = ""
                parserState = .ground
                dispatchCSI(final: Character(scalar), rawParams: raw, intermediates: intermediates)
            } else {
                parserState = .ground
            }

        case .osc:
            if value == 0x07 {
                finishOSC()
                parserState = .ground
            } else if value == 0x1B {
                parserState = .oscEscape
            } else if value == 0x18 || value == 0x1A {
                oscScalars.removeAll(keepingCapacity: true)
                parserState = .ground
            } else if (value >= 0x20 || value == 0x09), oscScalars.count < 4096 {
                oscScalars.append(scalar)
            }

        case .oscEscape:
            if value == 0x5C { // ESC \
                finishOSC()
                parserState = .ground
            } else {
                oscScalars.removeAll(keepingCapacity: true)
                parserState = .escape
                consume(scalar)
            }

        case .string:
            if value == 0x1B {
                parserState = .stringEscape
            } else if value == 0x18 || value == 0x1A {
                parserState = .ground
            }

        case .stringEscape:
            if value == 0x5C {
                parserState = .ground
            } else if value == 0x1B {
                parserState = .stringEscape
            } else {
                parserState = .string
            }
        }
    }

    private mutating func finishOSC() {
        guard !oscScalars.isEmpty else { return }
        let text = String(String.UnicodeScalarView(oscScalars))
        oscScalars.removeAll(keepingCapacity: true)
        dispatchOSC(text)
    }

    private mutating func dispatchOSC(_ text: String) {
        guard let semicolon = text.firstIndex(of: ";") else { return }
        let command = text[..<semicolon]
        let raw = text[text.index(after: semicolon)...]
        if command == "7" {
            if let url = URL(string: String(raw)), url.isFileURL, !url.path.isEmpty {
                workingDirectory = url.path
            }
            return
        }
        guard command == "0" || command == "2" else { return }
        var cleaned = ""
        for scalar in raw.unicodeScalars where scalar.value >= 0x20 && scalar.value != 0x7F {
            cleaned.unicodeScalars.append(scalar)
            if cleaned.count >= 200 { break }
        }
        let trimmed = cleaned.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty { title = trimmed }
    }

    private mutating func executeControl(_ value: UInt32) {
        switch value {
        case 0x07: bellCount += 1
        case 0x08: backspace()
        case 0x09: tabForward(1)
        case 0x0A, 0x0B, 0x0C: index()
        case 0x0D: carriageReturn()
        case 0x0E: activeCharsetIndex = 1
        case 0x0F: activeCharsetIndex = 0
        default: break
        }
    }

    // MARK: Escape and CSI dispatch

    private mutating func dispatchEscape(final: Character, intermediates: String) {
        switch intermediates {
        case "(":
            charsets[0] = final == "0" ? .decSpecial : .ascii
        case ")":
            charsets[1] = final == "0" ? .decSpecial : .ascii
        case "#":
            if final == "8" { alignmentTest() }
        case "":
            switch final {
            case "7": saveCursor()
            case "8": restoreCursor()
            case "D": index()
            case "E":
                carriageReturn()
                index()
            case "M": reverseIndex()
            case "H": setTabStop()
            case "c": reset()
            default: break
            }
        default:
            break
        }
    }

    private mutating func dispatchCSI(final: Character, rawParams: String, intermediates: String) {
        let params = CSIParameters(raw: rawParams, intermediates: intermediates, final: final)

        if intermediates == "!" && final == "p" {
            softReset()
            return
        }
        if intermediates == " " && final == "q" {
            setCursorStyle(params.number(0, default: 0))
            return
        }
        if intermediates == "$" && final == "p" {
            return // DECRQM: no reply needed
        }
        if let marker = params.marker {
            if marker == "?" {
                handlePrivateCSI(params)
            } else if marker == ">" && final == "c" {
                reply("\u{1b}[>0;10;1c")
            }
            return
        }

        switch final {
        case "A": cursorUp(params.count(0))
        case "B": cursorDown(params.count(0))
        case "C": cursorForward(params.count(0))
        case "D": cursorBackward(params.count(0))
        case "E": cursorDown(params.count(0)); carriageReturn()
        case "F": cursorUp(params.count(0)); carriageReturn()
        case "G", "`": setCursorColumn(params.count(0))
        case "H", "f": setCursorPosition(row: params.count(0), col: params.count(1))
        case "I": tabForward(params.count(0))
        case "J": eraseInDisplay(params.number(0, default: 0))
        case "K": eraseInLine(params.number(0, default: 0))
        case "L": insertLines(params.count(0))
        case "M": deleteLines(params.count(0))
        case "P": deleteCharacters(params.count(0))
        case "S": scrollUp(params.count(0), top: active.scrollTop, bottom: active.scrollBottom, record: true)
        case "T": scrollDown(params.count(0), top: active.scrollTop, bottom: active.scrollBottom)
        case "X": eraseCharacters(params.count(0))
        case "Z": tabBackward(params.count(0))
        case "@": insertCharacters(params.count(0))
        case "a": cursorForward(params.count(0))
        case "b": repeatLast(params.count(0))
        case "c":
            if params.number(0, default: 0) == 0 { reply("\u{1b}[?62;c") }
        case "d": setCursorRow(params.count(0))
        case "e": cursorDown(params.count(0))
        case "g": clearTabStops(params.number(0, default: 0))
        case "h": setANSIModes(params, enabled: true)
        case "l": setANSIModes(params, enabled: false)
        case "m": selectGraphicRendition(params)
        case "n": deviceStatusReport(params)
        case "r": setScrollRegion(top: params.count(0), bottom: params.count(1, default: rows))
        case "s": saveCursor()
        case "u": restoreCursor()
        default: break
        }
    }

    private mutating func handlePrivateCSI(_ params: CSIParameters) {
        switch params.final {
        case "h": setPrivateModes(params, enabled: true)
        case "l": setPrivateModes(params, enabled: false)
        case "J": eraseInDisplay(params.number(0, default: 0))
        case "K": eraseInLine(params.number(0, default: 0))
        case "n": deviceStatusReport(params)
        default: break
        }
    }

    private mutating func setANSIModes(_ params: CSIParameters, enabled: Bool) {
        for group in params.groups {
            switch group.first ?? 0 {
            case 4: insertMode = enabled
            case 20: newlineMode = enabled
            default: break
            }
        }
    }

    private mutating func setPrivateModes(_ params: CSIParameters, enabled: Bool) {
        for group in params.groups {
            switch group.first ?? 0 {
            case 1: applicationCursorKeys = enabled
            case 6:
                active.originMode = enabled
                cursorToHome()
            case 7:
                autoWrap = enabled
                active.wrapPending = false
            case 25: cursorVisible = enabled
            case 47: setAlternate(enabled: enabled, clear: false, saveRestore: false)
            case 1047: setAlternate(enabled: enabled, clear: true, saveRestore: false)
            case 1048:
                if enabled { saveCursor() } else { restoreCursor() }
            case 1049: setAlternate(enabled: enabled, clear: true, saveRestore: true)
            case 2004: bracketedPasteMode = enabled
            default: break
            }
        }
    }

    private mutating func setAlternate(enabled: Bool, clear: Bool, saveRestore: Bool) {
        if enabled {
            if usingAlternate {
                if clear { clearAlternateScreen() }
                return
            }
            if saveRestore { altSavedCursor = captureCursor() }
            usingAlternate = true
            if clear || !altInitialized {
                alt = Screen(cols: cols, rows: rows)
                altInitialized = true
                currentAttributes = .default
                activeCharsetIndex = 0
                if !saveRestore && !clear {
                    alt.cursorRow = main.cursorRow
                    alt.cursorCol = main.cursorCol
                }
            }
            alt.scrollTop = 0
            alt.scrollBottom = rows - 1
            if saveRestore || clear {
                alt.cursorRow = 0
                alt.cursorCol = 0
                alt.wrapPending = false
            }
        } else {
            guard usingAlternate else { return }
            usingAlternate = false
            if saveRestore, let saved = altSavedCursor {
                restoreCursor(saved)
                altSavedCursor = nil
            }
        }
    }

    private mutating func clearAlternateScreen() {
        alt = Screen(cols: cols, rows: rows)
        altInitialized = true
        currentAttributes = .default
        activeCharsetIndex = 0
    }

    // MARK: Printing

    private mutating func print(_ scalar: Unicode.Scalar) {
        let mapped = applyCharset(scalar)
        let value = mapped.value
        let isZWJ = value == 0x200D
        let isModifier = TerminalWidth.isEmojiModifier(value)
        let isRI = TerminalWidth.isRegionalIndicator(value)
        let width = TerminalWidth.scalarWidth(mapped)

        if joinNext {
            joinNext = false
            if appendToPreviousCell(mapped) {
                lastPrintedScalar = mapped
                return
            }
        }
        if isModifier {
            _ = appendToPreviousCell(mapped)
            return
        }
        if isZWJ {
            if appendToPreviousCell(mapped) { joinNext = true }
            return
        }
        if width == 0 {
            _ = appendToPreviousCell(mapped)
            return
        }
        if isRI, appendRegionalIndicator(mapped) {
            lastPrintedScalar = mapped
            return
        }

        var cellWidth = width == 2 && cols > 1 ? 2 : 1
        if active.wrapPending {
            if autoWrap {
                active.cursorCol = 0
                active.wrapPending = false
                index()
            } else {
                active.wrapPending = false
            }
        }
        if cellWidth == 2 && active.cursorCol == cols - 1 {
            if autoWrap {
                active.cursorCol = 0
                active.wrapPending = false
                index()
            } else {
                cellWidth = 1
            }
        }
        if active.cursorCol >= cols { active.cursorCol = cols - 1 }
        if insertMode { insertBlankCells(cellWidth, at: active.cursorCol) }
        put(mapped, width: cellWidth, atRow: active.cursorRow, col: active.cursorCol)
        lastPrintedScalar = mapped

        let next = active.cursorCol + cellWidth
        if next >= cols {
            active.cursorCol = cols - 1
            active.wrapPending = autoWrap
        } else {
            active.cursorCol = next
            active.wrapPending = false
        }
    }

    private func applyCharset(_ scalar: Unicode.Scalar) -> Unicode.Scalar {
        guard charsets[activeCharsetIndex] == .decSpecial,
              let replacement = Self.decSpecialGraphics[scalar.value],
              let mapped = Unicode.Scalar(replacement)
        else { return scalar }
        return mapped
    }

    private static let decSpecialGraphics: [UInt32: UInt32] = [
        0x5F: 0x0020, 0x60: 0x25C6, 0x61: 0x2592, 0x62: 0x2409,
        0x63: 0x240C, 0x64: 0x240D, 0x65: 0x240A, 0x66: 0x00B0,
        0x67: 0x00B1, 0x68: 0x2424, 0x69: 0x240B, 0x6A: 0x2518,
        0x6B: 0x2510, 0x6C: 0x250C, 0x6D: 0x2514, 0x6E: 0x253C,
        0x6F: 0x23BA, 0x70: 0x23BB, 0x71: 0x2500, 0x72: 0x23BC,
        0x73: 0x23BD, 0x74: 0x251C, 0x75: 0x2524, 0x76: 0x2534,
        0x77: 0x252C, 0x78: 0x2502, 0x79: 0x2264, 0x7A: 0x2265,
        0x7B: 0x03C0, 0x7C: 0x2260, 0x7D: 0x00A3, 0x7E: 0x00B7,
    ]

    private mutating func previousWrittenColumn() -> Int? {
        guard cols > 0 else { return nil }
        var col = active.wrapPending ? min(active.cursorCol, cols - 1) : active.cursorCol - 1
        guard col >= 0 else { return nil }
        col = min(col, cols - 1)
        if active.lines[active.cursorRow].cells[col].isContinuation {
            col -= 1
        }
        return col >= 0 ? col : nil
    }

    @discardableResult
    private mutating func appendToPreviousCell(_ scalar: Unicode.Scalar) -> Bool {
        guard let col = previousWrittenColumn() else { return false }
        let row = active.cursorRow
        var line = active.lines[row]
        guard col < line.cells.count, !line.cells[col].isContinuation else { return false }
        line.cells[col].text.append(Character(scalar))
        active.lines[row] = line
        return true
    }

    private mutating func appendRegionalIndicator(_ scalar: Unicode.Scalar) -> Bool {
        guard let col = previousWrittenColumn() else { return false }
        let row = active.cursorRow
        var line = active.lines[row]
        guard col < line.cells.count else { return false }
        let cell = line.cells[col]
        guard cell.width == 2,
              cell.text.unicodeScalars.count == 1,
              let first = cell.text.unicodeScalars.first,
              TerminalWidth.isRegionalIndicator(first.value)
        else { return false }
        line.cells[col].text.append(Character(scalar))
        active.lines[row] = line
        return true
    }

    private func blankCell() -> TerminalCell {
        TerminalCell.blank(background: currentAttributes.background)
    }

    private mutating func put(_ scalar: Unicode.Scalar, width: Int, atRow row: Int, col: Int) {
        var line = active.lines[row]
        clearWideOverlap(&line, at: col)
        if width == 2 { clearWideOverlap(&line, at: col + 1) }
        line.cells[col] = TerminalCell(
            text: String(Character(scalar)),
            width: UInt8(width),
            attributes: currentAttributes)
        if width == 2 {
            line.cells[col + 1] = TerminalCell(text: "", width: 0, attributes: currentAttributes)
        }
        active.lines[row] = line
    }

    private func clearWideOverlap(_ line: inout TerminalLine, at col: Int) {
        guard col >= 0, col < cols, col < line.cells.count else { return }
        let cell = line.cells[col]
        if cell.isContinuation {
            let blank = blankCell()
            if col > 0, line.cells[col - 1].width == 2 {
                line.cells[col - 1] = blank
                line.cells[col] = blank
            } else {
                line.cells[col] = blank
            }
        } else if cell.width == 2 {
            let blank = blankCell()
            line.cells[col] = blank
            if col + 1 < cols { line.cells[col + 1] = blank }
        }
    }

    private func repairWideChars(_ line: inout TerminalLine, width: Int) {
        guard line.cells.count >= width else { return }
        var col = 0
        while col < width {
            let cell = line.cells[col]
            if cell.width == 2 {
                if col + 1 < width, line.cells[col + 1].isContinuation {
                    col += 2
                    continue
                }
                line.cells[col] = blankCell()
                col += 1
            } else if cell.isContinuation {
                line.cells[col] = blankCell()
                col += 1
            } else {
                col += 1
            }
        }
    }

    private mutating func insertBlankCells(_ count: Int, at col: Int) {
        guard count > 0, col >= 0, col < cols else { return }
        let row = active.cursorRow
        var line = active.lines[row]
        clearWideOverlap(&line, at: col)
        let amount = min(count, cols - col)
        let blanks = Array(repeating: blankCell(), count: amount)
        line.cells.insert(contentsOf: blanks, at: col)
        line.cells.removeLast(amount)
        repairWideChars(&line, width: cols)
        active.lines[row] = line
    }

    // MARK: Cursor and scrolling

    private mutating func carriageReturn() {
        active.cursorCol = 0
        active.wrapPending = false
    }

    private mutating func backspace() {
        if active.cursorCol > 0 { active.cursorCol -= 1 }
        active.wrapPending = false
    }

    private mutating func index() {
        active.wrapPending = false
        if newlineMode { active.cursorCol = 0 }
        let row = active.cursorRow
        if row == active.scrollBottom {
            scrollUp(1, top: active.scrollTop, bottom: active.scrollBottom, record: true)
        } else if row >= rows - 1 {
            scrollUp(1, top: 0, bottom: rows - 1, record: true)
        } else {
            active.cursorRow = row + 1
        }
    }

    private mutating func reverseIndex() {
        active.wrapPending = false
        let row = active.cursorRow
        if row == active.scrollTop {
            scrollDown(1, top: active.scrollTop, bottom: active.scrollBottom)
        } else if row > 0 {
            active.cursorRow = row - 1
        }
    }

    private mutating func scrollUp(_ count: Int, top: Int, bottom: Int, record: Bool) {
        guard top >= 0, bottom < rows, top <= bottom else { return }
        let amount = min(max(1, count), bottom - top + 1)
        for _ in 0..<amount {
            let removed = active.lines.remove(at: top)
            if record, top == 0, !usingAlternate {
                appendScrollback(removed)
            }
            active.lines.insert(TerminalLine(cols: cols), at: bottom)
        }
    }

    private mutating func scrollDown(_ count: Int, top: Int, bottom: Int) {
        guard top >= 0, bottom < rows, top <= bottom else { return }
        let amount = min(max(1, count), bottom - top + 1)
        for _ in 0..<amount {
            active.lines.remove(at: bottom)
            active.lines.insert(TerminalLine(cols: cols), at: top)
        }
    }

    private mutating func appendScrollback(_ line: TerminalLine) {
        var trimmed = line
        trimmed.trimTrailingDefaults()
        scrollbackStorage.append(trimmed)
        scrollbackCells += trimmed.cells.count
        trimScrollback()
    }

    private mutating func trimScrollback() {
        while scrollbackCount > maxScrollbackLines || scrollbackCells > maxScrollbackCells {
            guard scrollbackHead < scrollbackStorage.count else { break }
            scrollbackCells -= scrollbackStorage[scrollbackHead].cells.count
            scrollbackHead += 1
            scrollbackDropped += 1
        }
        if scrollbackHead > 256, scrollbackHead * 2 >= scrollbackStorage.count {
            scrollbackStorage.removeFirst(scrollbackHead)
            scrollbackHead = 0
        }
    }

    private mutating func cursorUp(_ count: Int) {
        let limit = active.cursorRow >= active.scrollTop ? active.scrollTop : 0
        active.cursorRow = max(limit, active.cursorRow - count)
        active.wrapPending = false
    }

    private mutating func cursorDown(_ count: Int) {
        let limit = active.cursorRow <= active.scrollBottom ? active.scrollBottom : rows - 1
        active.cursorRow = min(limit, active.cursorRow + count)
        active.wrapPending = false
    }

    private mutating func cursorForward(_ count: Int) {
        active.cursorCol = min(cols - 1, active.cursorCol + count)
        active.wrapPending = false
    }

    private mutating func cursorBackward(_ count: Int) {
        active.cursorCol = max(0, active.cursorCol - count)
        active.wrapPending = false
    }

    private mutating func setCursorPosition(row: Int, col: Int) {
        var targetRow = max(0, row - 1)
        if active.originMode {
            targetRow = min(active.scrollBottom, active.scrollTop + targetRow)
        } else {
            targetRow = min(rows - 1, targetRow)
        }
        active.cursorRow = max(0, targetRow)
        active.cursorCol = min(cols - 1, max(0, col - 1))
        active.wrapPending = false
    }

    private mutating func setCursorColumn(_ column: Int) {
        active.cursorCol = min(cols - 1, max(0, column - 1))
        active.wrapPending = false
    }

    private mutating func setCursorRow(_ row: Int) {
        var target = max(0, row - 1)
        if active.originMode {
            target = min(active.scrollBottom, active.scrollTop + target)
        } else {
            target = min(rows - 1, target)
        }
        active.cursorRow = max(0, target)
        active.wrapPending = false
    }

    private mutating func cursorToHome() {
        active.cursorRow = active.originMode ? active.scrollTop : 0
        active.cursorCol = 0
        active.wrapPending = false
    }

    private mutating func setScrollRegion(top: Int, bottom: Int) {
        let upper = max(1, top)
        let lower = min(rows, bottom)
        guard upper < lower else { return }
        active.scrollTop = upper - 1
        active.scrollBottom = lower - 1
        cursorToHome()
    }

    // MARK: Tabs

    private static func defaultTabs(cols: Int) -> [Bool] {
        (0..<cols).map { $0 % 8 == 0 }
    }

    private mutating func tabForward(_ count: Int) {
        var col = active.cursorCol
        let amount = min(max(1, count), cols)
        for _ in 0..<amount {
            var next = col + 1
            while next < cols, !tabStops[next] { next += 1 }
            col = next < cols ? next : cols - 1
            if col >= cols - 1 { break }
        }
        active.cursorCol = min(max(col, 0), cols - 1)
        active.wrapPending = false
    }

    private mutating func tabBackward(_ count: Int) {
        var col = active.cursorCol
        let amount = min(max(1, count), cols)
        for _ in 0..<amount {
            var previous = col - 1
            while previous > 0, !tabStops[previous] { previous -= 1 }
            col = max(0, previous)
            if col == 0 { break }
        }
        active.cursorCol = min(max(col, 0), cols - 1)
        active.wrapPending = false
    }

    private mutating func setTabStop() {
        guard active.cursorCol < tabStops.count else { return }
        tabStops[active.cursorCol] = true
    }

    private mutating func clearTabStops(_ mode: Int) {
        switch mode {
        case 0:
            if active.cursorCol < tabStops.count { tabStops[active.cursorCol] = false }
        case 3:
            tabStops = Array(repeating: false, count: cols)
        default:
            break
        }
    }

    // MARK: Erasing and editing

    private mutating func eraseRange(row: Int, range: Range<Int>) {
        guard row >= 0, row < rows else { return }
        let lower = max(0, range.lowerBound)
        let upper = min(cols, range.upperBound)
        guard lower < upper else { return }
        var line = active.lines[row]
        let blank = blankCell()
        if lower > 0, line.cells[lower].isContinuation {
            line.cells[lower - 1] = blank
        }
        if upper < cols, line.cells[upper].isContinuation {
            line.cells[upper] = blank
        }
        for col in lower..<upper {
            line.cells[col] = blank
        }
        active.lines[row] = line
    }

    private mutating func eraseInDisplay(_ mode: Int) {
        switch mode {
        case 0:
            eraseRange(row: active.cursorRow, range: active.cursorCol..<cols)
            if active.cursorRow + 1 < rows {
                let blank = blankCell()
                for row in (active.cursorRow + 1)..<rows {
                    active.lines[row] = TerminalLine(cols: cols, blank: blank)
                }
            }
        case 1:
            let blank = blankCell()
            if active.cursorRow > 0 {
                for row in 0..<active.cursorRow {
                    active.lines[row] = TerminalLine(cols: cols, blank: blank)
                }
            }
            eraseRange(row: active.cursorRow, range: 0..<(active.cursorCol + 1))
        case 2:
            let blank = blankCell()
            for row in 0..<rows {
                active.lines[row] = TerminalLine(cols: cols, blank: blank)
            }
        case 3:
            scrollbackStorage.removeAll(keepingCapacity: true)
            scrollbackHead = 0
            scrollbackCells = 0
            let blank = blankCell()
            for row in 0..<rows {
                active.lines[row] = TerminalLine(cols: cols, blank: blank)
            }
        default:
            break
        }
    }

    private mutating func eraseInLine(_ mode: Int) {
        switch mode {
        case 0:
            eraseRange(row: active.cursorRow, range: active.cursorCol..<cols)
        case 1:
            eraseRange(row: active.cursorRow, range: 0..<(active.cursorCol + 1))
        case 2:
            eraseRange(row: active.cursorRow, range: 0..<cols)
        default:
            break
        }
    }

    private mutating func eraseCharacters(_ count: Int) {
        let start = active.cursorCol
        eraseRange(row: active.cursorRow, range: start..<min(cols, start + count))
    }

    private mutating func insertCharacters(_ count: Int) {
        insertBlankCells(count, at: active.cursorCol)
        active.wrapPending = false
    }

    private mutating func deleteCharacters(_ count: Int) {
        let col = active.cursorCol
        let amount = min(count, cols - col)
        guard amount > 0 else { return }
        let row = active.cursorRow
        var line = active.lines[row]
        clearWideOverlap(&line, at: col)
        if col + amount < cols {
            clearWideOverlap(&line, at: col + amount)
        }
        line.cells.removeSubrange(col..<(col + amount))
        line.cells.append(contentsOf: repeatElement(blankCell(), count: amount))
        repairWideChars(&line, width: cols)
        active.lines[row] = line
        active.wrapPending = false
    }

    private mutating func insertLines(_ count: Int) {
        let top = active.scrollTop
        let bottom = active.scrollBottom
        let row = active.cursorRow
        guard row >= top, row <= bottom else { return }
        let amount = min(count, bottom - row + 1)
        for _ in 0..<amount {
            active.lines.remove(at: bottom)
            active.lines.insert(TerminalLine(cols: cols), at: row)
        }
        active.cursorCol = 0
        active.wrapPending = false
    }

    private mutating func deleteLines(_ count: Int) {
        let top = active.scrollTop
        let bottom = active.scrollBottom
        let row = active.cursorRow
        guard row >= top, row <= bottom else { return }
        let amount = min(count, bottom - row + 1)
        for _ in 0..<amount {
            active.lines.remove(at: row)
            active.lines.insert(TerminalLine(cols: cols), at: bottom)
        }
        active.cursorCol = 0
        active.wrapPending = false
    }

    private mutating func repeatLast(_ count: Int) {
        guard let scalar = lastPrintedScalar else { return }
        let amount = min(max(1, count), 10_000)
        for _ in 0..<amount { print(scalar) }
    }

    private mutating func alignmentTest() {
        for row in 0..<rows {
            active.lines[row] = TerminalLine(
                cols: cols,
                blank: TerminalCell(text: "E", width: 1, attributes: currentAttributes))
        }
        cursorToHome()
    }

    // MARK: SGR

    private mutating func selectGraphicRendition(_ params: CSIParameters) {
        var index = 0
        while index < params.groups.count {
            let group = params.groups[index]
            let code = group.first ?? 0
            switch code {
            case 0: currentAttributes = .default
            case 1: currentAttributes.bold = true
            case 2: currentAttributes.faint = true
            case 3: currentAttributes.italic = true
            case 4:
                currentAttributes.underline = group.value(at: 1) != 0
            case 5, 6: currentAttributes.blink = true
            case 7: currentAttributes.inverse = true
            case 8: currentAttributes.hidden = true
            case 9: currentAttributes.strikethrough = true
            case 21: currentAttributes.bold = false
            case 22:
                currentAttributes.bold = false
                currentAttributes.faint = false
            case 23: currentAttributes.italic = false
            case 24: currentAttributes.underline = false
            case 25: currentAttributes.blink = false
            case 27: currentAttributes.inverse = false
            case 28: currentAttributes.hidden = false
            case 29: currentAttributes.strikethrough = false
            case 30...37: currentAttributes.foreground = .indexed(UInt8(code - 30))
            case 38, 48, 58:
                let color = extendedColor(group: group, params: params, index: &index)
                if code == 38, let color { currentAttributes.foreground = color }
                if code == 48, let color { currentAttributes.background = color }
            case 39: currentAttributes.foreground = .default
            case 40...47: currentAttributes.background = .indexed(UInt8(code - 40))
            case 49: currentAttributes.background = .default
            case 90...97: currentAttributes.foreground = .indexed(UInt8(code - 90 + 8))
            case 100...107: currentAttributes.background = .indexed(UInt8(code - 100 + 8))
            default: break
            }
            index += 1
        }
    }

    private func extendedColor(
        group: CSIParam,
        params: CSIParameters,
        index: inout Int
    ) -> TerminalColor? {
        if group.values.count > 1 {
            guard let mode = group.value(at: 1) else { return nil }
            if mode == 5, let value = group.value(at: 2) {
                return .indexed(UInt8(clamping: value))
            }
            if mode == 2 {
                if group.values.count >= 6,
                   let r = group.value(at: 3), let g = group.value(at: 4), let b = group.value(at: 5) {
                    return .rgb(UInt8(clamping: r), UInt8(clamping: g), UInt8(clamping: b))
                }
                if group.values.count >= 5,
                   let r = group.value(at: 2), let g = group.value(at: 3), let b = group.value(at: 4) {
                    return .rgb(UInt8(clamping: r), UInt8(clamping: g), UInt8(clamping: b))
                }
            }
            return nil
        }

        guard index + 1 < params.groups.count, let mode = params.groups[index + 1].first else {
            return nil
        }
        if mode == 5 {
            guard index + 2 < params.groups.count, let value = params.groups[index + 2].first else {
                index += 1
                return nil
            }
            index += 2
            return .indexed(UInt8(clamping: value))
        }
        if mode == 2 {
            guard index + 4 < params.groups.count,
                  let r = params.groups[index + 2].first,
                  let g = params.groups[index + 3].first,
                  let b = params.groups[index + 4].first
            else {
                index += 1
                return nil
            }
            index += 4
            return .rgb(UInt8(clamping: r), UInt8(clamping: g), UInt8(clamping: b))
        }
        index += 1
        return nil
    }

    // MARK: Queries, styles and cursor save/restore

    private mutating func reply(_ text: String) {
        responses.append(contentsOf: text.utf8)
    }

    private mutating func deviceStatusReport(_ params: CSIParameters) {
        if params.marker == "?" {
            if params.number(0, default: 0) == 6 {
                reply("\u{1b}[?\(active.cursorRow + 1);\(active.cursorCol + 1)R")
            }
            return
        }
        switch params.number(0, default: 0) {
        case 5: reply("\u{1b}[0n")
        case 6: reply("\u{1b}[\(active.cursorRow + 1);\(active.cursorCol + 1)R")
        default: break
        }
    }

    private mutating func setCursorStyle(_ value: Int) {
        switch value {
        case 0, 1: cursorStyle = .block(blink: true)
        case 2: cursorStyle = .block(blink: false)
        case 3: cursorStyle = .underline(blink: true)
        case 4: cursorStyle = .underline(blink: false)
        case 5: cursorStyle = .bar(blink: true)
        case 6: cursorStyle = .bar(blink: false)
        default: break
        }
    }

    private func captureCursor() -> SavedCursor {
        SavedCursor(
            row: active.cursorRow,
            col: active.cursorCol,
            attributes: currentAttributes,
            originMode: active.originMode,
            g0: charsets[0],
            g1: charsets[1],
            activeCharset: activeCharsetIndex)
    }

    private mutating func saveCursor() {
        active.savedCursor = captureCursor()
    }

    private mutating func restoreCursor() {
        guard let saved = active.savedCursor else {
            currentAttributes = .default
            active.originMode = false
            cursorToHome()
            return
        }
        restoreCursor(saved)
    }

    private mutating func restoreCursor(_ saved: SavedCursor) {
        active.cursorRow = min(max(saved.row, 0), rows - 1)
        active.cursorCol = min(max(saved.col, 0), cols - 1)
        active.wrapPending = false
        active.originMode = saved.originMode
        currentAttributes = saved.attributes
        charsets[0] = saved.g0
        charsets[1] = saved.g1
        activeCharsetIndex = saved.activeCharset
    }

    // MARK: Reset and resize

    private mutating func softReset() {
        currentAttributes = .default
        insertMode = false
        autoWrap = true
        newlineMode = false
        applicationCursorKeys = false
        bracketedPasteMode = false
        cursorVisible = true
        cursorStyle = .block(blink: true)
        active.originMode = false
        active.scrollTop = 0
        active.scrollBottom = rows - 1
        active.savedCursor = nil
        altSavedCursor = nil
        charsets = [.ascii, .ascii]
        activeCharsetIndex = 0
        lastPrintedScalar = nil
        joinNext = false
        cursorToHome()
    }

    private mutating func reset() {
        usingAlternate = false
        main = Screen(cols: cols, rows: rows)
        alt = Screen(cols: cols, rows: rows)
        altInitialized = false
        altSavedCursor = nil
        scrollbackStorage.removeAll(keepingCapacity: true)
        scrollbackHead = 0
        scrollbackCells = 0
        currentAttributes = .default
        autoWrap = true
        insertMode = false
        newlineMode = false
        applicationCursorKeys = false
        bracketedPasteMode = false
        cursorVisible = true
        cursorStyle = .block(blink: true)
        charsets = [.ascii, .ascii]
        activeCharsetIndex = 0
        tabStops = Self.defaultTabs(cols: cols)
        lastPrintedScalar = nil
        joinNext = false
        parserState = .ground
        escapeIntermediates = ""
        csiParameterBytes = ""
        csiIntermediates = ""
        oscScalars.removeAll(keepingCapacity: true)
    }

    /// Resizes both buffers. Scrollback survives; shrinking rows keeps the
    /// cursor visible by moving top lines into scrollback (main screen only).
    mutating func resize(cols newCols: Int, rows newRows: Int) {
        let width = min(max(newCols, 1), 500)
        let height = min(max(newRows, 1), 300)
        guard width != cols || height != rows else { return }

        var updatedMain = main
        resizeScreen(&updatedMain, newCols: width, newRows: height, recordScrollback: true)
        main = updatedMain

        var updatedAlt = alt
        resizeScreen(&updatedAlt, newCols: width, newRows: height, recordScrollback: false)
        alt = updatedAlt

        if width < cols { truncateScrollback(to: width) }

        let oldTabCount = tabStops.count
        cols = width
        rows = height

        if oldTabCount < width {
            for col in oldTabCount..<width {
                tabStops.append(col % 8 == 0)
            }
        } else if oldTabCount > width {
            tabStops.removeLast(oldTabCount - width)
        }

        if var saved = altSavedCursor {
            saved.row = min(max(saved.row, 0), height - 1)
            saved.col = min(max(saved.col, 0), width - 1)
            altSavedCursor = saved
        }
    }

    /// Old scrollback lines keep their own trimmed width, but a narrower
    /// terminal must not render or copy cells beyond its new right edge.
    private mutating func truncateScrollback(to width: Int) {
        guard scrollbackHead < scrollbackStorage.count else { return }
        for index in scrollbackHead..<scrollbackStorage.count {
            var line = scrollbackStorage[index]
            let before = line.cells.count
            guard before > width else { continue }
            line.cells.removeLast(before - width)
            repairWideChars(&line, width: width)
            scrollbackStorage[index] = line
            scrollbackCells += line.cells.count - before
        }
    }

    private mutating func resizeScreen(
        _ screen: inout Screen,
        newCols: Int,
        newRows: Int,
        recordScrollback: Bool
    ) {
        let oldRows = screen.lines.count
        for index in screen.lines.indices {
            screen.lines[index].ensureWidth(newCols)
            repairWideChars(&screen.lines[index], width: newCols)
        }

        if newRows < oldRows {
            let shift = max(0, screen.cursorRow - (newRows - 1))
            if shift > 0 {
                for index in 0..<min(shift, screen.lines.count) where recordScrollback {
                    appendScrollback(screen.lines[index])
                }
                let removeCount = min(shift, screen.lines.count)
                screen.lines.removeFirst(removeCount)
                screen.cursorRow = max(0, screen.cursorRow - removeCount)
                if var saved = screen.savedCursor {
                    saved.row = max(0, saved.row - removeCount)
                    screen.savedCursor = saved
                }
            }
            if screen.lines.count > newRows {
                screen.lines.removeLast(screen.lines.count - newRows)
            }
            while screen.lines.count < newRows {
                screen.lines.append(TerminalLine(cols: newCols))
            }
        } else if newRows > oldRows {
            while screen.lines.count < newRows {
                screen.lines.append(TerminalLine(cols: newCols))
            }
        }

        screen.cursorRow = min(max(screen.cursorRow, 0), newRows - 1)
        screen.cursorCol = min(max(screen.cursorCol, 0), newCols - 1)
        if screen.lines[screen.cursorRow].cells[screen.cursorCol].isContinuation,
           screen.cursorCol > 0 {
            screen.cursorCol -= 1
        }
        screen.scrollTop = 0
        screen.scrollBottom = newRows - 1
        screen.wrapPending = false
        if var saved = screen.savedCursor {
            saved.row = min(max(saved.row, 0), newRows - 1)
            saved.col = min(max(saved.col, 0), newCols - 1)
            screen.savedCursor = saved
        }
    }
}

