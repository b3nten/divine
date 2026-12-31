import SwiftUI

// SwiftUI rendering for the blocks produced by MarkdownParser. Inline spans
// are styled through AttributedString's Markdown parser.

enum ChatInlineMarkdown {
    static func attributed(
        _ text: String,
        font: Font,
        codeFont: Font,
        foreground: Color = .primary,
        accent: Color = .accentColor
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
                result[range].backgroundColor = Color.primary.opacity(0.08)
            }
            if run.link != nil {
                result[range].foregroundColor = accent
                result[range].underlineStyle = .single
            }
        }
        return result
    }
}

struct MarkdownView: View {
    let text: String
    var baseFont: Font = .system(.body, design: .rounded)

    var body: some View {
        let blocks = MarkdownParser.parse(text)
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
    var baseFont: Font = .system(.body, design: .rounded)

    private var codeFont: Font { .system(.callout, design: .monospaced) }

    var body: some View {
        switch block {
        case .paragraph(let text):
            Text(ChatInlineMarkdown.attributed(text, font: baseFont, codeFont: codeFont))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)

        case .heading(let level, let text):
            Text(ChatInlineMarkdown.attributed(text, font: headingFont(level), codeFont: codeFont))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, level <= 2 ? 3 : 1)

        case .code(let language, let code):
            MarkdownCodeBlock(language: language, code: code)

        case .quote(let text):
            HStack(alignment: .top, spacing: 10) {
                RoundedRectangle(cornerRadius: 2, style: .continuous)
                    .fill(Color.accentColor.opacity(0.55))
                    .frame(width: 3)
                Text(
                    ChatInlineMarkdown.attributed(
                        text, font: baseFont, codeFont: codeFont, foreground: .secondary)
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
                        Text(item.ordered ? "\(item.number ?? 1)." : "•")
                            .font(.system(.body, design: .rounded).weight(.semibold))
                            .foregroundStyle(.secondary)
                            .frame(minWidth: item.ordered ? 22 : 10, alignment: .trailing)
                        Text(ChatInlineMarkdown.attributed(item.text, font: baseFont, codeFont: codeFont))
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.leading, CGFloat(item.indent) * 14)
                }
            }

        case .table(let headers, let rows):
            MarkdownTableView(headers: headers, rows: rows, baseFont: baseFont)

        case .rule:
            Divider().padding(.vertical, 2)
        }
    }

    private func headingFont(_ level: Int) -> Font {
        switch level {
        case 1: return .system(.title2, design: .rounded).weight(.bold)
        case 2: return .system(.title3, design: .rounded).weight(.bold)
        case 3: return .system(.headline, design: .rounded).weight(.semibold)
        default: return .system(.body, design: .rounded).weight(.semibold)
        }
    }
}

struct MarkdownCodeBlock: View {
    let language: String?
    let code: String
    @State private var copied = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text((language ?? "code").uppercased())
                    .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                    .tracking(0.8)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer(minLength: 8)
                Button {
                    ChatPasteboard.copy(code)
                    copied = true
                    Task {
                        try? await Task.sleep(nanoseconds: 1_600_000_000)
                        copied = false
                    }
                } label: {
                    Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 11.5, weight: .semibold, design: .rounded))
                }
                .buttonStyle(.plain)
                .foregroundStyle(copied ? Color.green : Color.secondary)
            }
            .padding(.horizontal, 12)
            .padding(.top, 8)
            .padding(.bottom, 6)

            ScrollView(.horizontal, showsIndicators: false) {
                Text(code)
                    .font(.system(size: 13, weight: .regular, design: .monospaced))
                    .foregroundStyle(.primary)
                    .textSelection(.enabled)
                    .padding(.horizontal, 12)
                    .padding(.bottom, 10)
                    .fixedSize(horizontal: true, vertical: false)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(Color.primary.opacity(colorScheme == .dark ? 0.10 : 0.05))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.75)
        )
    }
}

struct MarkdownTableView: View {
    let headers: [String]
    let rows: [[String]]
    var baseFont: Font

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 6) {
                GridRow {
                    ForEach(Array(headers.enumerated()), id: \.offset) { _, cell in
                        cellText(cell, header: true)
                    }
                }
                Divider().gridCellUnsizedAxes(.horizontal)
                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    GridRow {
                        ForEach(0..<max(headers.count, row.count), id: \.self) { column in
                            cellText(column < row.count ? row[column] : "", header: false)
                        }
                    }
                }
            }
            .padding(12)
        }
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(Color.primary.opacity(0.045))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.75)
        )
    }

    private func cellText(_ text: String, header: Bool) -> some View {
        let font: Font = header
            ? .system(.subheadline, design: .rounded).weight(.semibold)
            : .system(.subheadline, design: .rounded)
        return Text(
            ChatInlineMarkdown.attributed(
                text, font: font, codeFont: .system(.footnote, design: .monospaced))
        )
        .fixedSize(horizontal: false, vertical: true)
        .textSelection(.enabled)
    }
}
