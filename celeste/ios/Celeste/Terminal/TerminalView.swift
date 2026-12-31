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

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            TerminalSurfaceView(session: session) { scrolledUp in
                if isScrolledUp != scrolledUp { isScrolledUp = scrolledUp }
            }
            .background(Color(uiColor: TerminalTheme.background))

            overlay

            if isScrolledUp, session.phase.isLive {
                Button {
                    session.requestScrollToBottom()
                } label: {
                    Label("Jump to Latest", systemImage: "arrow.down.to.line")
                        .font(.system(.caption, design: .rounded).weight(.semibold))
                }
                .buttonStyle(.glass)
                .controlSize(.small)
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
    }

    @ViewBuilder private var overlay: some View {
        switch session.phase {
        case .idle, .connecting:
            connectingOverlay
        case .live:
            EmptyView()
        case .exited(let exit):
            statusCard(
                icon: "terminal",
                title: "Shell Exited",
                message: exit.summary,
                actionTitle: "New Session")
        case .failed(let message):
            statusCard(
                icon: "exclamationmark.triangle",
                title: "Terminal Error",
                message: message,
                actionTitle: "Try Again")
        case .ended(let message):
            statusCard(
                icon: "wifi.slash",
                title: "Connection Closed",
                message: message,
                actionTitle: "Reconnect")
        }
    }

    private var connectingOverlay: some View {
        ZStack {
            Color(uiColor: TerminalTheme.background)
            VStack(spacing: 14) {
                ProgressView()
                    .controlSize(.large)
                    .tint(Color(uiColor: TerminalTheme.foreground))
                HStack(spacing: 6) {
                    Image(systemName: "sparkles")
                    Text("Starting shell…")
                }
                .font(.system(.subheadline, design: .rounded))
                .foregroundStyle(Color(uiColor: TerminalTheme.foreground).opacity(0.72))
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Starting shell")
    }

    private func statusCard(
        icon: String,
        title: String,
        message: String,
        actionTitle: String
    ) -> some View {
        ZStack {
            Color.black.opacity(0.32)
            VStack(spacing: 12) {
                Image(systemName: icon)
                    .font(.system(size: 28, weight: .semibold))
                    .symbolRenderingMode(.hierarchical)
                    .foregroundStyle(.tint)
                    .accessibilityHidden(true)
                Text(title)
                    .font(.system(.headline, design: .rounded).weight(.semibold))
                Text(message)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                Button {
                    session.reconnect()
                } label: {
                    Label(actionTitle, systemImage: "arrow.clockwise")
                        .font(.system(.subheadline, design: .rounded).weight(.semibold))
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.glassProminent)
                .controlSize(.large)
                .padding(.top, 4)
            }
            .padding(22)
            .frame(maxWidth: 320)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: 24, style: .continuous)
                    .strokeBorder(.primary.opacity(0.08), lineWidth: 1)
            }
            .shadow(color: .black.opacity(0.18), radius: 24, y: 10)
            .padding(24)
        }
        .transition(.opacity)
    }
}

/// Keys that are awkward or impossible on the software keyboard: sticky
/// modifiers, Escape, Tab, arrows, interrupt and keyboard dismissal.
private struct TerminalKeyBar: View {
    @ObservedObject var session: TerminalSession

    var body: some View {
        HStack(spacing: 4) {
            ScrollView(.horizontal) {
                HStack(spacing: 0) {
                    key("control", "Control", active: session.stickyControl) { session.toggleStickyControl() }
                    key("option", "Alt", active: session.stickyOption) { session.toggleStickyOption() }
                    key("escape", "Escape") { session.pressKey(.escape) }
                    key("arrow.right.to.line", "Tab") { session.pressKey(.tab) }
                    key("arrow.left", "Left arrow") { session.pressKey(.left) }
                    key("arrow.up", "Up arrow") { session.pressKey(.up) }
                    key("arrow.down", "Down arrow") { session.pressKey(.down) }
                    key("arrow.right", "Right arrow") { session.pressKey(.right) }
                    key("stop.circle", "Interrupt") { session.sendInterrupt() }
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
            Divider().frame(height: 23)
            key("keyboard.chevron.compact.down", "Hide keyboard") { session.requestDismissKeyboard() }
        }
        .celesteToolGlass()
        .padding(.horizontal, 20)
        .padding(.vertical, 6)
    }

    private func key(_ symbol: String, _ label: String, active: Bool = false,
                     action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 19, weight: .medium))
                .foregroundStyle(active ? Color.accentColor : Color.primary)
                .frame(width: 44, height: 44)
                .background { if active { Circle().fill(.tint.opacity(0.19)) } }
                .contentShape(Rectangle())
        }
        .buttonStyle(CapsuleToolButtonStyle())
        .accessibilityLabel(label)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}
#endif
