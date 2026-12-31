import Foundation
import XCTest
#if canImport(UIKit)
import UIKit
#endif
@testable import Celeste

final class TerminalTests: XCTestCase {
    // MARK: Helpers

#if canImport(UIKit)
    /// Regression test for the default cell colors: a `.default` background
    /// must resolve to the canvas color, not the foreground color.
    func testThemeDefaultColorsResolveByRole() {
        let dark = UITraitCollection(userInterfaceStyle: .dark)
        let light = UITraitCollection(userInterfaceStyle: .light)
        let darkForeground = TerminalTheme.foregroundColor(for: .default).resolvedColor(with: dark)
        let darkBackground = TerminalTheme.backgroundColor(for: .default).resolvedColor(with: dark)
        let lightForeground = TerminalTheme.foregroundColor(for: .default).resolvedColor(with: light)
        let lightBackground = TerminalTheme.backgroundColor(for: .default).resolvedColor(with: light)

        XCTAssertNotEqual(darkForeground, darkBackground)
        XCTAssertNotEqual(lightForeground, lightBackground)
        XCTAssertGreaterThan(brightness(darkForeground), brightness(darkBackground))
        XCTAssertLessThan(brightness(lightForeground), brightness(lightBackground))
    }

    private func brightness(_ color: UIColor) -> CGFloat {
        var red: CGFloat = 0
        var green: CGFloat = 0
        var blue: CGFloat = 0
        var alpha: CGFloat = 0
        _ = color.getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        return 0.2126 * red + 0.7152 * green + 0.0722 * blue
    }
#endif

    private func feed(_ emulator: inout TerminalEmulator, _ text: String) {
        emulator.feed(Data(text.utf8))
    }

    private func activeRow(_ emulator: TerminalEmulator, _ row: Int) -> String {
        let base = emulator.usingAlternate ? 0 : emulator.scrollbackCount
        return emulator.displayLine(at: base + row).string()
    }

    private func cell(_ emulator: TerminalEmulator, row: Int, col: Int) -> TerminalCell {
        let base = emulator.usingAlternate ? 0 : emulator.scrollbackCount
        return emulator.displayLine(at: base + row).cell(at: col)
    }

    private func response(_ emulator: inout TerminalEmulator) -> String {
        String(decoding: emulator.takeResponses(), as: UTF8.self)
    }

    // MARK: Wire protocol

    func testWirePathAndSizeClamping() {
        XCTAssertEqual(TerminalSize(cols: 0, rows: 0).cols, 1)
        XCTAssertEqual(TerminalSize(cols: 0, rows: 0).rows, 1)
        XCTAssertEqual(TerminalSize(cols: 900, rows: 900).cols, 500)
        XCTAssertEqual(TerminalSize(cols: 900, rows: 900).rows, 300)
        let size = TerminalSize(cols: 100, rows: 40)
        XCTAssertEqual(size.query, "cols=100&rows=40")
        XCTAssertEqual(
            TerminalWire.path(workspaceID: 42, size: size),
            "/v3/workspaces/42/terminal?cols=100&rows=40")
    }

    func testClientMessageEncoding() throws {
        let input = try TerminalWire.encode(.input(Data("hi".utf8)))
        let inputJSON = try XCTUnwrap(
            JSONSerialization.jsonObject(with: Data(input.utf8)) as? [String: Any])
        XCTAssertEqual(inputJSON["type"] as? String, "input")
        XCTAssertEqual(inputJSON["data"] as? String, "aGk=")

        let resize = try TerminalWire.encode(.resize(cols: 120, rows: 36))
        let resizeJSON = try XCTUnwrap(
            JSONSerialization.jsonObject(with: Data(resize.utf8)) as? [String: Any])
        XCTAssertEqual(resizeJSON["type"] as? String, "resize")
        XCTAssertEqual(resizeJSON["cols"] as? Int, 120)
        XCTAssertEqual(resizeJSON["rows"] as? Int, 36)
        XCTAssertNil(resizeJSON["data"])
    }

    func testServerMessageDecoding() throws {
        let ready = try TerminalWire.decode(
            #"{"type":"ready","shell":"/bin/zsh","cwd":"/tmp/work","cols":80,"rows":24}"#)
        XCTAssertEqual(
            ready,
            .ready(TerminalReady(shell: "/bin/zsh", cwd: "/tmp/work", cols: 80, rows: 24)))

        let output = try TerminalWire.decode(#"{"type":"output","data":"aGVsbG8="}"#)
        XCTAssertEqual(output, .output(Data("hello".utf8)))

        let code = try TerminalWire.decode(#"{"type":"exit","code":0}"#)
        XCTAssertEqual(code, .exit(TerminalExit(code: 0, signal: nil)))
        XCTAssertEqual(TerminalExit(code: 0, signal: nil).summary, "Shell exited with code 0.")

        let signal = try TerminalWire.decode(#"{"type":"exit","signal":15}"#)
        XCTAssertEqual(signal, .exit(TerminalExit(code: nil, signal: 15)))
        XCTAssertEqual(TerminalExit(code: nil, signal: 15).summary, "Shell ended by signal 15.")

        let error = try TerminalWire.decode(#"{"type":"error","message":"read only"}"#)
        XCTAssertEqual(error, .error("read only"))
    }

    func testMalformedServerMessagesThrow() {
        XCTAssertThrowsError(try TerminalWire.decode(#"{"type":"output","data":"%%%"}"#))
        XCTAssertThrowsError(try TerminalWire.decode(#"{"type":"surprise"}"#))
        XCTAssertThrowsError(try TerminalWire.decode("not json"))
    }

    func testInputChunkingPreservesBytes() {
        let data = Data((0..<20_000).map { UInt8($0 % 251) })
        let chunks = TerminalWire.inputChunks(for: data, maxBytes: 4096)
        XCTAssertEqual(chunks.count, 5)
        XCTAssertTrue(chunks.allSatisfy { $0.count <= 4096 && !$0.isEmpty })
        XCTAssertEqual(chunks.reduce(Data(), +), data)
        XCTAssertTrue(TerminalWire.inputChunks(for: Data()).isEmpty)
    }

    func testStandard256ColorPalette() {
        XCTAssertEqual(TerminalPalette.rgb(for: 196).r, 255)
        XCTAssertEqual(TerminalPalette.rgb(for: 196).g, 0)
        XCTAssertEqual(TerminalPalette.rgb(for: 196).b, 0)
        let cube = TerminalPalette.rgb(for: 21)
        XCTAssertEqual(cube.r, 0)
        XCTAssertEqual(cube.g, 0)
        XCTAssertEqual(cube.b, 255)
        let grey = TerminalPalette.rgb(for: 232)
        XCTAssertEqual(grey.r, 8)
        XCTAssertEqual(grey.g, 8)
        XCTAssertEqual(grey.b, 8)
        let lightGrey = TerminalPalette.rgb(for: 255)
        XCTAssertEqual(lightGrey.r, 238)
    }

    // MARK: Input encoding

    func testNewlineNormalization() {
        XCTAssertEqual(TerminalInput.normalizeNewlines("a\r\nb\rc\nd"), "a\rb\rc\rd")
        XCTAssertEqual(TerminalInput.normalizeNewlines("\r\n\r\n"), "\r\r")
        XCTAssertEqual(TerminalInput.normalizeNewlines("plain"), "plain")
    }

    func testControlAndMetaText() {
        XCTAssertEqual(TerminalInput.text("c", modifiers: .control), Data([0x03]))
        XCTAssertEqual(TerminalInput.text("A", modifiers: .control), Data([0x01]))
        XCTAssertEqual(TerminalInput.text("[", modifiers: .control), Data([0x1B]))
        XCTAssertEqual(TerminalInput.text("?", modifiers: .control), Data([0x7F]))
        XCTAssertEqual(TerminalInput.text(" ", modifiers: .control), Data([0x00]))
        XCTAssertEqual(TerminalInput.text("abc", modifiers: .control), Data([0x01, 0x62, 0x63]))
        XCTAssertEqual(TerminalInput.text("x", modifiers: [.control, .option]), Data([0x1B, 0x18]))
        XCTAssertEqual(TerminalInput.text("ls", modifiers: .option), Data([0x1B, 0x6C, 0x73]))
        XCTAssertEqual(TerminalInput.text("a\nb"), Data("a\rb".utf8))
    }

    func testArrowAndModifierSequences() {
        XCTAssertEqual(TerminalInput.key(.up), Data("\u{1b}[A".utf8))
        XCTAssertEqual(TerminalInput.key(.down, applicationCursor: true), Data("\u{1b}OB".utf8))
        XCTAssertEqual(TerminalInput.key(.right, modifiers: .shift), Data("\u{1b}[1;2C".utf8))
        XCTAssertEqual(TerminalInput.key(.left, modifiers: .option), Data("\u{1b}[1;3D".utf8))
        XCTAssertEqual(TerminalInput.key(.up, modifiers: .control), Data("\u{1b}[1;5A".utf8))
        XCTAssertEqual(
            TerminalInput.key(.right, modifiers: [.control, .shift], applicationCursor: true),
            Data("\u{1b}[1;6C".utf8))
        XCTAssertEqual(TerminalInput.key(.home), Data("\u{1b}[H".utf8))
        XCTAssertEqual(TerminalInput.key(.end, applicationCursor: true), Data("\u{1b}OF".utf8))
    }

    func testEditingAndFunctionKeySequences() {
        XCTAssertEqual(TerminalInput.key(.escape), Data([0x1B]))
        XCTAssertEqual(TerminalInput.key(.escape, modifiers: .option), Data([0x1B, 0x1B]))
        XCTAssertEqual(TerminalInput.key(.enter), Data([0x0D]))
        XCTAssertEqual(TerminalInput.key(.enter, modifiers: .option), Data([0x1B, 0x0D]))
        XCTAssertEqual(TerminalInput.key(.backspace), Data([0x7F]))
        XCTAssertEqual(TerminalInput.key(.backspace, modifiers: .control), Data([0x08]))
        XCTAssertEqual(TerminalInput.key(.backspace, modifiers: .option), Data([0x1B, 0x7F]))
        XCTAssertEqual(TerminalInput.key(.tab), Data([0x09]))
        XCTAssertEqual(TerminalInput.key(.tab, modifiers: .shift), Data("\u{1b}[Z".utf8))
        XCTAssertEqual(TerminalInput.key(.backtab), Data("\u{1b}[Z".utf8))
        XCTAssertEqual(TerminalInput.key(.deleteForward), Data("\u{1b}[3~".utf8))
        XCTAssertEqual(TerminalInput.key(.pageUp, modifiers: .shift), Data("\u{1b}[5;2~".utf8))
        XCTAssertEqual(TerminalInput.key(.pageDown), Data("\u{1b}[6~".utf8))
        XCTAssertEqual(TerminalInput.key(.insert), Data("\u{1b}[2~".utf8))
        XCTAssertEqual(TerminalInput.key(.function(1)), Data("\u{1b}OP".utf8))
        XCTAssertEqual(TerminalInput.key(.function(4), modifiers: .control), Data("\u{1b}[1;5S".utf8))
        XCTAssertEqual(TerminalInput.key(.function(5)), Data("\u{1b}[15~".utf8))
        XCTAssertEqual(TerminalInput.key(.function(12), modifiers: .option), Data("\u{1b}[24;3~".utf8))
        XCTAssertEqual(TerminalInput.key(.function(99)), Data())
    }

    func testPasteAndBounding() {
        XCTAssertEqual(TerminalInput.paste("one\ntwo", bracketed: false), Data("one\rtwo".utf8))
        XCTAssertEqual(
            TerminalInput.paste("one\ntwo", bracketed: true),
            Data("\u{1b}[200~one\rtwo\u{1b}[201~".utf8))
        XCTAssertEqual(TerminalInput.paste("", bracketed: true), Data())

        let bounded = TerminalInput.boundedPasteText("ééé", maxBytes: 5)
        XCTAssertEqual(bounded, "éé")
        XCTAssertEqual(bounded.utf8.count, 4)
        XCTAssertFalse(bounded.unicodeScalars.contains("\u{FFFD}"))
        XCTAssertEqual(TerminalInput.boundedPasteText("abc", maxBytes: 0), "")
    }

    // MARK: Printing, wrapping and cursor

    func testPrintingAndDelayedWrap() {
        var emulator = TerminalEmulator(cols: 5, rows: 3)
        feed(&emulator, "hello")
        XCTAssertEqual(activeRow(emulator, 0), "hello")
        XCTAssertEqual(emulator.cursorRow, 0)
        XCTAssertEqual(emulator.cursorCol, 4)
        // The cursor stays on the last column until the next glyph arrives.
        feed(&emulator, "X")
        XCTAssertEqual(activeRow(emulator, 0), "hello")
        XCTAssertEqual(activeRow(emulator, 1), "X")
        XCTAssertEqual(emulator.cursorRow, 1)
        XCTAssertEqual(emulator.cursorCol, 1)
    }

    func testAutowrapDisabledOverwritesLastColumn() {
        var emulator = TerminalEmulator(cols: 4, rows: 2)
        feed(&emulator, "\u{1b}[?7l")
        feed(&emulator, "abcde")
        XCTAssertEqual(activeRow(emulator, 0), "abce")
        XCTAssertEqual(emulator.cursorRow, 0)
        XCTAssertEqual(emulator.cursorCol, 3)
    }

    func testBackspaceCarriageReturnAndTabs() {
        var emulator = TerminalEmulator(cols: 12, rows: 2)
        feed(&emulator, "abc\u{08}X")
        XCTAssertEqual(activeRow(emulator, 0), "abX")
        feed(&emulator, "\rHE")
        XCTAssertEqual(activeRow(emulator, 0), "HEX")
        feed(&emulator, "\r\tZ")
        XCTAssertEqual(cell(emulator, row: 0, col: 8).text, "Z")
        XCTAssertEqual(cell(emulator, row: 0, col: 7).text, " ")
    }

    func testInsertModeAndNewlineMode() {
        var emulator = TerminalEmulator(cols: 8, rows: 2)
        feed(&emulator, "ab\r")
        feed(&emulator, "\u{1b}[4hX")
        XCTAssertEqual(activeRow(emulator, 0), "Xab")
        feed(&emulator, "\u{1b}[4l\u{1b}[20h\r\nY")
        XCTAssertEqual(activeRow(emulator, 1), "Y")
        XCTAssertEqual(emulator.cursorCol, 1)
    }

    // MARK: Erasing, editing and attributes

    func testEraseDisplayLineAndBackgroundColor() {
        var emulator = TerminalEmulator(cols: 6, rows: 3)
        feed(&emulator, "abc\r\ndef")
        feed(&emulator, "\u{1b}[1;1H\u{1b}[1K")
        XCTAssertEqual(activeRow(emulator, 0), " bc")
        XCTAssertEqual(activeRow(emulator, 1), "def")
        feed(&emulator, "\u{1b}[1;1H\u{1b}[41m\u{1b}[2J")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).attributes.background, .indexed(1))
        XCTAssertEqual(cell(emulator, row: 2, col: 5).attributes.background, .indexed(1))
        feed(&emulator, "\u{1b}[0m\u{1b}[1;2Hxy\u{1b}[0K")
        XCTAssertEqual(activeRow(emulator, 0), " xy")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).attributes.background, .indexed(1))
        XCTAssertEqual(cell(emulator, row: 0, col: 5).attributes.background, .default)
    }

    func testEraseInDisplayVariants() {
        var emulator = TerminalEmulator(cols: 4, rows: 3)
        feed(&emulator, "aaaa\r\nbbbb\r\ncccc")
        feed(&emulator, "\u{1b}[2;3H\u{1b}[0J")
        XCTAssertEqual(activeRow(emulator, 0), "aaaa")
        XCTAssertEqual(activeRow(emulator, 1), "bb")
        XCTAssertEqual(activeRow(emulator, 2), "")

        feed(&emulator, "\u{1b}[2J\u{1b}[2;1Habcd\u{1b}[2;3H\u{1b}[1J")
        XCTAssertEqual(activeRow(emulator, 0), "")
        XCTAssertEqual(activeRow(emulator, 1), "   d")
        XCTAssertEqual(activeRow(emulator, 2), "")
    }

    func testInsertDeleteAndEraseCharacters() {
        var emulator = TerminalEmulator(cols: 6, rows: 2)
        feed(&emulator, "abcdef\u{1b}[1;1H\u{1b}[2@")
        XCTAssertEqual(activeRow(emulator, 0), "  abcd")
        feed(&emulator, "\u{1b}[2P")
        XCTAssertEqual(activeRow(emulator, 0), "abcd")
        XCTAssertEqual(cell(emulator, row: 0, col: 5).text, " ")
        feed(&emulator, "\u{1b}[2X")
        XCTAssertEqual(activeRow(emulator, 0), "  cd")
        XCTAssertEqual(cell(emulator, row: 0, col: 5).text, " ")

        var repeater = TerminalEmulator(cols: 6, rows: 1)
        feed(&repeater, "a\u{1b}[3b")
        XCTAssertEqual(activeRow(repeater, 0), "aaaa")
    }

    func testInsertAndDeleteLinesRespectScrollRegion() {
        var emulator = TerminalEmulator(cols: 4, rows: 4)
        feed(&emulator, "aa\r\nbb\r\ncc\r\ndd")
        feed(&emulator, "\u{1b}[2;3r\u{1b}[2;1H\u{1b}[1L")
        XCTAssertEqual(activeRow(emulator, 0), "aa")
        XCTAssertEqual(activeRow(emulator, 1), "")
        XCTAssertEqual(activeRow(emulator, 2), "bb")
        XCTAssertEqual(activeRow(emulator, 3), "dd")
        feed(&emulator, "\u{1b}[2;1H\u{1b}[1M")
        XCTAssertEqual(activeRow(emulator, 1), "bb")
        XCTAssertEqual(activeRow(emulator, 2), "")
        XCTAssertEqual(emulator.scrollbackCount, 0)
    }

    func testSGRColorsAndFlags() {
        var emulator = TerminalEmulator(cols: 10, rows: 2)
        feed(&emulator, "\u{1b}[1;2;3;4;7;9;31;44mX")
        let styled = cell(emulator, row: 0, col: 0)
        XCTAssertTrue(styled.attributes.bold)
        XCTAssertTrue(styled.attributes.faint)
        XCTAssertTrue(styled.attributes.italic)
        XCTAssertTrue(styled.attributes.underline)
        XCTAssertTrue(styled.attributes.inverse)
        XCTAssertTrue(styled.attributes.strikethrough)
        XCTAssertEqual(styled.attributes.foreground, .indexed(1))
        XCTAssertEqual(styled.attributes.background, .indexed(4))

        feed(&emulator, "\u{1b}[22;23;24;27;29;39;49mY")
        XCTAssertEqual(cell(emulator, row: 0, col: 1).attributes, .default)

        feed(&emulator, "\u{1b}[91;102mZ")
        XCTAssertEqual(cell(emulator, row: 0, col: 2).attributes.foreground, .indexed(9))
        XCTAssertEqual(cell(emulator, row: 0, col: 2).attributes.background, .indexed(10))

        feed(&emulator, "\u{1b}[38;5;196;48;2;1;2;3mC")
        XCTAssertEqual(cell(emulator, row: 0, col: 3).attributes.foreground, .indexed(196))
        XCTAssertEqual(cell(emulator, row: 0, col: 3).attributes.background, .rgb(1, 2, 3))

        feed(&emulator, "\u{1b}[0;38:2::4:5:6;48:5:200mD")
        XCTAssertEqual(cell(emulator, row: 0, col: 4).attributes.foreground, .rgb(4, 5, 6))
        XCTAssertEqual(cell(emulator, row: 0, col: 4).attributes.background, .indexed(200))

        feed(&emulator, "\u{1b}[0;4:3mE\u{1b}[4:0mF")
        XCTAssertTrue(cell(emulator, row: 0, col: 5).attributes.underline)
        XCTAssertFalse(cell(emulator, row: 0, col: 6).attributes.underline)
    }

    // MARK: Cursor, regions and scrollback

    func testCursorMovementAndSaveRestore() {
        var emulator = TerminalEmulator(cols: 8, rows: 5)
        feed(&emulator, "\u{1b}[3;5H")
        XCTAssertEqual(emulator.cursorRow, 2)
        XCTAssertEqual(emulator.cursorCol, 4)
        feed(&emulator, "\u{1b}[2A\u{1b}[3D")
        XCTAssertEqual(emulator.cursorRow, 0)
        XCTAssertEqual(emulator.cursorCol, 1)
        feed(&emulator, "\u{1b}[9B\u{1b}[99C")
        XCTAssertEqual(emulator.cursorRow, 4)
        XCTAssertEqual(emulator.cursorCol, 7)
        feed(&emulator, "\u{1b}[2;3H\u{1b}7\u{1b}[1;1H\u{1b}[31m\u{1b}8")
        XCTAssertEqual(emulator.cursorRow, 1)
        XCTAssertEqual(emulator.cursorCol, 2)
        XCTAssertEqual(cell(emulator, row: 1, col: 2).attributes.foreground, .default)
    }

    func testScrollRegionOriginModeAndReverseIndex() {
        var emulator = TerminalEmulator(cols: 4, rows: 5)
        feed(&emulator, "a\r\nb\r\nc\r\nd\r\ne")
        feed(&emulator, "\u{1b}[2;4r\u{1b}[?6h\u{1b}[1;1H")
        XCTAssertEqual(emulator.cursorRow, 1)
        feed(&emulator, "\u{1b}[99;1H")
        XCTAssertEqual(emulator.cursorRow, 3)
        feed(&emulator, "\u{1b}[1;1H\u{1b}M") // reverse index at the top margin scrolls down
        XCTAssertEqual(emulator.cursorRow, 1)
        XCTAssertEqual(activeRow(emulator, 0), "a")
        XCTAssertEqual(activeRow(emulator, 1), "")
        XCTAssertEqual(activeRow(emulator, 2), "b")
        XCTAssertEqual(activeRow(emulator, 3), "c")
        XCTAssertEqual(activeRow(emulator, 4), "e")
        XCTAssertEqual(emulator.scrollbackCount, 0)
        feed(&emulator, "\u{1b}[?6l\u{1b}[1;1H")
        XCTAssertEqual(emulator.cursorRow, 0)
    }

    func testScrollbackAndDisplayLines() {
        var emulator = TerminalEmulator(cols: 8, rows: 3)
        feed(&emulator, "one\r\ntwo\r\nthree\r\nfour")
        XCTAssertEqual(emulator.scrollbackCount, 1)
        XCTAssertEqual(emulator.displayLineCount, 4)
        XCTAssertEqual(emulator.displayLine(at: 0).string(), "one")
        XCTAssertEqual(emulator.displayLine(at: 1).string(), "two")
        XCTAssertEqual(emulator.displayLine(at: 3).string(), "four")
        XCTAssertEqual(emulator.cursorDisplayLine, 3)
        XCTAssertEqual(emulator.screenText(), "two\nthree\nfour")
    }

    func testScrollbackIsBounded() {
        var emulator = TerminalEmulator(cols: 4, rows: 2, maxScrollbackLines: 3, maxScrollbackCells: 100)
        feed(&emulator, "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7")
        XCTAssertEqual(emulator.scrollbackCount, 3)
        XCTAssertEqual(emulator.scrollbackDropped, 2)
        XCTAssertEqual(emulator.displayLine(at: 0).string(), "3")
        XCTAssertEqual(emulator.displayLine(at: 2).string(), "5")
        XCTAssertEqual(emulator.displayLine(at: 3).string(), "6")
        XCTAssertEqual(emulator.displayLine(at: 4).string(), "7")

        var capped = TerminalEmulator(cols: 20, rows: 2, maxScrollbackLines: 100, maxScrollbackCells: 10)
        capped.feed(Data("abcdefghij\r\nklmnopqrst\r\nuvwxyz\r\n".utf8))
        XCTAssertLessThanOrEqual(capped.scrollbackCount, 1)
    }

    func testClearScrollback() {
        var emulator = TerminalEmulator(cols: 4, rows: 2)
        feed(&emulator, "a\r\nb\r\nc\r\nd")
        XCTAssertEqual(emulator.scrollbackCount, 2)
        feed(&emulator, "\u{1b}[3J")
        XCTAssertEqual(emulator.scrollbackCount, 0)
        XCTAssertEqual(emulator.displayLineCount, 2)
        XCTAssertEqual(emulator.screenText(), "")
    }

    func testResizeShrinkingKeepsCursorVisible() {
        var emulator = TerminalEmulator(cols: 6, rows: 4)
        feed(&emulator, "r0\r\nr1\r\nr2\r\nr3")
        emulator.resize(cols: 6, rows: 2)
        XCTAssertEqual(emulator.scrollbackCount, 2)
        XCTAssertEqual(emulator.cursorRow, 1)
        XCTAssertEqual(emulator.displayLine(at: 0).string(), "r0")
        XCTAssertEqual(emulator.displayLine(at: 1).string(), "r1")
        XCTAssertEqual(emulator.displayLine(at: 2).string(), "r2")
        XCTAssertEqual(emulator.displayLine(at: 3).string(), "r3")

        emulator.resize(cols: 6, rows: 4)
        XCTAssertEqual(activeRow(emulator, 0), "r2")
        XCTAssertEqual(activeRow(emulator, 1), "r3")
        XCTAssertEqual(activeRow(emulator, 2), "")
        XCTAssertEqual(emulator.cursorRow, 1)
    }

    func testResizeWidthTruncatesAndRepairsWideGlyphs() {
        var emulator = TerminalEmulator(cols: 10, rows: 2)
        feed(&emulator, "0123456789")
        emulator.resize(cols: 5, rows: 2)
        XCTAssertEqual(activeRow(emulator, 0), "01234")
        XCTAssertEqual(emulator.cursorCol, 4)

        var wide = TerminalEmulator(cols: 4, rows: 1)
        feed(&wide, "ab中")
        XCTAssertEqual(cell(wide, row: 0, col: 2).width, 2)
        wide.resize(cols: 3, rows: 1)
        XCTAssertEqual(activeRow(wide, 0), "ab")
        XCTAssertEqual(cell(wide, row: 0, col: 2).width, 1)
    }

    func testResizeShrinksScrollbackWidthOnDisplay() {
        var emulator = TerminalEmulator(cols: 6, rows: 1)
        feed(&emulator, "abcdef\r\nxy")
        XCTAssertEqual(emulator.scrollbackCount, 1)
        emulator.resize(cols: 3, rows: 1)
        XCTAssertEqual(emulator.displayLine(at: 0).string(), "abc")
        XCTAssertEqual(activeRow(emulator, 0), "xy")
    }

    // MARK: Alternate screen

    func testAlternateScreenRestoresMainAndCursor() {
        var emulator = TerminalEmulator(cols: 8, rows: 3)
        feed(&emulator, "main\r\nline\u{1b}[2;3H")
        let mainRow = emulator.cursorRow
        let mainCol = emulator.cursorCol
        feed(&emulator, "\u{1b}[?1049h")
        XCTAssertTrue(emulator.usingAlternate)
        XCTAssertEqual(emulator.displayLineCount, 3)
        XCTAssertEqual(emulator.screenText(), "")
        feed(&emulator, "alt\r\nmore\r\ntail\r\npush")
        XCTAssertEqual(emulator.scrollbackCount, 0)
        XCTAssertEqual(emulator.screenText(), "more\ntail\npush")

        feed(&emulator, "\u{1b}[?1049l")
        XCTAssertFalse(emulator.usingAlternate)
        XCTAssertEqual(emulator.cursorRow, mainRow)
        XCTAssertEqual(emulator.cursorCol, mainCol)
        XCTAssertEqual(emulator.screenText(), "main\nline")
    }

    func testAlternateBuffer47And1047() {
        var emulator = TerminalEmulator(cols: 6, rows: 2)
        feed(&emulator, "main")
        feed(&emulator, "\u{1b}[?47h")
        XCTAssertTrue(emulator.usingAlternate)
        feed(&emulator, "alt")
        feed(&emulator, "\u{1b}[?47l")
        XCTAssertEqual(emulator.screenText(), "main")

        feed(&emulator, "\u{1b}[?1047h")
        XCTAssertTrue(emulator.usingAlternate)
        XCTAssertEqual(emulator.screenText(), "")
        feed(&emulator, "\u{1b}[?1047l")
        XCTAssertEqual(emulator.screenText(), "main")
    }

    // MARK: Unicode

    func testUTF8SplitAcrossChunksAndWidths() {
        var emulator = TerminalEmulator(cols: 8, rows: 2)
        let bytes = Array("hé中😀".utf8)
        for byte in bytes {
            emulator.feed(Data([byte]))
        }
        XCTAssertEqual(activeRow(emulator, 0), "hé中😀")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).width, 1)
        XCTAssertEqual(cell(emulator, row: 0, col: 1).width, 1)
        XCTAssertEqual(cell(emulator, row: 0, col: 2).width, 2)
        XCTAssertTrue(cell(emulator, row: 0, col: 3).isContinuation)
        XCTAssertEqual(cell(emulator, row: 0, col: 4).width, 2)
        XCTAssertTrue(cell(emulator, row: 0, col: 5).isContinuation)
        XCTAssertEqual(emulator.cursorCol, 6)
    }

    func testCombiningMarksAndEmojiSequences() {
        var combining = TerminalEmulator(cols: 4, rows: 1)
        feed(&combining, "e\u{301}x")
        XCTAssertEqual(combining.cursorCol, 2)
        XCTAssertEqual(cell(combining, row: 0, col: 0).text.unicodeScalars.count, 2)
        XCTAssertEqual(cell(combining, row: 0, col: 1).text, "x")

        var family = TerminalEmulator(cols: 6, rows: 1)
        feed(&family, "👨‍👩‍👧!")
        XCTAssertEqual(cell(family, row: 0, col: 0).width, 2)
        XCTAssertEqual(cell(family, row: 0, col: 0).text.unicodeScalars.count, 5)
        XCTAssertTrue(cell(family, row: 0, col: 1).isContinuation)
        XCTAssertEqual(cell(family, row: 0, col: 2).text, "!")
        XCTAssertEqual(family.cursorCol, 3)

        var flag = TerminalEmulator(cols: 4, rows: 1)
        feed(&flag, "🇺🇸.")
        XCTAssertEqual(cell(flag, row: 0, col: 0).text.unicodeScalars.count, 2)
        XCTAssertEqual(cell(flag, row: 0, col: 0).width, 2)
        XCTAssertEqual(cell(flag, row: 0, col: 2).text, ".")
        XCTAssertEqual(flag.cursorCol, 3)
    }

    func testOverwritingHalfOfWideGlyphRepairsBothCells() {
        var emulator = TerminalEmulator(cols: 5, rows: 1)
        feed(&emulator, "中a")
        feed(&emulator, "\u{1b}[1;2Hx")
        XCTAssertEqual(activeRow(emulator, 0), " xa")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).text, " ")
        XCTAssertEqual(cell(emulator, row: 0, col: 1).text, "x")
        XCTAssertEqual(cell(emulator, row: 0, col: 2).text, "a")

        feed(&emulator, "\u{1b}[1;1H中\u{1b}[1;2Hz")
        XCTAssertEqual(activeRow(emulator, 0), " za")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).text, " ")
        XCTAssertEqual(cell(emulator, row: 0, col: 1).text, "z")
    }

    func testWideGlyphWrapsAtLastColumn() {
        var emulator = TerminalEmulator(cols: 4, rows: 2)
        feed(&emulator, "abc中")
        XCTAssertEqual(activeRow(emulator, 0), "abc")
        XCTAssertEqual(activeRow(emulator, 1), "中")
        XCTAssertEqual(emulator.cursorRow, 1)
        XCTAssertEqual(emulator.cursorCol, 2)
    }

    func testInvalidUTF8BecomesReplacementCharacters() {
        var emulator = TerminalEmulator(cols: 6, rows: 1)
        emulator.feed(Data([0xE2, 0x28, 0xA1]))
        XCTAssertEqual(activeRow(emulator, 0), "\u{FFFD}(\u{FFFD}")
        emulator.feed(Data([0xC0, 0xAF]))
        XCTAssertEqual(cell(emulator, row: 0, col: 3).text, "\u{FFFD}")
        XCTAssertEqual(cell(emulator, row: 0, col: 4).text, "\u{FFFD}")
    }

    // MARK: Escape, OSC and queries

    func testSplitEscapeSequences() {
        var emulator = TerminalEmulator(cols: 8, rows: 2)
        feed(&emulator, "\u{1b}")
        feed(&emulator, "[3")
        feed(&emulator, "1mX")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).text, "X")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).attributes.foreground, .indexed(1))
        feed(&emulator, "\u{1b}[2;4")
        feed(&emulator, "HY")
        XCTAssertEqual(activeRow(emulator, 1), "   Y")
    }

    func testOSCTitleWithBellAndStringTerminator() {
        var emulator = TerminalEmulator(cols: 8, rows: 2)
        feed(&emulator, "\u{1b}]0;My ")
        feed(&emulator, "Shell\u{07}")
        XCTAssertEqual(emulator.title, "My Shell")
        feed(&emulator, "\u{1b}]2;Second\u{1b}\\")
        XCTAssertEqual(emulator.title, "Second")
        feed(&emulator, "\u{1b}]1;Ignored\u{07}X")
        XCTAssertEqual(emulator.title, "Second")
        XCTAssertEqual(activeRow(emulator, 0), "X")
    }

    func testOSCStringTerminatorSplitAcrossChunks() {
        var emulator = TerminalEmulator(cols: 4, rows: 1)
        feed(&emulator, "\u{1b}]2;Split\u{1b}")
        feed(&emulator, "\\")
        XCTAssertEqual(emulator.title, "Split")
        XCTAssertEqual(activeRow(emulator, 0), "")
    }

    func testOSC7ReportsWorkingDirectory() {
        var emulator = TerminalEmulator(cols: 4, rows: 1)
        feed(&emulator, "\u{1b}]7;file://mac/tmp/my%20dir\u{1b}\\")
        XCTAssertEqual(emulator.workingDirectory, "/tmp/my dir")
        feed(&emulator, "\u{1b}]7;https://example.com/nope\u{07}")
        XCTAssertEqual(emulator.workingDirectory, "/tmp/my dir")
    }

    func testMalformedOSCDoesNotSwallowFollowingText() {
        var emulator = TerminalEmulator(cols: 8, rows: 2)
        feed(&emulator, "\u{1b}]0;unterminated")
        feed(&emulator, "\u{1b}[31mR")
        XCTAssertEqual(emulator.title, "")
        XCTAssertEqual(activeRow(emulator, 0), "R")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).attributes.foreground, .indexed(1))
    }

    func testDCSAndAPCStringsAreIgnored() {
        var emulator = TerminalEmulator(cols: 8, rows: 2)
        feed(&emulator, "A\u{1b}Pignored payload\u{1b}\\B\u{1b}_hidden\u{1b}\\C")
        XCTAssertEqual(activeRow(emulator, 0), "ABC")
    }

    func testPrivateModesCursorStyleAndReports() {
        var emulator = TerminalEmulator(cols: 10, rows: 3)
        feed(&emulator, "\u{1b}[?2004h\u{1b}[?1h")
        XCTAssertTrue(emulator.bracketedPasteMode)
        XCTAssertTrue(emulator.applicationCursorKeys)
        feed(&emulator, "\u{1b}[?2004l\u{1b}[?1l\u{1b}[?25l")
        XCTAssertFalse(emulator.bracketedPasteMode)
        XCTAssertFalse(emulator.applicationCursorKeys)
        XCTAssertFalse(emulator.cursorVisible)
        feed(&emulator, "\u{1b}[?25h\u{1b}[5 q")
        XCTAssertTrue(emulator.cursorVisible)
        XCTAssertEqual(emulator.cursorStyle, .bar(blink: true))
        feed(&emulator, "\u{1b}[2 q")
        XCTAssertEqual(emulator.cursorStyle, .block(blink: false))
        feed(&emulator, "\u{1b}[4 q")
        XCTAssertEqual(emulator.cursorStyle, .underline(blink: false))

        feed(&emulator, "ab\u{1b}[6n")
        XCTAssertEqual(response(&emulator), "\u{1b}[1;3R")
        XCTAssertEqual(response(&emulator), "")
        feed(&emulator, "\u{1b}[c")
        XCTAssertEqual(response(&emulator), "\u{1b}[?62;c")
    }

    func testCharsetLineDrawingAndBell() {
        var emulator = TerminalEmulator(cols: 8, rows: 2)
        feed(&emulator, "\u{1b}(0lqk\u{1b}(B\u{07}")
        XCTAssertEqual(activeRow(emulator, 0), "┌─┐")
        XCTAssertEqual(emulator.bellCount, 1)
        feed(&emulator, "\u{1b})0\u{0e}q\u{0f}q")
        XCTAssertEqual(activeRow(emulator, 0), "┌─┐─q")
    }

    func testSoftResetAndFullReset() {
        var emulator = TerminalEmulator(cols: 6, rows: 3)
        feed(&emulator, "\u{1b}[31;44mabc\r\n\u{1b}[2;2H")
        feed(&emulator, "\u{1b}[!p")
        XCTAssertEqual(emulator.cursorRow, 0)
        XCTAssertEqual(emulator.cursorCol, 0)
        XCTAssertEqual(activeRow(emulator, 0), "abc")
        feed(&emulator, "Z")
        XCTAssertEqual(cell(emulator, row: 0, col: 0).attributes, .default)
        XCTAssertEqual(activeRow(emulator, 0), "Zbc")

        feed(&emulator, "\u{1b}[?1049h\u{1b}[31m\u{1b}c")
        XCTAssertFalse(emulator.usingAlternate)
        XCTAssertEqual(emulator.screenText(), "")
        XCTAssertEqual(emulator.scrollbackCount, 0)
        XCTAssertEqual(emulator.cursorRow, 0)
        XCTAssertEqual(emulator.cursorCol, 0)
        XCTAssertEqual(emulator.cursorStyle, .block(blink: true))
    }

    func testHugeParametersAreClamped() {
        var emulator = TerminalEmulator(cols: 8, rows: 4)
        feed(&emulator, "\u{1b}[2;4r\u{1b}[?6h")
        feed(&emulator, "\u{1b}[9223372036854775807;9223372036854775807H")
        XCTAssertEqual(emulator.cursorRow, 3)
        XCTAssertEqual(emulator.cursorCol, 7)
        feed(&emulator, "\u{1b}[9223372036854775807C\u{1b}[9223372036854775807B")
        XCTAssertEqual(emulator.cursorRow, 3)
        XCTAssertEqual(emulator.cursorCol, 7)
        feed(&emulator, "\u{1b}[9223372036854775807X\u{1b}[9223372036854775807@")
        feed(&emulator, "\u{1b}[9223372036854775807P\u{1b}[9223372036854775807b")
        feed(&emulator, "\u{1b}[9223372036854775807S\u{1b}[9223372036854775807T")
        XCTAssertEqual(emulator.rows, 4)
        XCTAssertEqual(emulator.cols, 8)
    }

    func testScrollUpAndDownCommands() {
        var emulator = TerminalEmulator(cols: 4, rows: 3)
        feed(&emulator, "a\r\nb\r\nc")
        feed(&emulator, "\u{1b}[1;1H\u{1b}[1S")
        XCTAssertEqual(emulator.scrollbackCount, 1)
        XCTAssertEqual(emulator.displayLine(at: 0).string(), "a")
        XCTAssertEqual(activeRow(emulator, 0), "b")
        XCTAssertEqual(activeRow(emulator, 1), "c")
        XCTAssertEqual(activeRow(emulator, 2), "")
        feed(&emulator, "\u{1b}[1T")
        XCTAssertEqual(activeRow(emulator, 0), "")
        XCTAssertEqual(activeRow(emulator, 1), "b")
        XCTAssertEqual(activeRow(emulator, 2), "c")
    }
}
