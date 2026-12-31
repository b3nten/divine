#if canImport(UIKit)
import SwiftUI
import UIKit

/// A plain-text code editor backed by `UITextView` so smart quotes, smart
/// dashes, spell checking and auto-capitalisation stay off. Text is bound
/// directly; external changes (reload, revert) replace the contents and clamp
/// the selection. Syntax colouring only touches text attributes, never the
/// text or selection, and pauses while an IME composition is active.
struct CodeEditor: UIViewRepresentable {
    @Binding var text: String
    var isEditable: Bool
    var fileName: String = ""

    func makeUIView(context: Context) -> CodeTextView {
        let view = CodeTextView()
        view.delegate = context.coordinator
        let base = UIFont.monospacedSystemFont(ofSize: 14, weight: .regular)
        view.font = UIFontMetrics(forTextStyle: .callout).scaledFont(for: base)
        view.adjustsFontForContentSizeCategory = true
        view.backgroundColor = .clear
        view.textColor = .label
        view.autocorrectionType = .no
        view.autocapitalizationType = .none
        view.spellCheckingType = .no
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.keyboardDismissMode = .interactive
        view.alwaysBounceVertical = true
        view.textContainerInset = UIEdgeInsets(top: 14, left: 12, bottom: 32, right: 12)
        view.textContainer.lineFragmentPadding = 0
        view.layoutManager.allowsNonContiguousLayout = true
        view.isEditable = isEditable
        view.text = text
        context.coordinator.attach(to: view)
        view.inputAccessoryView = context.coordinator.makeAccessoryView()
        context.coordinator.textReplaced()
        return view
    }

    func updateUIView(_ view: CodeTextView, context: Context) {
        context.coordinator.parent = self
        if view.text != text {
            let selection = view.selectedRange
            view.text = text
            let length = (text as NSString).length
            let location = min(selection.location, length)
            view.selectedRange = NSRange(
                location: location,
                length: min(selection.length, length - location)
            )
            context.coordinator.textReplaced()
        }
        if view.isEditable != isEditable {
            view.isEditable = isEditable
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    /// `UITextView` subclass that reports when scrolling or resizing exposes
    /// new lines.
    final class CodeTextView: UITextView {
        var onVisibleRangeChange: (() -> Void)?
        private var lastBounds = CGRect.null

        override func layoutSubviews() {
            super.layoutSubviews()
            guard bounds.width > 0, bounds.height > 0, bounds != lastBounds else { return }
            lastBounds = bounds
            onVisibleRangeChange?()
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: CodeEditor
        private weak var textView: CodeTextView?
        private let highlighter: SyntaxHighlighter?
        private var pendingHighlight: DispatchWorkItem?
        private var textVersion = 0
        private var highlightedRange = NSRange(location: NSNotFound, length: 0)
        private var highlightedVersion = -1

        init(_ parent: CodeEditor) {
            self.parent = parent
            self.highlighter = SyntaxHighlighter(fileName: parent.fileName)
            super.init()
        }

        func attach(to view: CodeTextView) {
            textView = view
            view.onVisibleRangeChange = { [weak self] in
                self?.highlightSoon()
            }
        }

        func textViewDidChange(_ textView: UITextView) {
            if parent.text != textView.text {
                parent.text = textView.text
            }
            textVersion += 1
            highlightSoon()
        }

        /// Called when the bound text was replaced from outside the editor.
        func textReplaced() {
            textVersion += 1
            highlightedRange = NSRange(location: NSNotFound, length: 0)
            highlightedVersion = -1
            highlightSoon(immediate: true)
        }

        private func highlightSoon(immediate: Bool = false) {
            pendingHighlight?.cancel()
            let work = DispatchWorkItem { [weak self] in
                self?.highlightNow()
            }
            pendingHighlight = work
            DispatchQueue.main.asyncAfter(deadline: .now() + (immediate ? 0 : 0.08), execute: work)
        }

        private func highlightNow() {
            guard let textView, let highlighter else { return }
            // Never touch attributes while the input method is composing.
            guard textView.markedTextRange == nil else { return }
            let string = textView.text as NSString
            let length = string.length
            guard length > 0 else {
                highlightedRange = NSRange(location: NSNotFound, length: 0)
                highlightedVersion = textVersion
                return
            }
            let range = highlightRange(in: textView, string: string)
            guard range.length > 0 else { return }
            guard range != highlightedRange || highlightedVersion != textVersion else { return }
            highlighter.apply(to: textView.textStorage, range: range)
            highlightedRange = range
            highlightedVersion = textVersion
            if textView.markedTextRange == nil {
                var attributes = textView.typingAttributes
                attributes[.foregroundColor] = UIColor.label
                textView.typingAttributes = attributes
            }
        }

        /// Small documents are scanned whole so multi-line tokens stay
        /// accurate; larger ones scan the visible lines plus a small margin.
        private func highlightRange(in textView: UITextView, string: NSString) -> NSRange {
            let length = string.length
            if length <= SyntaxHighlighter.fullScanLimit {
                return NSRange(location: 0, length: length)
            }
            guard textView.bounds.width > 0, textView.bounds.height > 0 else {
                return NSRange(location: 0, length: min(length, SyntaxHighlighter.fullScanLimit))
            }
            let glyphs = textView.layoutManager.glyphRange(
                forBoundingRect: textView.bounds,
                in: textView.textContainer
            )
            let visible = textView.layoutManager.characterRange(
                forGlyphRange: glyphs,
                actualGlyphRange: nil
            )
            guard visible.length > 0 else {
                return NSRange(location: 0, length: min(length, SyntaxHighlighter.fullScanLimit))
            }
            let lineRange = string.lineRange(for: visible)
            if lineRange.length <= SyntaxHighlighter.fullScanLimit {
                let start = max(0, lineRange.location - 1024)
                let end = min(length, NSMaxRange(lineRange) + 1024)
                return NSRange(location: start, length: end - start)
            }
            let start = max(0, visible.location - 1024)
            let end = min(length, NSMaxRange(visible) + 1024)
            return NSRange(location: start, length: end - start)
        }

        // MARK: - Accessory keys

        func makeAccessoryView() -> UIView {
            let inputView = UIInputView(
                frame: CGRect(x: 0, y: 0, width: 320, height: 46),
                inputViewStyle: .keyboard
            )
            let scroll = UIScrollView()
            scroll.translatesAutoresizingMaskIntoConstraints = false
            scroll.showsHorizontalScrollIndicator = false
            scroll.alwaysBounceHorizontal = true
            let stack = UIStackView()
            stack.axis = .horizontal
            stack.spacing = 6
            stack.translatesAutoresizingMaskIntoConstraints = false
            for key in Self.accessoryKeys {
                stack.addArrangedSubview(accessoryButton(title: key.title) { [weak self] in
                    self?.insert(key.insert)
                })
            }
            scroll.addSubview(stack)
            let dismiss = accessoryButton(symbol: "keyboard.chevron.compact.down") { [weak self] in
                self?.textView?.resignFirstResponder()
            }
            inputView.addSubview(scroll)
            inputView.addSubview(dismiss)
            NSLayoutConstraint.activate([
                inputView.heightAnchor.constraint(equalToConstant: 46),
                scroll.leadingAnchor.constraint(equalTo: inputView.leadingAnchor, constant: 8),
                scroll.topAnchor.constraint(equalTo: inputView.topAnchor, constant: 6),
                scroll.bottomAnchor.constraint(equalTo: inputView.bottomAnchor, constant: -6),
                scroll.trailingAnchor.constraint(equalTo: dismiss.leadingAnchor, constant: -6),
                stack.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor, constant: 2),
                stack.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor, constant: -2),
                stack.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
                stack.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
                stack.heightAnchor.constraint(equalTo: scroll.frameLayoutGuide.heightAnchor),
                dismiss.trailingAnchor.constraint(equalTo: inputView.trailingAnchor, constant: -8),
                dismiss.centerYAnchor.constraint(equalTo: inputView.centerYAnchor),
            ])
            return inputView
        }

        private func insert(_ string: String) {
            guard let textView else { return }
            textView.insertText(string)
            // `insertText` normally calls the delegate; make sure the binding
            // and highlighter still update if a system version does not.
            if parent.text != textView.text {
                textViewDidChange(textView)
            }
        }

        private func accessoryButton(
            title: String? = nil,
            symbol: String? = nil,
            action: @escaping () -> Void
        ) -> UIButton {
            var config = UIButton.Configuration.filled()
            config.baseForegroundColor = .label
            config.baseBackgroundColor = .secondarySystemFill
            config.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 10, bottom: 6, trailing: 10)
            config.cornerStyle = .medium
            if let title {
                config.title = title
                config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
                    var outgoing = incoming
                    outgoing.font = .monospacedSystemFont(ofSize: 16, weight: .medium)
                    return outgoing
                }
            }
            if let symbol {
                config.image = UIImage(systemName: symbol)
                config.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(
                    pointSize: 15,
                    weight: .medium
                )
            }
            let button = UIButton(
                configuration: config,
                primaryAction: UIAction { _ in action() }
            )
            button.setContentHuggingPriority(.required, for: .horizontal)
            button.setContentCompressionResistancePriority(.required, for: .horizontal)
            return button
        }

        private static let accessoryKeys: [(title: String, insert: String)] = [
            ("⇥", "  "),
            ("{", "{"), ("}", "}"), ("(", "("), (")", ")"), ("[", "["), ("]", "]"),
            ("<", "<"), (">", ">"), ("\"", "\""), ("'", "'"), ("`", "`"),
            (":", ":"), (";", ";"), ("=", "="), ("_", "_"), ("#", "#"),
            ("/", "/"), ("*", "*"), ("-", "-"), ("->", "->"),
            ("&", "&"), ("|", "|"), ("!", "!"), ("?", "?"),
        ]
    }
}
#endif
