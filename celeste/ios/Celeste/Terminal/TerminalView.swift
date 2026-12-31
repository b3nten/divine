#if canImport(UIKit)
import SwiftUI
import UIKit

/// Remote shell for one workspace. Pushed into the app's NavigationStack; the
/// session owns the WebSocket and shell lifetime, and closes it on leaving.
struct TerminalView: View {
    let remote: Remote
    let workspace: Workspace

    @StateObject private var session: TerminalSession
    @Environment(\.scenePhase) private var scenePhase
    @State private var isScrolledUp = false

    init(remote: Remote, workspace: Workspace) {
        self.remote = remote
        self.workspace = workspace
        _session = StateObject(wrappedValue: TerminalSession(remote: remote, workspace: workspace))
    }

    var body: some View {
        TerminalScreen(session: session, isScrolledUp: $isScrolledUp)
            .navigationTitle("Terminal")
            .navigationSubtitle(session.subtitle)
            .toolbarTitleDisplayMode(.inline)
            .toolbar { toolbar }
            .task { session.activate() }
            .onDisappear { session.deactivate() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .background { session.handleBackground() }
            }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Menu {
                Button {
                    copyScreen()
                } label: {
                    Label("Copy Screen", systemImage: "doc.on.doc")
                }
                .disabled(session.screenText().isEmpty && !session.phase.isLive)

                Button {
                    pasteFromClipboard()
                } label: {
                    Label("Paste", systemImage: "doc.on.clipboard")
                }
                .disabled(!session.phase.isLive)

                Divider()

                VibePickerSection()

                Divider()

                Button {
                    session.reconnect()
                } label: {
                    Label("New Session", systemImage: "arrow.clockwise")
                }
            } label: {
                Label("Terminal Actions", systemImage: "ellipsis.circle")
            }
        }
    }

    private func copyScreen() {
        let text = session.screenText()
        guard !text.isEmpty else { return }
        UIPasteboard.general.string = text
    }

    private func pasteFromClipboard() {
        guard let text = UIPasteboard.general.string, !text.isEmpty else { return }
        session.paste(text)
    }
}

private struct TerminalScreen: View {
    @ObservedObject var session: TerminalSession
    @Binding var isScrolledUp: Bool

    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var bootBeamPhase: CGFloat = 1
    @State private var bootFlashOpacity: Double = 0
    @State private var bootGeneration = 0

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            TerminalSurfaceView(session: session) { scrolledUp in
                if isScrolledUp != scrolledUp { isScrolledUp = scrolledUp }
            }
            .background(Color(uiColor: TerminalTheme.background))
            .terminalCRTEffect()
            .scaleEffect(x: 1, y: bootBeamPhase, anchor: .center)

            if bootFlashOpacity > 0 {
                bootFlashLine
                    .transition(.opacity)
            }

            overlay

            if isScrolledUp, session.phase.isLive {
                Button {
                    AngelHaptics.tap()
                    session.requestScrollToBottom()
                } label: {
                    HStack(spacing: 5) {
                        PixelIcon(glyph: .arrowDown, size: 10, color: AngelPalette.gold(scheme))
                        Text("LATEST")
                            .font(AngelFont.tag(10))
                            .tracking(0.6)
                            .foregroundStyle(.primary)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background {
                        PixelHolofoilOverlay(capsule: true, intensityScale: 0.72)
                            .clipShape(.capsule)
                    }
                    .glassEffect(.regular, in: .capsule)
                }
                .buttonStyle(CapsuleToolButtonStyle())
                .accessibilityLabel("Scroll to latest output")
                .padding(.trailing, 12)
                .padding(.bottom, 12)
                .transition(.opacity.combined(with: .scale(scale: 0.92)))
            }
        }
        .animation(.snappy(duration: 0.22), value: isScrolledUp)
        .background {
            Color(uiColor: TerminalTheme.background)
                .ignoresSafeArea()
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            TerminalKeyBar(session: session)
        }
        .onChange(of: session.phase) { oldPhase, newPhase in
            guard newPhase == .live, oldPhase != .live else { return }
            runCathodeBoot()
        }
    }

    // MARK: CRT cathode-beam boot-on

    /// Brief horizontal phosphor beam that expands vertically into the live
    /// terminal, like powering on an old CRT monitor.
    private var bootFlashLine: some View {
        Rectangle()
            .fill(
                LinearGradient(
                    colors: [
                        Color(uiColor: TerminalTheme.cursor).opacity(0),
                        Color(uiColor: TerminalTheme.cursor).opacity(0.85),
                        Color.white,
                        Color(uiColor: TerminalTheme.cursor).opacity(0.85),
                        Color(uiColor: TerminalTheme.cursor).opacity(0),
                    ],
                    startPoint: .leading,
                    endPoint: .trailing)
            )
            .frame(height: 2)
            .shadow(color: Color(uiColor: TerminalTheme.cursor).opacity(0.9), radius: 10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .center)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }

    private func runCathodeBoot() {
        bootGeneration += 1
        let generation = bootGeneration
        guard !reduceMotion else {
            bootBeamPhase = 1
            bootFlashOpacity = 0
            return
        }
        bootBeamPhase = 0.012
        bootFlashOpacity = 0
        Task { @MainActor in
            // Let SwiftUI commit the collapsed beam before expanding it.
            await Task.yield()
            guard generation == bootGeneration else { return }
            withAnimation(.easeOut(duration: 0.32)) {
                bootBeamPhase = 1
            }
            withAnimation(.easeOut(duration: 0.10)) {
                bootFlashOpacity = 1
            }
            try? await Task.sleep(nanoseconds: 100_000_000)
            guard generation == bootGeneration else { return }
            withAnimation(.easeOut(duration: 0.24)) {
                bootFlashOpacity = 0
            }
        }
    }

    // MARK: Overlays

    @ViewBuilder private var overlay: some View {
        switch session.phase {
        case .idle, .connecting:
            connectingOverlay
        case .live:
            EmptyView()
        case .exited(let exit):
            statusCard(
                glyph: .terminal,
                title: "Shell Exited",
                message: exit.summary,
                actionTitle: "New Session")
        case .failed(let message):
            statusCard(
                glyph: .warning,
                title: "Terminal Error",
                message: message,
                actionTitle: "Try Again")
        case .ended(let message):
            statusCard(
                glyph: .antenna,
                title: "Connection Closed",
                message: message,
                actionTitle: "Reconnect")
        }
    }

    private var connectingOverlay: some View {
        ZStack {
            Color(uiColor: TerminalTheme.background)
            VStack(alignment: .leading, spacing: 12) {
                HStack(alignment: .center, spacing: 10) {
                    PixelSpinner(size: 20)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("LINKING PTY // TAILSCALE")
                            .font(AngelFont.tag(11))
                            .tracking(1.0)
                            .foregroundStyle(AngelPalette.lavender(scheme))
                        PixelHandshakeStatus()
                    }
                }
                Rectangle()
                    .fill(AngelPalette.border(scheme).opacity(0.65))
                    .frame(height: 1)
                VStack(alignment: .leading, spacing: 4) {
                    infoRow("WS", session.workspace.name)
                    infoRow("HOST", session.remote.address)
                    infoRow("TTY", "\(session.cols)×\(session.rows)")
                }
            }
            .padding(16)
            .frame(maxWidth: 300, alignment: .leading)
            .pixelPanel(
                fill: AngelPalette.surface(scheme),
                border: AngelPalette.border(scheme),
                corner: 4,
                shadowOffset: 2)
            .padding(24)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Starting shell")
    }

    private func infoRow(_ key: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(key)
                .font(AngelFont.tag(9.5))
                .tracking(0.6)
                .foregroundStyle(AngelPalette.gold(scheme))
                .frame(width: 34, alignment: .leading)
            Text(value)
                .font(AngelFont.mono(size: 11))
                .foregroundStyle(AngelPalette.muted(scheme))
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }

    private func statusCard(
        glyph: PixelGlyph,
        title: String,
        message: String,
        actionTitle: String
    ) -> some View {
        ZStack {
            Color.black.opacity(scheme == .dark ? 0.42 : 0.22)
            VStack(spacing: 12) {
                PixelIcon(glyph: glyph, size: 28, color: AngelPalette.lavender(scheme))
                Text(title.uppercased())
                    .font(AngelFont.display(size: 15, weight: .bold))
                    .tracking(0.8)
                    .foregroundStyle(AngelPalette.pearl(scheme))
                Text(message)
                    .font(AngelFont.mono(size: 12))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                Button {
                    AngelHaptics.tap()
                    session.reconnect()
                } label: {
                    HStack(spacing: 6) {
                        PixelIcon(glyph: .refresh, size: 11, color: AngelPalette.gold(scheme))
                        Text(actionTitle.uppercased())
                            .font(AngelFont.tag(11))
                            .tracking(1.0)
                            .foregroundStyle(AngelPalette.pearl(scheme))
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 10)
                    .pixelPanel(
                        fill: AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.26 : 0.18),
                        border: AngelPalette.gold(scheme).opacity(0.85),
                        corner: 3,
                        shadowOffset: 2)
                }
                .buttonStyle(PixelBevelButtonStyle())
                .padding(.top, 4)
            }
            .padding(22)
            .frame(maxWidth: 320)
            .pixelPanel(
                fill: AngelPalette.surface(scheme),
                border: AngelPalette.border(scheme),
                corner: 4,
                shadowOffset: 3)
            .padding(24)
        }
        .transition(.opacity)
    }
}

/// Stepped pixel handshake readout shown while the PTY socket connects.
private struct PixelHandshakeStatus: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let steps = [
        "PINNED TLS HANDSHAKE",
        "TAILSCALE LINK UP",
        "ALLOCATING PTY",
        "SPAWNING LOGIN SHELL",
    ]

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 5.0, paused: reduceMotion)) { context in
            let tick = reduceMotion
                ? 0
                : Int(context.date.timeIntervalSinceReferenceDate * 5.0)
            let step = Self.steps[(tick / 3) % Self.steps.count]
            let dots = String(repeating: ".", count: tick % 4)
            HStack(spacing: 4) {
                Text("\(step)\(dots)")
                    .font(AngelFont.mono(size: 10.5, weight: .medium))
                    .foregroundStyle(AngelPalette.mint(scheme))
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                Text("█")
                    .font(AngelFont.mono(size: 10.5, weight: .bold))
                    .foregroundStyle(AngelPalette.gold(scheme).opacity(tick % 2 == 0 ? 0.95 : 0.25))
            }
        }
    }
}

/// Keys that are awkward or impossible on the software keyboard: sticky
/// modifiers, Escape, Tab, arrows, interrupt and keyboard dismissal.
private struct TerminalKeyBar: View {
    @ObservedObject var session: TerminalSession
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 4) {
            ScrollView(.horizontal) {
                HStack(spacing: 0) {
                    TerminalKeycap(label: "CTRL", accessibilityLabel: "Control",
                                   active: session.stickyControl) { session.toggleStickyControl() }
                    TerminalKeycap(label: "ALT", accessibilityLabel: "Alt",
                                   active: session.stickyOption) { session.toggleStickyOption() }
                    TerminalKeycap(label: "ESC", accessibilityLabel: "Escape") { session.pressKey(.escape) }
                    TerminalKeycap(label: "TAB", accessibilityLabel: "Tab") { session.pressKey(.tab) }
                    TerminalKeycap(label: "←", accessibilityLabel: "Left arrow") { session.pressKey(.left) }
                    TerminalKeycap(label: "↑", accessibilityLabel: "Up arrow") { session.pressKey(.up) }
                    TerminalKeycap(label: "↓", accessibilityLabel: "Down arrow") { session.pressKey(.down) }
                    TerminalKeycap(label: "→", accessibilityLabel: "Right arrow") { session.pressKey(.right) }
                    TerminalKeycap(label: "^C", accessibilityLabel: "Interrupt") { session.sendInterrupt() }
                }
                .frame(minWidth: 9 * 44)
            }
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize)
            .disabled(!session.phase.isLive)
            .opacity(session.phase.isLive ? 1 : 0.45)
            .mask {
                LinearGradient(stops: [
                    .init(color: .black, location: 0.92), .init(color: .clear, location: 1)
                ], startPoint: .leading, endPoint: .trailing)
            }
            Rectangle()
                .fill(AngelPalette.border(scheme).opacity(0.55))
                .frame(width: 1, height: 23)
            TerminalKeycap(label: "HIDE", accessibilityLabel: "Hide keyboard") {
                session.requestDismissKeyboard()
            }
        }
        .celesteToolGlass()
        .padding(.horizontal, 20)
        .padding(.vertical, 6)
    }
}

/// Crisp pixel keycap with a 1px bevel, a lavender/gold sticky-modifier LED and
/// a light haptic click.
private struct TerminalKeycap: View {
    let label: String
    let accessibilityLabel: String
    var active: Bool = false
    let action: () -> Void

    @Environment(\.colorScheme) private var scheme

    private var keycapShape: RoundedRectangle {
        RoundedRectangle(cornerRadius: 3, style: .circular)
    }

    var body: some View {
        Button {
            AngelHaptics.tap()
            action()
        } label: {
            ZStack(alignment: .topTrailing) {
                Text(label)
                    .font(AngelFont.mono(size: 12, weight: .semibold))
                    .tracking(0.3)
                    .foregroundStyle(active ? AngelPalette.gold(scheme) : AngelPalette.pearl(scheme))
                    .frame(width: 44, height: 44)
                    .background {
                        keycapShape
                            .fill(
                                active
                                    ? AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.32 : 0.22)
                                    : AngelPalette.surface(scheme).opacity(scheme == .dark ? 0.42 : 0.72)
                            )
                            .overlay {
                                keycapShape.strokeBorder(
                                    active
                                        ? AngelPalette.gold(scheme)
                                        : AngelPalette.border(scheme).opacity(0.8),
                                    lineWidth: 1)
                            }
                            .overlay(alignment: .top) {
                                Rectangle()
                                    .fill(AngelPalette.bevelHighlight(scheme))
                                    .frame(height: 1)
                                    .padding(.horizontal, 2)
                                    .padding(.top, 1)
                            }
                            .padding(.horizontal, 2)
                            .padding(.vertical, 5)
                            .shadow(
                                color: active ? AngelPalette.lavender(scheme).opacity(0.6) : .clear,
                                radius: active ? 7 : 0)
                    }
                if active {
                    RoundedRectangle(cornerRadius: 1, style: .circular)
                        .fill(AngelPalette.gold(scheme))
                        .frame(width: 5, height: 5)
                        .shadow(color: AngelPalette.gold(scheme).opacity(0.85), radius: 3)
                        .padding(.top, 11)
                        .padding(.trailing, 9)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(PixelKeycapButtonStyle())
        .accessibilityLabel(accessibilityLabel)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

private struct PixelKeycapButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.92 : 1)
            .offset(y: configuration.isPressed ? 1 : 0)
            .opacity(configuration.isPressed ? 0.78 : 1)
            .animation(.easeOut(duration: 0.09), value: configuration.isPressed)
    }
}

private struct PixelBevelButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .offset(x: configuration.isPressed ? 1 : 0, y: configuration.isPressed ? 1 : 0)
            .opacity(configuration.isPressed ? 0.82 : 1)
            .animation(.easeOut(duration: 0.08), value: configuration.isPressed)
    }
}
#endif
