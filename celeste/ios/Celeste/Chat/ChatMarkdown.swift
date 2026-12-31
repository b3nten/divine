import Foundation

// A small, forgiving Markdown block parser for assistant messages.
//
// Models write GitHub-flavoured Markdown: headings, fenced code, lists,
// quotes, tables and rules. Parsing blocks here (pure Foundation) keeps the
// SwiftUI renderer simple and lets the parser be unit-tested. Inline styling
// (bold, italic, code spans, links) is applied by the view with
// AttributedString(markdown:).

struct MarkdownListItem: Equatable {
    var indent: Int
    var ordered: Bool
    var number: Int?
    var text: String
}

enum MarkdownBlock: Equatable {
    case paragraph(String)
    case heading(level: Int, text: String)
    case code(language: String?, code: String)
    case quote(String)
    case list([MarkdownListItem])
    case table(headers: [String], rows: [[String]])
    case rule
}

enum MarkdownParser {
    static func parse(_ source: String) -> [MarkdownBlock] {
        let normalized = source
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
        let lines = normalized.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        var blocks: [MarkdownBlock] = []
        var index = 0

        while index < lines.count {
            let line = lines[index]
            let trimmed = line.trimmingCharacters(in: .whitespaces)

            if trimmed.isEmpty {
                index += 1
                continue
            }

            if let fence = fenceOpening(line) {
                var code: [String] = []
                index += 1
                while index < lines.count {
                    if isFenceClosing(lines[index], fence: fence) {
                        index += 1
                        break
                    }
                    code.append(lines[index])
                    index += 1
                }
                blocks.append(.code(language: fence.language, code: code.joined(separator: "\n")))
                continue
            }

            if let heading = headingOpening(trimmed) {
                blocks.append(.heading(level: heading.level, text: heading.text))
                index += 1
                continue
            }

            if isRule(trimmed) {
                blocks.append(.rule)
                index += 1
                continue
            }

            if trimmed.hasPrefix(">") {
                var quoted: [String] = []
                while index < lines.count {
                    let candidate = lines[index].trimmingCharacters(in: .whitespaces)
                    guard candidate.hasPrefix(">") else { break }
                    var content = String(candidate.dropFirst())
                    if content.hasPrefix(" ") { content.removeFirst() }
                    quoted.append(content)
                    index += 1
                }
                blocks.append(.quote(quoted.joined(separator: "\n")))
                continue
            }

            if index + 1 < lines.count,
               line.contains("|"),
               isTableDelimiter(lines[index + 1]) {
                let headers = tableCells(line)
                var rows: [[String]] = []
                index += 2
                while index < lines.count {
                    let candidate = lines[index]
                    let candidateTrimmed = candidate.trimmingCharacters(in: .whitespaces)
                    if candidateTrimmed.isEmpty || !candidate.contains("|") { break }
                    if fenceOpening(candidate) != nil || headingOpening(candidateTrimmed) != nil { break }
                    rows.append(tableCells(candidate))
                    index += 1
                }
                blocks.append(.table(headers: headers, rows: rows))
                continue
            }

            if listMarker(line) != nil {
                var items: [MarkdownListItem] = []
                while index < lines.count {
                    let candidate = lines[index]
                    let candidateTrimmed = candidate.trimmingCharacters(in: .whitespaces)
                    if candidateTrimmed.isEmpty { break }
                    if let marker = listMarker(candidate) {
                        items.append(
                            MarkdownListItem(
                                indent: marker.indent,
                                ordered: marker.ordered,
                                number: marker.number,
                                text: marker.text))
                        index += 1
                        continue
                    }
                    // Indented continuation of the previous item.
                    let indent = leadingSpaces(candidate)
                    if indent >= 2, !items.isEmpty,
                       fenceOpening(candidate) == nil,
                       headingOpening(candidateTrimmed) == nil,
                       !candidateTrimmed.hasPrefix(">") {
                        let previous = items.removeLast()
                        let joined = previous.text.isEmpty
                            ? candidateTrimmed
                            : previous.text + " " + candidateTrimmed
                        items.append(
                            MarkdownListItem(
                                indent: previous.indent,
                                ordered: previous.ordered,
                                number: previous.number,
                                text: joined))
                        index += 1
                        continue
                    }
                    break
                }
                blocks.append(.list(items))
                continue
            }

            // Paragraph: gather until a blank line or the start of another block.
            var paragraph: [String] = []
            while index < lines.count {
                let candidate = lines[index]
                let candidateTrimmed = candidate.trimmingCharacters(in: .whitespaces)
                if candidateTrimmed.isEmpty { break }
                if !paragraph.isEmpty && startsBlock(lines, at: index) { break }
                let hardBreak = candidate.hasSuffix("  ") || candidateTrimmed.hasSuffix("\\")
                var text = candidateTrimmed
                if text.hasSuffix("\\") { text.removeLast() }
                paragraph.append(hardBreak ? text + "\n" : text)
                index += 1
            }
            let joined = paragraph.joined(separator: " ")
                .replacingOccurrences(of: " \n ", with: "\n")
                .replacingOccurrences(of: " \n", with: "\n")
                .replacingOccurrences(of: "\n ", with: "\n")
            blocks.append(.paragraph(joined.trimmingCharacters(in: .whitespacesAndNewlines)))
        }

        return blocks
    }

    // MARK: Block detection

    private struct Fence {
        var character: Character
        var length: Int
        var language: String?
    }

    private static func fenceOpening(_ line: String) -> Fence? {
        let indent = leadingSpaces(line)
        guard indent <= 3 else { return nil }
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        guard let first = trimmed.first, first == "`" || first == "~" else { return nil }
        let count = trimmed.prefix(while: { $0 == first }).count
        guard count >= 3 else { return nil }
        let info = trimmed.dropFirst(count).trimmingCharacters(in: .whitespaces)
        // A backtick info string may not itself contain backticks.
        if first == "`" && info.contains("`") { return nil }
        let language = info.split(whereSeparator: { $0 == " " || $0 == "\t" }).first.map(String.init)
        return Fence(character: first, length: count, language: (language?.isEmpty ?? true) ? nil : language)
    }

    private static func isFenceClosing(_ line: String, fence: Fence) -> Bool {
        let indent = leadingSpaces(line)
        guard indent <= 3 else { return false }
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty, trimmed.allSatisfy({ $0 == fence.character }) else { return false }
        return trimmed.count >= fence.length
    }

    private static func headingOpening(_ trimmed: String) -> (level: Int, text: String)? {
        guard trimmed.hasPrefix("#") else { return nil }
        let level = trimmed.prefix(while: { $0 == "#" }).count
        guard (1...6).contains(level) else { return nil }
        let rest = trimmed.dropFirst(level)
        guard rest.isEmpty || rest.first == " " || rest.first == "\t" else { return nil }
        var text = rest.trimmingCharacters(in: .whitespaces)
        // Optional closing sequence: "## Title ##".
        if let range = text.range(of: #"\s+#+\s*$"#, options: .regularExpression) {
            text.removeSubrange(range)
        }
        return (level, text)
    }

    private static func isRule(_ trimmed: String) -> Bool {
        let compact = trimmed.filter { $0 != " " && $0 != "\t" }
        guard compact.count >= 3, let first = compact.first else { return false }
        guard first == "-" || first == "*" || first == "_" else { return false }
        return compact.allSatisfy { $0 == first }
    }

    private static func isTableDelimiter(_ line: String) -> Bool {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        guard trimmed.contains("-"), trimmed.contains("|") else { return false }
        let cells = tableCells(trimmed)
        guard !cells.isEmpty else { return false }
        return cells.allSatisfy { cell in
            var body = cell.trimmingCharacters(in: .whitespaces)
            if body.hasPrefix(":") { body.removeFirst() }
            if body.hasSuffix(":") { body.removeLast() }
            return body.count >= 1 && body.allSatisfy { $0 == "-" }
        }
    }

    private static func tableCells(_ line: String) -> [String] {
        var cells: [String] = []
        var current = ""
        var escaped = false
        for character in line.trimmingCharacters(in: .whitespaces) {
            if escaped {
                current.append(character)
                escaped = false
            } else if character == "\\" {
                escaped = true
            } else if character == "|" {
                cells.append(current)
                current = ""
            } else {
                current.append(character)
            }
        }
        if escaped { current.append("\\") }
        cells.append(current)
        if let first = cells.first, first.trimmingCharacters(in: .whitespaces).isEmpty {
            cells.removeFirst()
        }
        if let last = cells.last, last.trimmingCharacters(in: .whitespaces).isEmpty {
            cells.removeLast()
        }
        return cells.map { $0.trimmingCharacters(in: .whitespaces) }
    }

    private struct ListMarker {
        var indent: Int
        var ordered: Bool
        var number: Int?
        var text: String
    }

    private static func listMarker(_ line: String) -> ListMarker? {
        let leading = line.prefix(while: { $0 == " " || $0 == "\t" })
        let spaces = leading.reduce(0) { $0 + ($1 == "\t" ? 4 : 1) }
        let rest = line.dropFirst(leading.count)
        guard let first = rest.first else { return nil }
        var markerLength = 0
        var ordered = false
        var number: Int?
        if first == "-" || first == "*" || first == "+" {
            markerLength = 1
        } else if first.isNumber {
            let digits = rest.prefix(while: { $0.isNumber })
            let after = rest.dropFirst(digits.count)
            guard let delimiter = after.first, delimiter == "." || delimiter == ")" else { return nil }
            guard let value = Int(digits), digits.count <= 9 else { return nil }
            ordered = true
            number = value
            markerLength = digits.count + 1
        } else {
            return nil
        }
        let afterMarker = rest.dropFirst(markerLength)
        guard let separator = afterMarker.first, separator == " " || separator == "\t" else { return nil }
        let text = afterMarker.trimmingCharacters(in: .whitespaces)
        // Indent levels in twos, capped so deep nesting still fits.
        return ListMarker(indent: min(spaces / 2, 6), ordered: ordered, number: number, text: text)
    }

    private static func startsBlock(_ lines: [String], at index: Int) -> Bool {
        let line = lines[index]
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty { return true }
        if fenceOpening(line) != nil { return true }
        if headingOpening(trimmed) != nil { return true }
        if isRule(trimmed) { return true }
        if trimmed.hasPrefix(">") { return true }
        if listMarker(line) != nil { return true }
        if index + 1 < lines.count, line.contains("|"), isTableDelimiter(lines[index + 1]) { return true }
        return false
    }

    private static func leadingSpaces(_ line: String) -> Int {
        var count = 0
        for character in line {
            if character == " " {
                count += 1
            } else if character == "\t" {
                count += 4
            } else {
                break
            }
        }
        return count
    }
}
