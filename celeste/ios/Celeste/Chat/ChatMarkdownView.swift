import SwiftUI

// SwiftUI rendering for the blocks produced by MarkdownParser. Inline spans
// are styled through AttributedString's Markdown parser and every block wears
// retro pixel angelcore typography (monospaced display/mono, never `.rounded`).

enum ChatInlineMarkdown {
    private final class Box<T>: NSObject {
        let value: T
        init(_ value: T) { self.value = value }
    }

    private nonisolated(unsafe) static let blocksCache: NSCache<NSString, Box<[MarkdownBlock]>> = {
        let cache = NSCache<NSString, Box<[MarkdownBlock]>>()
        cache.countLimit = 256
        return cache
    }()

    private nonisolated(unsafe) static let inlineCache: NSCache<NSString, Box<AttributedString>> = {
        let cache = NSCache<NSString, Box<AttributedString>>()
        cache.countLimit = 512
        return cache
    }()

    static func parsedBlocks(_ text: String) -> [MarkdownBlock] {
        let key = text as NSString
        if let hit = blocksCache.object(forKey: key) {
            return hit.value
        }
        let blocks = MarkdownParser.parse(text)
        blocksCache.setObject(Box(blocks), forKey: key)
        return blocks
    }

    /// Pre-warms parsed Markdown blocks and inline `AttributedString` runs off
    /// the main actor before a snapshot renders on screen.
    static func prewarm(segments: [TranscriptSegment], isDark: Bool) {
        let scheme: ColorScheme = isDark ? .dark : .light
        let schemeTag = isDark ? "d" : "l"
        let bodyFont = AngelFont.body(.body)
        let codeFont = AngelFont.mono(size: 13.5)
        let pearl = AngelPalette.pearl(scheme)
        let lavender = AngelPalette.lavender(scheme)
        let muted = AngelPalette.muted(scheme)

        func warmText(_ raw: String) {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return }
            for block in parsedBlocks(trimmed) {
                switch block {
                case .paragraph(let text):
                    _ = attributed(
                        text,
                        font: bodyFont,
                        codeFont: codeFont,
                        cacheTag: "p|\(schemeTag)|body"
                    )
                case .heading(let level, let text):
                    _ = attributed(
                        text,
                        font: MarkdownBlockView.headingFont(level),
                        codeFont: codeFont,
                        foreground: pearl,
                        accent: lavender,
                        cacheTag: "h\(level)|\(schemeTag)"
                    )
                case .quote(let text):
                    _ = attributed(
                        text,
                        font: bodyFont,
                        codeFont: codeFont,
                        foreground: muted,
                        accent: lavender,
                        cacheTag: "q|\(schemeTag)|body"
                    )
                case .list(let items):
                    for item in items {
                        _ = attributed(
                            item.text,
                            font: bodyFont,
                            codeFont: codeFont,
                            cacheTag: "li|\(schemeTag)|body"
                        )
                    }
                case .code, .table, .rule:
                    break
                }
            }
        }

        for segment in segments {
            switch segment {
            case .single(.assistantText(let item)):
                warmText(item.text)
            case .single(.notice(let item)):
                warmText(item.notice.body)
            default:
                break
            }
        }
    }

    static func attributed(
        _ text: String,
        font: Font,
        codeFont: Font,
        foreground: Color = .primary,
        accent: Color = .accentColor,
        cacheTag: String? = nil
    ) -> AttributedString {
        if let cacheTag {
            let key = "\(cacheTag)\u{1F}\(text)" as NSString
            if let hit = inlineCache.object(forKey: key) {
                return hit.value
            }
            let built = buildAttributed(
                text,
                font: font,
                codeFont: codeFont,
                foreground: foreground,
                accent: accent
            )
            inlineCache.setObject(Box(built), forKey: key)
            return built
        }
        return buildAttributed(
            text,
            font: font,
            codeFont: codeFont,
            foreground: foreground,
            accent: accent
        )
    }

    private static func buildAttributed(
        _ text: String,
        font: Font,
        codeFont: Font,
        foreground: Color,
        accent: Color
    ) -> AttributedString {
        var result: AttributedString
        if let parsed = try? AttributedString(
            markdown: text,
            options: .init(
                interpretedSyntax: .inlineOnlyPreservingWhitespace,
                failurePolicy: .returnPartiallyParsedIfPossible)
        ) {
            result = parsed
        } else {
            result = AttributedString(text)
        }
        result.font = font
        result.foregroundColor = foreground
        for run in result.runs {
            let range = run.range
            if let intent = run.inlinePresentationIntent, intent.contains(.code) {
                result[range].font = codeFont
                result[range].backgroundColor = accent.opacity(0.13)
            }
            if run.link != nil {
                result[range].foregroundColor = accent
                result[range].underlineStyle = .single
            }
        }
        return result
    }
}

struct MarkdownView: View, Equatable {
    let text: String
    var baseFont: Font = AngelFont.body(.body)

    static func == (lhs: MarkdownView, rhs: MarkdownView) -> Bool {
        lhs.text == rhs.text && lhs.baseFont == rhs.baseFont
    }

    var body: some View {
        let blocks = ChatInlineMarkdown.parsedBlocks(text)
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                MarkdownBlockView(block: block, baseFont: baseFont)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct MarkdownBlockView: View {
    let block: MarkdownBlock
    var baseFont: Font = AngelFont.body(.body)
    @Environment(\.colorScheme) private var scheme

    private var codeFont: Font { AngelFont.mono(size: 13.5) }
    private var schemeTag: String { scheme == .dark ? "d" : "l" }
    private var fontTag: String { baseFont == AngelFont.body(.body) ? "body" : "alt" }

    var body: some View {
        switch block {
        case .paragraph(let text):
            Text(ChatInlineMarkdown.attributed(
                text,
                font: baseFont,
                codeFont: codeFont,
                cacheTag: "p|\(schemeTag)|\(fontTag)"
            ))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)

        case .heading(let level, let text):
            Text(
                ChatInlineMarkdown.attributed(
                    text,
                    font: Self.headingFont(level),
                    codeFont: codeFont,
                    foreground: AngelPalette.pearl(scheme),
                    accent: AngelPalette.lavender(scheme),
                    cacheTag: "h\(level)|\(schemeTag)"
                )
            )
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.top, level <= 2 ? 3 : 1)

        case .code(let language, let code):
            MarkdownCodeBlock(language: language, code: code)

        case .quote(let text):
            HStack(alignment: .top, spacing: 8) {
                Rectangle()
                    .fill(AngelPalette.lavender(scheme).opacity(0.75))
                    .frame(width: 3)
                Text(
                    ChatInlineMarkdown.attributed(
                        text,
                        font: baseFont,
                        codeFont: codeFont,
                        foreground: AngelPalette.muted(scheme),
                        accent: AngelPalette.lavender(scheme),
                        cacheTag: "q|\(schemeTag)|\(fontTag)"
                    )
                )
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.vertical, 2)
            .fixedSize(horizontal: false, vertical: true)

        case .list(let items):
            VStack(alignment: .leading, spacing: 5) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(item.ordered ? "\(item.number ?? 1)." : "▸")
                            .font(AngelFont.mono(size: 12.5, weight: .bold))
                            .foregroundStyle(AngelPalette.lavender(scheme))
                            .frame(minWidth: item.ordered ? 22 : 10, alignment: .trailing)
                        Text(ChatInlineMarkdown.attributed(
                            item.text,
                            font: baseFont,
                            codeFont: codeFont,
                            cacheTag: "li|\(schemeTag)|\(fontTag)"
                        ))
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.leading, CGFloat(item.indent) * 14)
                }
            }

        case .table(let headers, let rows):
            MarkdownTableView(headers: headers, rows: rows, baseFont: baseFont)

        case .rule:
            Rectangle()
                .fill(AngelPalette.border(scheme).opacity(0.7))
                .frame(height: 1)
                .padding(.vertical, 3)
        }
    }

    static func headingFont(_ level: Int) -> Font {
        switch level {
        case 1: return AngelFont.display(size: 20, weight: .bold)
        case 2: return AngelFont.display(size: 17.5, weight: .bold)
        case 3: return AngelFont.display(size: 15.5, weight: .semibold)
        default: return AngelFont.display(size: 14.5, weight: .semibold)
        }
    }
}

struct MarkdownCodeBlock: View {
    let language: String?
    let code: String
    @State private var copied = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            topBar
            ScrollView(.horizontal, showsIndicators: false) {
                Text(code)
                    .font(AngelFont.mono(size: 12.5))
                    .foregroundStyle(AngelPalette.pearl(scheme).opacity(0.94))
                    .textSelection(.enabled)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 9)
                    .fixedSize(horizontal: true, vertical: false)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .circular))
        .pixelPanel(
            fill: AngelPalette.recessed(scheme),
            border: AngelPalette.border(scheme),
            corner: 4,
            shadowOffset: 1)
    }

    private var topBar: some View {
        HStack(spacing: 6) {
            PixelTag(
                text: (language ?? "code").uppercased(),
                glyph: .terminal,
                tint: AngelPalette.lavender(scheme))
            Spacer(minLength: 8)
            Button {
                AngelHaptics.tap()
                ChatPasteboard.copy(code)
                copied = true
                Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 1_600_000_000)
                    copied = false
                }
            } label: {
                HStack(spacing: 4) {
                    PixelIcon(
                        glyph: copied ? .check : .copy,
                        size: 9,
                        color: copied ? AngelPalette.mint(scheme) : AngelPalette.lavender(scheme))
                    Text(copied ? "COPIED" : "COPY")
                        .font(AngelFont.tag(9))
                        .tracking(0.5)
                        .foregroundStyle(copied ? AngelPalette.mint(scheme) : AngelPalette.lavender(scheme))
                }
                .padding(.horizontal, 6)
                .padding(.vertical, 3)
                .background(
                    RoundedRectangle(cornerRadius: 2, style: .circular)
                        .fill(AngelPalette.surface(scheme))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 2, style: .circular)
                        .strokeBorder(AngelPalette.border(scheme), lineWidth: 1)
                )
            }
            .buttonStyle(ChatPixelPressButtonStyle())
            .accessibilityLabel(copied ? "Copied" : "Copy code")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(AngelPalette.surface(scheme))
        .overlay(alignment: .bottom) {
            Rectangle()
                .fill(AngelPalette.border(scheme).opacity(0.75))
                .frame(height: 1)
        }
    }
}

struct MarkdownTableView: View {
    let headers: [String]
    let rows: [[String]]
    var baseFont: Font
    @Environment(\.colorScheme) private var scheme

    private var columnCount: Int {
        max(headers.count, rows.map(\.count).max() ?? 0)
    }

    private func columnWidth(_ column: Int) -> CGFloat {
        var longest = 0
        if column < headers.count { longest = max(longest, headers[column].count) }
        for row in rows where column < row.count {
            longest = max(longest, row[column].count)
        }
        return min(240, max(52, CGFloat(longest) * 7.8 + 18))
    }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 0) {
                rowView(headers, header: true)
                Rectangle()
                    .fill(AngelPalette.border(scheme).opacity(0.75))
                    .frame(height: 1)
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    rowView(row, header: false)
                    if index < rows.count - 1 {
                        Rectangle()
                            .fill(AngelPalette.border(scheme).opacity(0.45))
                            .frame(height: 1)
                    }
                }
            }
            .background(AngelPalette.surface(scheme).opacity(scheme == .dark ? 0.72 : 0.9))
            .clipShape(RoundedRectangle(cornerRadius: 4, style: .circular))
            .overlay(
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .strokeBorder(AngelPalette.border(scheme), lineWidth: 1)
            )
        }
    }

    private func rowView(_ cells: [String], header: Bool) -> some View {
        HStack(alignment: .top, spacing: 0) {
            ForEach(0..<columnCount, id: \.self) { column in
                cellText(column < cells.count ? cells[column] : "", header: header)
                    .frame(width: columnWidth(column), alignment: .leading)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .background(header ? AngelPalette.recessed(scheme) : Color.clear)
                if column < columnCount - 1 {
                    Rectangle()
                        .fill(AngelPalette.border(scheme).opacity(0.55))
                        .frame(width: 1)
                }
            }
        }
    }

    private func cellText(_ text: String, header: Bool) -> some View {
        let font: Font = header ? AngelFont.mono(size: 11, weight: .bold) : AngelFont.body(.footnote)
        return Text(
            ChatInlineMarkdown.attributed(
                text,
                font: font,
                codeFont: AngelFont.mono(size: 11),
                foreground: header ? AngelPalette.lavender(scheme) : AngelPalette.pearl(scheme),
                accent: AngelPalette.lavender(scheme))
        )
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
    }
}
