import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

// The composer follows the Apple Notes arrangement: the text input sits on
// top, and underneath it a separate floating dock of evenly spaced,
// icon-only tools rides just above the keyboard. Both surfaces wear crisp
// retro pixel angelcore chrome with a pixel-holofoil shimmer.

struct ChatComposer: View {
    @ObservedObject var store: ChatStore
    var focus: FocusState<Bool>.Binding
    var hasNewBelow: Bool = false
    var onJumpToLatest: () -> Void = {}
    @State private var selection: ModelRole?

    @Environment(\.colorScheme) private var colorScheme

    @State private var showPhotos = false
    @State private var pickerItems: [PhotosPickerItem] = []
    @State private var showFiles = false
    @State private var showCompactAlert = false
    @State private var compactInstructions = ""

    var body: some View {
        VStack(spacing: 10) {
            if let banner = store.banner {
                bannerView(banner)
            }
            if !store.transcript.approvals.isEmpty {
                ApprovalTray(approvals: store.transcript.approvals) { id, allow in
                    store.decide(id: id, allow: allow)
                }
            }
            if !store.transcript.queue.isEmpty {
                QueueTray(queue: store.transcript.queue) { id in
                    store.dropQueued(id: id)
                }
            }
            ConnectionStatusPill(phase: store.phase)
            inputCard
            toolCapsule
        }
        .padding(.horizontal, 14)
        .padding(.top, 8)
        .padding(.bottom, 6)
        .animation(.snappy(duration: 0.26), value: store.transcript.approvals.map(\.id))
        .animation(.snappy(duration: 0.26), value: store.transcript.queue.map(\.id))
        .animation(.snappy(duration: 0.24), value: store.banner?.id)
        .background(alignment: .bottom) { composerFade }
        .sheet(item: $selection) { role in
            ModelSelectionSheet(remote: store.remote, role: role, store: store)
        }
        .photosPicker(
            isPresented: $showPhotos,
            selection: $pickerItems,
            maxSelectionCount: 4,
            matching: .images)
        .onChange(of: pickerItems) { _, items in
            guard !items.isEmpty else { return }
            pickerItems = []
            Task { await loadPickedPhotos(items) }
        }
        .fileImporter(
            isPresented: $showFiles,
            allowedContentTypes: [.image, .pdf],
            allowsMultipleSelection: true
        ) { result in
            switch result {
            case .success(let urls):
                Task { await store.addFileURLs(urls) }
            case .failure(let error):
                store.showError(ChatError.describe(error))
            }
        }
        .alert("Compact Conversation", isPresented: $showCompactAlert) {
            TextField("Focus instructions (optional)", text: $compactInstructions)
            Button("Cancel", role: .cancel) {
                compactInstructions = ""
            }
            Button("Compact") {
                let instructions = compactInstructions.trimmingCharacters(in: .whitespacesAndNewlines)
                compactInstructions = ""
                store.compact(instructions: instructions)
            }
        } message: {
            Text("Celeste summarizes earlier messages into a checkpoint so the thread can keep going with a smaller context.")
        }
    }

    private func bannerView(_ banner: ChatBanner) -> some View {
        let retry: (() -> Void)? = store.canRetry ? { store.retry() } : nil
        return ChatBannerView(
            banner: banner,
            onDismiss: { store.dismissBanner() },
            onRetry: retry)
    }

    // MARK: Input card

    private var placeholder: String {
        store.isActiveTurn ? "Queue or steer a follow-up…" : "Message Celeste…"
    }

    private var inputCard: some View {
        let focused = focus.wrappedValue
        let shape = RoundedRectangle(cornerRadius: 26, style: .continuous)

        return VStack(alignment: .leading, spacing: 6) {
            if !store.staged.isEmpty || store.isPreparingAttachments {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(store.staged) { item in
                            StagedAttachmentChip(item: item) {
                                store.removeStaged(item.id)
                            }
                        }
                        if store.isPreparingAttachments {
                            ZStack {
                                RoundedRectangle(cornerRadius: 2, style: .circular)
                                    .fill(AngelPalette.recessed(colorScheme))
                                PixelSpinner(size: 16, color: AngelPalette.lavender(colorScheme))
                            }
                            .frame(width: 54, height: 54)
                            .overlay(
                                RoundedRectangle(cornerRadius: 2, style: .circular)
                                    .strokeBorder(AngelPalette.border(colorScheme), lineWidth: 1)
                            )
                            .padding(.top, 8)
                            .padding(.trailing, 8)
                        }
                    }
                    .padding(.top, 2)
                }
            }

            ChatInputRow(
                draftState: store.draftState,
                placeholder: placeholder,
                focus: focus,
                isConnected: store.isConnected,
                isActiveTurn: store.isActiveTurn,
                isPreparingAttachments: store.isPreparingAttachments,
                hasStaged: !store.staged.isEmpty,
                cancelling: store.transcript.cancelling,
                canCancel: store.canCancel,
                onSend: { interject in
                    focus.wrappedValue = false
                    Task { await store.send(interject: interject) }
                },
                onCancel: { store.cancel() }
            )
        }
        .padding(.leading, 12)
        .padding(.trailing, 6)
        .padding(.vertical, 5)
        .frame(maxWidth: .infinity)
        .background {
            PixelHolofoilOverlay(
                cornerRadius: 26,
                capsule: false,
                intensityScale: focused ? 0.52 : 0.42,
                animated: true
            )
            .clipShape(shape)
        }
        .glassEffect(.regular, in: shape)
    }

    // MARK: Tool dock

    private var toolCapsule: some View {
        HStack(spacing: 0) {
            attachMenu
            modelButton(.model)
            modelButton(.worker)
            policyMenu(
                "Permission",
                options: ChatPermissionOption.all, current: store.transcript.permission,
                onChange: store.setPermission)
            policyMenu(
                "Approval",
                options: ChatApprovalOption.all, current: store.transcript.approvalMode,
                onChange: store.setApproval)
            capsuleButton(
                glyph: .compress,
                label: "Compact conversation",
                disabled: !store.canUseThreadTools,
                caption: "COMPACT"
            ) {
                compactInstructions = ""
                showCompactAlert = true
            }
            if store.canRetry {
                capsuleButton(glyph: .refresh, label: "Retry last turn", disabled: false, caption: "RETRY") {
                    store.retry()
                }
            }
            if focus.wrappedValue && !hasNewBelow {
                capsuleButton(glyph: .keyboard, label: "Hide keyboard", disabled: false, caption: "HIDE") {
                    focus.wrappedValue = false
                }
            } else {
                capsuleButton(
                    glyph: .arrowDown,
                    label: "Jump to latest",
                    disabled: false,
                    badge: hasNewBelow,
                    caption: "LATEST"
                ) {
                    onJumpToLatest()
                }
            }
        }
        .frame(maxWidth: .infinity)
        .celesteToolGlass(animated: true)
    }

    private func toolIcon(
        _ glyph: PixelGlyph,
        tint: Color? = nil,
        badge: Bool = false,
        caption: String
    ) -> some View {
        VStack(spacing: 3) {
            PixelIcon(glyph: glyph, size: 16, color: tint ?? AngelPalette.pearl(colorScheme))
                .frame(height: 16)
                .overlay(alignment: .topTrailing) {
                    if badge {
                        Rectangle()
                            .fill(AngelPalette.gold(colorScheme))
                            .frame(width: 5, height: 5)
                            .overlay(
                                Rectangle()
                                    .strokeBorder(AngelPalette.surface(colorScheme), lineWidth: 1)
                            )
                            .offset(x: 4, y: -3)
                    }
                }
            Text(caption.uppercased())
                .font(AngelFont.mono(size: 8.5, weight: .semibold))
                .tracking(0.2)
                .foregroundStyle(AngelPalette.muted(colorScheme))
                .lineLimit(1)
                .minimumScaleFactor(0.65)
        }
        .frame(maxWidth: .infinity, minHeight: 44)
        .contentShape(Rectangle())
    }

    private func capsuleButton(
        glyph: PixelGlyph,
        label: String,
        disabled: Bool,
        badge: Bool = false,
        caption: String,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            toolIcon(glyph, badge: badge, caption: caption)
        }
        .buttonStyle(CapsuleToolButtonStyle())
        .disabled(disabled)
        .opacity(disabled ? 0.32 : 1)
        .accessibilityLabel(label)
    }

    private var attachMenu: some View {
        Menu {
            Button {
                showPhotos = true
            } label: {
                Label("Photo Library", systemImage: "photo.on.rectangle")
            }
            Button {
                showFiles = true
            } label: {
                Label("Choose File…", systemImage: "folder")
            }
        } label: {
            toolIcon(.paperclip, caption: "ATTACH")
        }
        .tint(.primary)
        .accessibilityLabel("Attach photo or file")
    }

    private func modelButton(_ role: ModelRole) -> some View {
        let options = store.transcript.options
        let model = role == .model ? options.model : options.worker?.model
        let reasoning = role == .model ? options.reasoning : options.worker?.reasoning
        let hasWorkers = (store.transcript.subagents?.running ?? 0) > 0
        return capsuleButton(
            glyph: role == .model ? .sliders : .workers,
            label: role.title,
            disabled: !store.canUseThreadTools,
            badge: role == .worker && hasWorkers,
            caption: role == .model ? "MAIN" : "WORKER"
        ) {
            selection = role
        }
        .accessibilityValue(model.map { "\($0), \(reasoning?.label ?? "Provider default")" } ?? "None")
    }

    private func policyMenu(
        _ title: String,
        options: [(value: String, label: String, symbol: String, detail: String)],
        current: String, onChange: @escaping (String) -> Void
    ) -> some View {
        let glyph: PixelGlyph = title == "Permission" ? .shield : .lock
        return Menu {
            Section(title) {
                Picker(title, selection: Binding(get: { current }, set: onChange)) {
                    ForEach(options, id: \.value) { option in
                        Label(option.label, systemImage: option.symbol).tag(option.value)
                    }
                }
                .pickerStyle(.inline)
            }
        } label: {
            toolIcon(glyph, caption: policyCaption(current))
        }
        .tint(.primary)
        .disabled(!store.canUseThreadTools)
        .opacity(store.canUseThreadTools ? 1 : 0.32)
        .accessibilityLabel(title)
        .accessibilityValue(options.first { $0.value == current }?.label ?? current)
    }

    private func policyCaption(_ current: String) -> String {
        switch current {
        case "read_only": return "READ"
        case "auto_review": return "AUTO"
        default: return current
        }
    }

    // MARK: Backdrop fade

    /// Fades scrolling transcript content into the system background behind
    /// the composer so the glass controls stay legible over busy content.
    private var composerFade: some View {
        Rectangle()
            .fill(.background)
            .mask(
                LinearGradient(
                    stops: [
                        .init(color: .clear, location: 0),
                        .init(color: .black.opacity(0.62), location: 0.30),
                        .init(color: .black.opacity(0.94), location: 0.72),
                        .init(color: .black, location: 1),
                    ],
                    startPoint: .top,
                    endPoint: .bottom)
            )
            .ignoresSafeArea(edges: .bottom)
            .allowsHitTesting(false)
    }

    // MARK: Photos

    private func loadPickedPhotos(_ items: [PhotosPickerItem]) async {
        store.beginPreparingAttachments()
        defer { store.endPreparingAttachments() }
        for item in items {
            do {
                if let data = try await item.loadTransferable(type: Data.self) {
                    store.addImageData(data)
                }
            } catch {
                store.showError("Couldn't load that photo: \(ChatError.describe(error))")
            }
        }
    }
}

// MARK: - Staged attachments

struct StagedAttachmentChip: View {
    let item: StagedAttachment
    let onRemove: () -> Void
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        ZStack(alignment: .topTrailing) {
            if item.attachment.isImage, let image = ChatImageCache.image(for: item.attachment) {
                Image(platformImage: image)
                    .resizable()
                    .scaledToFill()
                    .frame(width: 54, height: 54)
                    .clipShape(RoundedRectangle(cornerRadius: 2, style: .circular))
                    .overlay(
                        RoundedRectangle(cornerRadius: 2, style: .circular)
                            .strokeBorder(AngelPalette.border(colorScheme), lineWidth: 1)
                    )
            } else {
                VStack(spacing: 3) {
                    PixelIcon(
                        glyph: .file,
                        size: 16,
                        color: item.attachment.isPDF
                            ? AngelPalette.rose(colorScheme)
                            : AngelPalette.lavender(colorScheme)
                    )
                    Text(item.attachment.displayName)
                        .font(AngelFont.mono(size: 8.5, weight: .medium))
                        .foregroundStyle(AngelPalette.pearl(colorScheme))
                        .lineLimit(1)
                        .padding(.horizontal, 4)
                }
                .frame(width: 54, height: 54)
                .background(
                    RoundedRectangle(cornerRadius: 2, style: .circular)
                        .fill(AngelPalette.recessed(colorScheme))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 2, style: .circular)
                        .strokeBorder(AngelPalette.border(colorScheme), lineWidth: 1)
                )
            }

            Button {
                AngelHaptics.tap()
                onRemove()
            } label: {
                PixelIcon(glyph: .cross, size: 8, color: AngelPalette.pearl(colorScheme))
                    .frame(width: 16, height: 16)
                    .background(
                        RoundedRectangle(cornerRadius: 2, style: .circular)
                            .fill(AngelPalette.surface(colorScheme))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 2, style: .circular)
                            .strokeBorder(AngelPalette.crimson(colorScheme), lineWidth: 1)
                    )
                    .frame(width: 28, height: 28)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .offset(x: 8, y: -8)
            .accessibilityLabel("Remove \(item.attachment.displayName)")
        }
        .padding(.top, 8)
        .padding(.trailing, 8)
    }
}

// MARK: - Tool button style

struct CapsuleToolButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.90 : 1)
            .offset(y: configuration.isPressed ? 1 : 0)
            .opacity(configuration.isPressed ? 0.62 : 1)
            .animation(.easeOut(duration: 0.08), value: configuration.isPressed)
    }
}

/// Crisp pixel press feedback for beveled composer / tray action buttons.
struct ChatPixelPressButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.94 : 1)
            .offset(x: configuration.isPressed ? 1 : 0, y: configuration.isPressed ? 1 : 0)
            .opacity(configuration.isPressed ? 0.8 : 1)
            .animation(.easeOut(duration: 0.08), value: configuration.isPressed)
    }
}

// MARK: - Liquid Glass + Pixel Holofoil dock

private struct CelesteToolGlassModifier: ViewModifier {
    var cornerRadius: CGFloat = 27
    var animated: Bool = true

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, 10)
            .frame(height: 54)
            .background {
                PixelHolofoilOverlay(
                    cornerRadius: cornerRadius,
                    capsule: true,
                    intensityScale: 0.85,
                    animated: animated
                )
                .clipShape(.capsule)
            }
            .glassEffect(.regular, in: .capsule)
    }
}

extension View {
    /// Shared floating Liquid Glass capsule with Bayer-dithered pixel holofoil
    /// inside the glass.
    func celesteToolGlass(cornerRadius: CGFloat = 27, animated: Bool = true) -> some View {
        modifier(CelesteToolGlassModifier(cornerRadius: cornerRadius, animated: animated))
    }
}

/// Isolated input row observing only `ChatDraftState` so each keystroke updates
/// just the `TextField` and action buttons instead of re-evaluating `ChatView`
/// or the floating Liquid Glass chrome.
private struct ChatInputRow: View {
    @ObservedObject var draftState: ChatDraftState
    let placeholder: String
    var focus: FocusState<Bool>.Binding
    let isConnected: Bool
    let isActiveTurn: Bool
    let isPreparingAttachments: Bool
    let hasStaged: Bool
    let cancelling: Bool
    let canCancel: Bool
    let onSend: (Bool) -> Void
    let onCancel: () -> Void
    @Environment(\.colorScheme) private var colorScheme

    private var hasContent: Bool {
        !draftState.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || hasStaged
    }

    private var canSend: Bool {
        isConnected && !isPreparingAttachments && hasContent
    }

    var body: some View {
        HStack(alignment: .center, spacing: 8) {
            TextField(placeholder, text: $draftState.text, axis: .vertical)
                .font(AngelFont.body(.body))
                .foregroundStyle(.primary)
                .tint(AngelPalette.lavender(colorScheme))
                .lineLimit(1...6)
                .focused(focus)
                .padding(.vertical, 9)
                .padding(.leading, 4)
                #if os(iOS)
                .textInputAutocapitalization(.sentences)
                .keyboardType(.default)
                #endif

            HStack(spacing: 6) {
                if isActiveTurn {
                    if hasContent {
                        steerButton
                        sendButton(queuing: true)
                    }
                    stopButton
                } else {
                    sendButton(queuing: false)
                }
            }
            .padding(.bottom, 1)
        }
    }

    private func sendButton(queuing: Bool) -> some View {
        Button {
            AngelHaptics.tap()
            onSend(false)
        } label: {
            PixelIcon(glyph: .arrowUp, size: 14, color: .white)
                .frame(width: 22, height: 22)
        }
        .buttonStyle(.glassProminent)
        .buttonBorderShape(.circle)
        .controlSize(.regular)
        .tint(queuing ? AngelPalette.gold(colorScheme) : AngelPalette.lavender(colorScheme))
        .disabled(!canSend)
        .accessibilityLabel(queuing ? "Queue message" : "Send message")
    }

    private var steerButton: some View {
        Button {
            AngelHaptics.tap()
            onSend(true)
        } label: {
            PixelIcon(glyph: .bolt, size: 14, color: AngelPalette.gold(colorScheme))
                .frame(width: 22, height: 22)
        }
        .buttonStyle(.glass)
        .buttonBorderShape(.circle)
        .controlSize(.regular)
        .tint(AngelPalette.gold(colorScheme))
        .disabled(!canSend)
        .accessibilityLabel("Steer now")
    }

    private var stopButton: some View {
        Button {
            AngelHaptics.tap()
            onCancel()
        } label: {
            Group {
                if cancelling {
                    PixelSpinner(size: 13, color: AngelPalette.crimson(colorScheme))
                } else {
                    PixelIcon(glyph: .stop, size: 13, color: AngelPalette.crimson(colorScheme))
                }
            }
            .frame(width: 22, height: 22)
        }
        .buttonStyle(.glass)
        .buttonBorderShape(.circle)
        .controlSize(.regular)
        .tint(AngelPalette.crimson(colorScheme))
        .disabled(!canCancel)
        .accessibilityLabel(cancelling ? "Stopping" : "Stop response")
    }
}
