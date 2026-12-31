#if canImport(UIKit)
import Combine
import CoreText
import SwiftUI
import UIKit

/// Hosts the custom-drawn terminal canvas inside the SwiftUI hierarchy.
struct TerminalSurfaceView: UIViewRepresentable {
    let session: TerminalSession
    var onScrollStateChange: (Bool) -> Void = { _ in }

    func makeUIView(context: Context) -> TerminalContainerView {
        let view = TerminalContainerView(session: session)
        view.onScrollStateChange = onScrollStateChange
        return view
    }

    func updateUIView(_ uiView: TerminalContainerView, context: Context) {
        uiView.onScrollStateChange = onScrollStateChange
    }
}

struct TerminalGridPoint: Comparable, Equatable {
    let line: Int
    let col: Int

    static func < (lhs: TerminalGridPoint, rhs: TerminalGridPoint) -> Bool {
        lhs.line == rhs.line ? lhs.col < rhs.col : lhs.line < rhs.line
    }
}

struct TerminalSelection: Equatable {
    var anchor: TerminalGridPoint
    var head: TerminalGridPoint

    var start: TerminalGridPoint { min(anchor, head) }
    var end: TerminalGridPoint { max(anchor, head) }

    func contains(line: Int, col: Int) -> Bool {
        let start = self.start
        let end = self.end
        guard line >= start.line, line <= end.line else { return false }
        if start.line == end.line { return col >= start.col && col <= end.col }
        if line == start.line { return col >= start.col }
        if line == end.line { return col <= end.col }
        return true
    }

    mutating func shiftLines(by delta: Int) {
        anchor = TerminalGridPoint(line: anchor.line + delta, col: anchor.col)
        head = TerminalGridPoint(line: head.line + delta, col: head.col)
    }
}

/// Scroll container plus content sizing, scrollback anchoring and selection
/// state. UIKit draws and handles input; SwiftUI owns navigation and chrome.
@MainActor
final class TerminalContainerView: UIView, UIScrollViewDelegate {
    let session: TerminalSession
    var onScrollStateChange: ((Bool) -> Void)?

    private let scrollView = UIScrollView()
    private let canvas: TerminalCanvasView
    private var metrics = TerminalMetrics()
    private var cancellables = Set<AnyCancellable>()

    private var lastBoundsSize: CGSize = .zero
    private var hasLaidOut = false
    private var lastScrollbackCount = 0
    private var lastScrollbackDropped = 0
    private var lastCols = 0
    private var lastAlternate = false
    private var lastBellCount = 0
    private var lastDistanceFromBottom: CGFloat = 0
    private var lastNotifiedScrolledUp = false
    private var isAdjusting = false
    private var pendingRefresh = false
    private var isSelectionDragging = false
    private var isJumpingToBottom = false

    init(session: TerminalSession) {
        self.session = session
        canvas = TerminalCanvasView(session: session, metrics: metrics)
        super.init(frame: .zero)

        backgroundColor = TerminalTheme.background
        canvas.container = self

        scrollView.backgroundColor = TerminalTheme.background
        scrollView.delegate = self
        scrollView.contentInsetAdjustmentBehavior = .never
        scrollView.alwaysBounceVertical = false
        scrollView.showsVerticalScrollIndicator = true
        scrollView.keyboardDismissMode = .interactive
        scrollView.delaysContentTouches = false
        scrollView.canCancelContentTouches = true
        scrollView.isDirectionalLockEnabled = true
        scrollView.scrollsToTop = false
        addSubview(scrollView)
        scrollView.addSubview(canvas)

        registerForTraitChanges(
            [UITraitUserInterfaceStyle.self],
            target: self,
            action: #selector(userInterfaceStyleDidChange))
        bind()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        cancellables.removeAll()
    }

    private func bind() {
        session.displayChanged
            .sink { [weak self] in self?.scheduleRefresh() }
            .store(in: &cancellables)
        session.scrollToBottomRequests
            .sink { [weak self] in self?.scrollToBottom(animated: true) }
            .store(in: &cancellables)
        session.focusKeyboardRequests
            .sink { [weak self] in self?.canvas.becomeFirstResponder() }
            .store(in: &cancellables)
        session.dismissKeyboardRequests
            .sink { [weak self] in self?.canvas.resignFirstResponder() }
            .store(in: &cancellables)
    }

    // MARK: Layout

    override func layoutSubviews() {
        let wasScrolledUp = lastNotifiedScrolledUp
        let previousDistance = lastDistanceFromBottom
        super.layoutSubviews()
        scrollView.frame = bounds
        guard bounds.width > 0, bounds.height > 0 else { return }
        guard bounds.size != lastBoundsSize else { return }
        lastBoundsSize = bounds.size

        let grid = metrics.gridSize(for: bounds.size)
        session.updateSize(cols: grid.cols, rows: grid.rows)
        refreshDisplay(
            followBottom: !hasLaidOut || !wasScrolledUp,
            distance: wasScrolledUp ? previousDistance : nil)
        hasLaidOut = true
    }

    @objc private func userInterfaceStyleDidChange() {
        canvas.setNeedsDisplay()
    }

    // MARK: Refresh and scrollback

    private func scheduleRefresh() {
        guard !pendingRefresh else { return }
        pendingRefresh = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.pendingRefresh = false
            self.refreshDisplay()
        }
    }

    private func refreshDisplay(followBottom: Bool? = nil, distance: CGFloat? = nil) {
        guard bounds.width > 0, bounds.height > 0 else { return }
        let emulator = session.emulator
        let alternate = emulator.usingAlternate
        let cols = emulator.cols
        let totalLines = emulator.displayLineCount

        // Appending lines to scrollback leaves existing content at the same
        // absolute display index; trimming old lines shifts it up. Selections
        // follow the content, and vanish when the buffer is replaced.
        let droppedDelta = emulator.scrollbackDropped - lastScrollbackDropped
        let bufferReset = emulator.scrollbackCount < lastScrollbackCount
            || emulator.scrollbackDropped < lastScrollbackDropped
            || session.phase == .connecting || session.phase == .idle
        if let selection = canvas.selection {
            if alternate != lastAlternate || cols != lastCols || bufferReset {
                canvas.selection = nil
            } else if !alternate, droppedDelta > 0 {
                var shifted = selection
                shifted.shiftLines(by: -droppedDelta)
                if shifted.start.line < 0 || shifted.end.line >= totalLines {
                    canvas.selection = nil
                } else {
                    canvas.selection = shifted
                }
            }
        }
        lastScrollbackCount = emulator.scrollbackCount
        lastScrollbackDropped = emulator.scrollbackDropped
        lastCols = cols
        lastAlternate = alternate

        if emulator.bellCount > lastBellCount, !UIAccessibility.isReduceMotionEnabled {
            UIImpactFeedbackGenerator(style: .rigid).impactOccurred(intensity: 0.65)
        }
        lastBellCount = emulator.bellCount

        let currentDistance = distanceFromBottom()
        let jumping = isJumpingToBottom
        let shouldFollow: Bool
        if alternate || jumping {
            shouldFollow = true
        } else if let followBottom {
            shouldFollow = followBottom
        } else {
            shouldFollow = currentDistance <= 2
                || scrollView.contentSize.height <= scrollView.bounds.height + 1
        }
        let preservedDistance = distance ?? currentDistance

        let width = max(scrollView.bounds.width, 1)
        let height = max(metrics.contentHeight(lines: totalLines), scrollView.bounds.height, 1)
        let newSize = CGSize(width: width, height: height)
        let wasAdjusting = isAdjusting
        isAdjusting = true
        if scrollView.contentSize != newSize {
            scrollView.contentSize = newSize
        }
        isAdjusting = wasAdjusting

        scrollView.isScrollEnabled = !alternate && !isSelectionDragging
        scrollView.alwaysBounceVertical = !alternate

        let maxOffset = max(0, newSize.height - scrollView.bounds.height)
        let targetOffset: CGFloat
        if shouldFollow {
            targetOffset = maxOffset
        } else {
            targetOffset = min(
                maxOffset,
                max(0, newSize.height - scrollView.bounds.height - preservedDistance))
        }
        applyContentOffset(CGPoint(x: 0, y: targetOffset))
        if jumping { isJumpingToBottom = false }
        syncCanvasToViewport()
        canvas.refreshDisplay()
        updateScrollState()
    }

    /// The canvas stays viewport-sized and is pinned to the visible part of
    /// the scroll content. This keeps its backing store small no matter how
    /// much scrollback the shell produces.
    private func syncCanvasToViewport() {
        let visible = scrollView.bounds
        if canvas.frame != visible {
            canvas.frame = visible
        }
        canvas.scrollOffsetY = visible.minY
    }

    private func applyContentOffset(_ offset: CGPoint) {
        isAdjusting = true
        let clamped = CGPoint(x: 0, y: max(0, offset.y))
        if scrollView.contentOffset != clamped {
            scrollView.setContentOffset(clamped, animated: false)
        }
        isAdjusting = false
        syncCanvasToViewport()
    }

    private func distanceFromBottom() -> CGFloat {
        max(0, scrollView.contentSize.height - scrollView.contentOffset.y - scrollView.bounds.height)
    }

    private func updateScrollState() {
        let distance = distanceFromBottom()
        lastDistanceFromBottom = distance
        let emulator = session.emulator
        let scrolledUp = !emulator.usingAlternate
            && emulator.scrollbackCount > 0
            && distance > 4
        if scrolledUp != lastNotifiedScrolledUp {
            lastNotifiedScrolledUp = scrolledUp
            onScrollStateChange?(scrolledUp)
        }
    }

    private func scrollToBottom(animated: Bool) {
        let maxOffset = max(0, scrollView.contentSize.height - scrollView.bounds.height)
        isJumpingToBottom = true
        isAdjusting = true
        scrollView.setContentOffset(CGPoint(x: 0, y: maxOffset), animated: animated)
        isAdjusting = false
        syncCanvasToViewport()
        updateScrollState()
        if distanceFromBottom() <= 2 { isJumpingToBottom = false }
    }

    func dismissSelectionMenu() {
        canvas.dismissSelectionMenu()
    }

    func setSelectionDragging(_ dragging: Bool) {
        isSelectionDragging = dragging
        scrollView.panGestureRecognizer.isEnabled = !dragging
        scrollView.isScrollEnabled = !dragging && !session.emulator.usingAlternate
    }

    // MARK: UIScrollViewDelegate

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        syncCanvasToViewport()
        if isJumpingToBottom, distanceFromBottom() <= 2 { isJumpingToBottom = false }
        guard !isAdjusting else { return }
        updateScrollState()
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        isJumpingToBottom = false
        canvas.dismissSelectionMenu()
    }
}

/// The drawing and input surface. Implements UIKeyInput for the software
/// keyboard and pressesBegan for hardware keyboards; long-press selects text
/// and presents a native edit menu for Copy and Paste.
@MainActor
final class TerminalCanvasView: UIView, UIKeyInput, @MainActor UIEditMenuInteractionDelegate {
    let session: TerminalSession
    weak var container: TerminalContainerView?
    var selection: TerminalSelection? {
        didSet { if selection != oldValue { setNeedsDisplay() } }
    }

    private var metrics: TerminalMetrics
    private var cursorOn = true
    private var blinkTimer: Timer?
    private var isSelecting = false
    /// Content-space y of the viewport's top edge, updated by the container.
    var scrollOffsetY: CGFloat = 0 {
        didSet { if scrollOffsetY != oldValue { setNeedsDisplay() } }
    }
    private lazy var editMenuInteraction = UIEditMenuInteraction(delegate: self)

    // UITextInputTraits: the software keyboard should behave like a raw terminal.
    var keyboardType: UIKeyboardType = .asciiCapable
    var autocorrectionType: UITextAutocorrectionType = .no
    var autocapitalizationType: UITextAutocapitalizationType = .none
    var spellCheckingType: UITextSpellCheckingType = .no
    var smartQuotesType: UITextSmartQuotesType = .no
    var smartDashesType: UITextSmartDashesType = .no
    var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
    var enablesReturnKeyAutomatically = false
    var returnKeyType: UIReturnKeyType = .default

    init(session: TerminalSession, metrics: TerminalMetrics) {
        self.session = session
        self.metrics = metrics
        super.init(frame: .zero)
        backgroundColor = .clear
        isOpaque = false
        contentMode = .redraw
        clipsToBounds = true
        isMultipleTouchEnabled = false
        isAccessibilityElement = true
        accessibilityLabel = "Terminal"
        accessibilityHint = "Type to send input to your Mac."

        addInteraction(editMenuInteraction)

        let tap = UITapGestureRecognizer(target: self, action: #selector(handleTap(_:)))
        tap.cancelsTouchesInView = false
        tap.delaysTouchesEnded = false
        addGestureRecognizer(tap)

        let longPress = UILongPressGestureRecognizer(target: self, action: #selector(handleLongPress(_:)))
        longPress.minimumPressDuration = 0.35
        longPress.allowableMovement = 18
        longPress.cancelsTouchesInView = true
        addGestureRecognizer(longPress)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        blinkTimer?.invalidate()
    }

    override var canBecomeFirstResponder: Bool { true }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            blinkTimer?.invalidate()
            blinkTimer = nil
        } else {
            updateCursorBlink()
            setNeedsDisplay()
        }
    }

    // MARK: Cursor blink

    func refreshDisplay() {
        cursorOn = true
        updateCursorBlink()
        setNeedsDisplay()
    }

    func pokeCursor() {
        cursorOn = true
        updateCursorBlink()
        if blinkTimer != nil {
            blinkTimer?.invalidate()
            blinkTimer = nil
            startBlinkTimer()
        }
        setNeedsDisplay()
    }

    private func updateCursorBlink() {
        let emulator = session.emulator
        let shouldBlink = window != nil
            && !UIAccessibility.isReduceMotionEnabled
            && emulator.cursorVisible
            && emulator.cursorStyle.blinks
        if shouldBlink {
            if blinkTimer == nil { startBlinkTimer() }
        } else {
            blinkTimer?.invalidate()
            blinkTimer = nil
            cursorOn = true
        }
    }

    private func startBlinkTimer() {
        cursorOn = true
        let timer = Timer(
            timeInterval: 0.55,
            target: self,
            selector: #selector(blinkTimerFired(_:)),
            userInfo: nil,
            repeats: true)
        RunLoop.main.add(timer, forMode: .common)
        blinkTimer = timer
    }

    @objc private func blinkTimerFired(_ timer: Timer) {
        cursorOn.toggle()
        setNeedsDisplay()
    }

    // MARK: UIKeyInput (software keyboard)

    var hasText: Bool { true }

    func insertText(_ text: String) {
        session.sendText(text)
        pokeCursor()
    }

    func deleteBackward() {
        session.sendHardwareKey(.backspace)
        pokeCursor()
    }

    // MARK: Hardware keyboard

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        var unhandled: Set<UIPress> = []
        for press in presses {
            guard let key = press.key else {
                unhandled.insert(press)
                continue
            }
            if !handleHardwareKey(key) {
                unhandled.insert(press)
            }
        }
        if !unhandled.isEmpty {
            super.pressesBegan(unhandled, with: event)
        }
    }

    private func handleHardwareKey(_ key: UIKey) -> Bool {
        let flags = key.modifierFlags
        var modifiers: TerminalModifiers = []
        if flags.contains(.shift) { modifiers.insert(.shift) }
        if flags.contains(.alternate) { modifiers.insert(.option) }
        if flags.contains(.control) { modifiers.insert(.control) }
        if flags.contains(.command) { modifiers.insert(.command) }

        if modifiers.contains(.command) {
            switch key.keyCode {
            case .keyboardC:
                copySelectionOrScreen()
                return true
            case .keyboardV:
                pasteFromPasteboard()
                return true
            case .keyboardA:
                selectAll()
                return true
            default:
                return false
            }
        }

        if let special = specialKey(for: key.keyCode) {
            session.sendHardwareKey(special, modifiers: modifiers)
            pokeCursor()
            return true
        }

        if modifiers.contains(.control) || modifiers.contains(.option) {
            var base = key.charactersIgnoringModifiers
            guard !base.isEmpty else { return true }
            if modifiers.contains(.shift), base.count == 1, let scalar = base.unicodeScalars.first,
               scalar.value >= 0x61, scalar.value <= 0x7A {
                base = base.uppercased()
            }
            session.sendHardwareText(base, modifiers: modifiers)
        } else {
            let characters = key.characters
            guard !characters.isEmpty else { return true }
            session.sendHardwareText(characters, modifiers: modifiers)
        }
        pokeCursor()
        return true
    }

    private func specialKey(for usage: UIKeyboardHIDUsage) -> TerminalKey? {
        let f1 = UIKeyboardHIDUsage.keyboardF1.rawValue
        let f12 = UIKeyboardHIDUsage.keyboardF12.rawValue
        if usage.rawValue >= f1, usage.rawValue <= f12 {
            return .function(usage.rawValue - f1 + 1)
        }
        switch usage {
        case .keyboardUpArrow: return .up
        case .keyboardDownArrow: return .down
        case .keyboardLeftArrow: return .left
        case .keyboardRightArrow: return .right
        case .keyboardHome: return .home
        case .keyboardEnd: return .end
        case .keyboardPageUp: return .pageUp
        case .keyboardPageDown: return .pageDown
        case .keyboardInsert: return .insert
        case .keyboardDeleteForward: return .deleteForward
        case .keyboardEscape: return .escape
        case .keyboardTab: return .tab
        case .keyboardReturnOrEnter, .keypadEnter: return .enter
        case .keyboardDeleteOrBackspace: return .backspace
        default: return nil
        }
    }

    // MARK: Selection and edit menu

    @objc private func handleTap(_ recognizer: UITapGestureRecognizer) {
        if selection != nil {
            selection = nil
            editMenuInteraction.dismissMenu()
        }
        becomeFirstResponder()
    }

    @objc private func handleLongPress(_ recognizer: UILongPressGestureRecognizer) {
        switch recognizer.state {
        case .began:
            guard let cell = cellForPoint(recognizer.location(in: self)) else { return }
            let word = wordRange(at: cell)
            selection = TerminalSelection(
                anchor: TerminalGridPoint(line: cell.line, col: word.start),
                head: TerminalGridPoint(line: cell.line, col: word.end))
            isSelecting = true
            container?.setSelectionDragging(true)
            editMenuInteraction.dismissMenu()
            setNeedsDisplay()

        case .changed:
            guard isSelecting, let cell = cellForPoint(recognizer.location(in: self)) else { return }
            selection?.head = TerminalGridPoint(line: cell.line, col: cell.col)
            setNeedsDisplay()

        case .ended, .cancelled, .failed:
            guard isSelecting else { return }
            isSelecting = false
            container?.setSelectionDragging(false)
            if let selection, !selectionText(selection).isEmpty {
                presentEditMenu(for: selection)
            } else {
                selection = nil
                editMenuInteraction.dismissMenu()
            }

        default:
            break
        }
    }

    func dismissSelectionMenu() {
        editMenuInteraction.dismissMenu()
    }

    private func cellForPoint(_ point: CGPoint) -> (line: Int, col: Int)? {
        let emulator = session.emulator
        let documentPoint = CGPoint(x: point.x, y: point.y + scrollOffsetY)
        return metrics.cell(
            at: documentPoint,
            lineCount: emulator.displayLineCount,
            cols: emulator.cols)
    }

    private func wordRange(at cell: (line: Int, col: Int)) -> (start: Int, end: Int) {
        let emulator = session.emulator
        let line = emulator.displayLine(at: cell.line)
        var col = cell.col
        if line.cell(at: col).isContinuation, col > 0 { col -= 1 }
        let target = line.cell(at: col)
        guard !target.isContinuation, !target.text.isEmpty, target.text != " ",
              let first = target.text.unicodeScalars.first, isWordScalar(first)
        else { return (col, col) }

        var start = col
        var end = col
        while start > 0 {
            let previous = line.cell(at: start - 1)
            if previous.isContinuation {
                start -= 1
            } else if isWordCell(previous) {
                start -= 1
            } else {
                break
            }
        }
        while end + 1 < emulator.cols {
            let next = line.cell(at: end + 1)
            if next.isContinuation {
                end += 1
            } else if isWordCell(next) {
                end += 1
            } else {
                break
            }
        }
        return (start, end)
    }

    private func isWordCell(_ cell: TerminalCell) -> Bool {
        guard !cell.isContinuation, let scalar = cell.text.unicodeScalars.first else { return false }
        return isWordScalar(scalar)
    }

    private func isWordScalar(_ scalar: Unicode.Scalar) -> Bool {
        if CharacterSet.alphanumerics.contains(scalar) { return true }
        return "_./~-:@+".unicodeScalars.contains(scalar)
    }

    func selectionText(_ selection: TerminalSelection) -> String {
        let emulator = session.emulator
        let start = selection.start
        let end = selection.end
        guard emulator.displayLineCount > 0, start.line >= 0, start.line < emulator.displayLineCount else {
            return ""
        }
        let lastLine = min(end.line, emulator.displayLineCount - 1)
        guard start.line <= lastLine else { return "" }
        var output: [String] = []
        for lineIndex in start.line...lastLine {
            let line = emulator.displayLine(at: lineIndex)
            let from = lineIndex == start.line ? start.col : 0
            let to = lineIndex == end.line ? min(end.col, emulator.cols - 1) : emulator.cols - 1
            var text = ""
            if from <= to {
                for col in from...to {
                    let cell = line.cell(at: col)
                    if cell.isContinuation { continue }
                    text += cell.text.isEmpty ? " " : cell.text
                }
            }
            while text.last == " " { text.removeLast() }
            output.append(text)
        }
        return output.joined(separator: "\n")
    }

    private func menuRect(for selection: TerminalSelection) -> CGRect {
        let head = selection.head
        let width = session.emulator.displayLine(at: head.line).cell(at: head.col).width == 2 ? 2 : 1
        let cellRect = metrics.cellRect(line: head.line, col: head.col, width: width)
            .offsetBy(dx: 0, dy: -scrollOffsetY)
        let visible = bounds
        if cellRect.intersects(visible) { return cellRect }
        let x = min(max(cellRect.minX, visible.minX + 4), max(visible.minX + 4, visible.maxX - 24))
        let y = min(max(cellRect.minY, visible.minY + 4), max(visible.minY + 4, visible.maxY - metrics.cellHeight - 4))
        return CGRect(x: x, y: y, width: metrics.cellWidth, height: metrics.cellHeight)
    }

    private func presentEditMenu(for selection: TerminalSelection) {
        let rect = menuRect(for: selection)
        let point = CGPoint(x: rect.midX, y: rect.midY)
        editMenuInteraction.presentEditMenu(
            with: UIEditMenuConfiguration(identifier: nil, sourcePoint: point))
    }

    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction,
        targetRectFor configuration: UIEditMenuConfiguration
    ) -> CGRect {
        guard let selection else {
            return CGRect(x: configuration.sourcePoint.x, y: configuration.sourcePoint.y, width: 1, height: 1)
        }
        return menuRect(for: selection)
    }

    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction,
        menuFor configuration: UIEditMenuConfiguration,
        suggestedActions: [UIMenuElement]
    ) -> UIMenu? {
        let text = selection.map { selectionText($0) } ?? ""
        let copy = UIAction(
            title: "Copy",
            image: UIImage(systemName: "doc.on.doc"),
            attributes: text.isEmpty ? [.disabled] : []
        ) { [weak self] _ in
            guard let self else { return }
            UIPasteboard.general.string = text
            self.container?.dismissSelectionMenu()
        }
        // `hasStrings` avoids reading clipboard contents (and triggering the
        // paste permission prompt) until the person actually taps Paste.
        let paste = UIAction(
            title: "Paste",
            image: UIImage(systemName: "doc.on.clipboard"),
            attributes: UIPasteboard.general.hasStrings ? [] : [.disabled]
        ) { [weak self] _ in
            guard let self, let clipboard = UIPasteboard.general.string, !clipboard.isEmpty else { return }
            self.session.paste(clipboard)
            self.selection = nil
            self.pokeCursor()
        }
        return UIMenu(children: [copy, paste])
    }

    private func copySelectionOrScreen() {
        if let selection {
            let text = selectionText(selection)
            if !text.isEmpty {
                UIPasteboard.general.string = text
                return
            }
        }
        let screen = session.screenText()
        if !screen.isEmpty { UIPasteboard.general.string = screen }
    }

    private func pasteFromPasteboard() {
        guard let text = UIPasteboard.general.string, !text.isEmpty else { return }
        session.paste(text)
        selection = nil
        pokeCursor()
    }

    private func selectAll() {
        let emulator = session.emulator
        guard emulator.displayLineCount > 0 else { return }
        selection = TerminalSelection(
            anchor: TerminalGridPoint(line: 0, col: 0),
            head: TerminalGridPoint(line: emulator.displayLineCount - 1, col: emulator.cols - 1))
    }

    // MARK: Drawing

    override func draw(_ rect: CGRect) {
        guard let context = UIGraphicsGetCurrentContext() else { return }
        let emulator = session.emulator
        let traits = traitCollection
        let cols = emulator.cols
        let lineCount = emulator.displayLineCount
        guard cols > 0, lineCount > 0 else { return }

        let defaultBackground = TerminalTheme.background.resolvedColor(with: traits)
        let cursorColor = TerminalTheme.cursor.resolvedColor(with: traits)
        let cursorGlowColor = cursorColor.withAlphaComponent(0.65).cgColor
        let selectionColor = TerminalTheme.selection.resolvedColor(with: traits)
        let boundsHeight = bounds.height
        let offsetY = scrollOffsetY

        context.setFillColor(defaultBackground.cgColor)
        context.fill(rect)

        let documentTop = rect.minY + offsetY
        let documentBottom = rect.maxY + offsetY
        let firstLine = max(0, Int(floor((documentTop - metrics.verticalPadding) / metrics.cellHeight)))
        let lastLine = min(lineCount - 1, Int(ceil((documentBottom - metrics.verticalPadding) / metrics.cellHeight)))
        guard firstLine <= lastLine else { return }

        let cursorLine = emulator.cursorDisplayLine
        var cursorCol = min(max(emulator.cursorCol, 0), cols - 1)
        var cursorWidth = 1
        if cursorLine >= 0, cursorLine < lineCount {
            let line = emulator.displayLine(at: cursorLine)
            var cell = line.cell(at: cursorCol)
            if cell.isContinuation, cursorCol > 0 {
                cursorCol -= 1
                cell = line.cell(at: cursorCol)
            }
            if cell.width == 2 { cursorWidth = 2 }
        }
        let cursorShown = emulator.cursorVisible && cursorOn && cursorLine >= 0 && cursorLine < lineCount
        var blockCursor = false
        if cursorShown, case .block = emulator.cursorStyle { blockCursor = true }

        // Pass 1: cell backgrounds, selection highlight and block cursor.
        for lineIndex in firstLine...lastLine {
            let line = emulator.displayLine(at: lineIndex)
            let y = metrics.verticalPadding + CGFloat(lineIndex) * metrics.cellHeight - offsetY
            for col in 0..<cols {
                let cell = line.cell(at: col)
                let colors = resolvedColors(for: cell.attributes, traits: traits)
                let x = metrics.horizontalPadding + CGFloat(col) * metrics.cellWidth
                let cellRect = CGRect(x: x, y: y, width: metrics.cellWidth, height: metrics.cellHeight)
                if !colors.background.isEqual(defaultBackground) {
                    context.setFillColor(colors.background.cgColor)
                    context.fill(cellRect)
                }
                if let selection, selection.contains(line: lineIndex, col: col) {
                    context.setFillColor(selectionColor.cgColor)
                    context.fill(cellRect)
                }
            }
        }

        if blockCursor {
            let cursorRect = metrics.cellRect(line: cursorLine, col: cursorCol, width: cursorWidth)
                .offsetBy(dx: 0, dy: -offsetY)
            // Phosphor glow: a single lightweight shadow pass around the cursor
            // rect makes the block look backlit on the CRT glass.
            context.saveGState()
            context.setShadow(offset: .zero, blur: 5, color: cursorGlowColor)
            context.setFillColor(cursorColor.cgColor)
            context.fill(cursorRect)
            context.restoreGState()
        }

        // Pass 2: glyphs. CoreText draws in a y-up space, so flip around the
        // canvas height and convert top-origin baselines.
        context.saveGState()
        context.textMatrix = .identity
        context.translateBy(x: 0, y: boundsHeight)
        context.scaleBy(x: 1, y: -1)

        for lineIndex in firstLine...lastLine {
            let line = emulator.displayLine(at: lineIndex)
            let baselineVisual = metrics.verticalPadding
                + CGFloat(lineIndex) * metrics.cellHeight
                + metrics.baselineFromTop
                - offsetY
            let baseline = boundsHeight - baselineVisual

            var runText = ""
            var runStartCol = 0
            var runFont: UIFont?
            var runColor: UIColor?
            var runUnderline = false
            var runStrike = false
            var runCellCount = 0

            func drawStrike(color: UIColor, font: UIFont, x: CGFloat, width: CGFloat) {
                context.setStrokeColor(color.cgColor)
                context.setLineWidth(max(1, metrics.cellWidth * 0.085))
                let y = baseline + font.xHeight * 0.5
                context.move(to: CGPoint(x: x, y: y))
                context.addLine(to: CGPoint(x: x + width, y: y))
                context.strokePath()
            }

            func flushRun() {
                guard !runText.isEmpty, let font = runFont, let color = runColor else {
                    runText = ""
                    runCellCount = 0
                    return
                }
                var attributes: [NSAttributedString.Key: Any] = [
                    NSAttributedString.Key(kCTFontAttributeName as String): font,
                    NSAttributedString.Key(kCTForegroundColorAttributeName as String): color.cgColor,
                ]
                if runUnderline { attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue }
                let attributed = NSAttributedString(string: runText, attributes: attributes)
                let line = CTLineCreateWithAttributedString(attributed)
                let x = metrics.horizontalPadding + CGFloat(runStartCol) * metrics.cellWidth
                context.textPosition = CGPoint(x: x, y: baseline)
                CTLineDraw(line, context)
                if runStrike {
                    drawStrike(
                        color: color,
                        font: font,
                        x: x,
                        width: CGFloat(runCellCount) * metrics.cellWidth)
                }
                runText = ""
                runFont = nil
                runColor = nil
                runUnderline = false
                runStrike = false
                runCellCount = 0
            }

            for col in 0..<cols {
                let cell = line.cell(at: col)
                if cell.isContinuation { continue }
                if cell.attributes.hidden {
                    flushRun()
                    continue
                }
                let colors = resolvedColors(for: cell.attributes, traits: traits)
                var foreground = colors.foreground
                let inCursor: Bool
                if blockCursor {
                    inCursor = lineIndex == cursorLine
                        && (col == cursorCol || (cursorWidth == 2 && col == cursorCol + 1))
                } else {
                    inCursor = false
                }
                if inCursor { foreground = defaultBackground }

                let font = metrics.font(bold: cell.attributes.bold, italic: cell.attributes.italic)
                let underline = cell.attributes.underline
                let strike = cell.attributes.strikethrough
                let text = cell.text.isEmpty ? " " : cell.text

                if cell.width == 2 || cell.text.unicodeScalars.count > 1 {
                    flushRun()
                    var attributes: [NSAttributedString.Key: Any] = [
                        NSAttributedString.Key(kCTFontAttributeName as String): font,
                        NSAttributedString.Key(kCTForegroundColorAttributeName as String): foreground.cgColor,
                    ]
                    if underline { attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue }
                    let ctLine = CTLineCreateWithAttributedString(
                        NSAttributedString(string: text, attributes: attributes))
                    let x = metrics.horizontalPadding + CGFloat(col) * metrics.cellWidth
                    context.textPosition = CGPoint(x: x, y: baseline)
                    CTLineDraw(ctLine, context)
                    if strike {
                        drawStrike(
                            color: foreground,
                            font: font,
                            x: x,
                            width: CGFloat(cell.width == 2 ? 2 : 1) * metrics.cellWidth)
                    }
                    continue
                }

                if !runText.isEmpty,
                   runFont != font || runColor != foreground
                    || runUnderline != underline || runStrike != strike {
                    flushRun()
                }
                if runText.isEmpty {
                    runStartCol = col
                    runFont = font
                    runColor = foreground
                    runUnderline = underline
                    runStrike = strike
                    runCellCount = 1
                } else {
                    runCellCount += 1
                }
                runText += text
            }
            flushRun()
        }
        context.restoreGState()

        // Pass 3: bar and underline cursors draw over the glyphs.
        if cursorShown, !blockCursor {
            let rect = metrics.cellRect(line: cursorLine, col: cursorCol, width: cursorWidth)
                .offsetBy(dx: 0, dy: -offsetY)
            context.saveGState()
            context.setShadow(offset: .zero, blur: 5, color: cursorGlowColor)
            context.setFillColor(cursorColor.cgColor)
            switch emulator.cursorStyle {
            case .underline:
                context.fill(CGRect(x: rect.minX, y: rect.maxY - 2, width: rect.width, height: 2))
            case .bar:
                context.fill(CGRect(x: rect.minX, y: rect.minY, width: 2, height: rect.height))
            case .block:
                break
            }
            context.restoreGState()
        }
    }

    private func resolvedColors(
        for attributes: TerminalAttributes,
        traits: UITraitCollection
    ) -> (foreground: UIColor, background: UIColor) {
        var foreground = TerminalTheme.foregroundColor(for: attributes.foreground).resolvedColor(with: traits)
        var background = TerminalTheme.backgroundColor(for: attributes.background).resolvedColor(with: traits)
        if attributes.inverse {
            let swap = foreground
            foreground = background
            background = swap
        }
        if attributes.faint {
            foreground = foreground.withAlphaComponent(foreground.cgColor.alpha * 0.6)
        }
        return (foreground, background)
    }
}
#endif
