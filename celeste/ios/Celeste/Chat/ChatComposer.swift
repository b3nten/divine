import Metal
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

// The composer follows the Apple Notes arrangement: the text input sits on
// top, and underneath it a separate floating capsule of six evenly spaced,
// icon-only tools rides just above the keyboard. Both surfaces use native
// Liquid Glass; the capsule also carries a subtle Metal aurora overlay.

struct ChatComposer: View {
    @ObservedObject var store: ChatStore
    var focus: FocusState<Bool>.Binding
    var hasNewBelow: Bool = false
    var onJumpToLatest: () -> Void = {}
    var onShowModelDetails: () -> Void = {}

    @Environment(\.colorScheme) private var colorScheme

    @State private var showPhotos = false
    @State private var pickerItems: [PhotosPickerItem] = []
    @State private var showFiles = false
    @State private var showCompactAlert = false
    @State private var compactInstructions = ""

    var body: some View {
        VStack(spacing: 10) {
            if let banner = store.banner {
                ChatBannerView(banner: banner) { store.dismissBanner() }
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

    // MARK: Input card

    private var placeholder: String {
        store.isActiveTurn ? "Queue or steer a follow-up…" : "Message Celeste…"
    }

    private var hasContent: Bool {
        !store.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !store.staged.isEmpty
    }

    private var inputCard: some View {
        VStack(alignment: .leading, spacing: 6) {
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
                                RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    .fill(Color.primary.opacity(0.055))
                                ProgressView().controlSize(.small)
                            }
                            .frame(width: 54, height: 54)
                            .padding(.top, 8)
                            .padding(.trailing, 8)
                        }
                    }
                    .padding(.top, 2)
                }
            }

            HStack(alignment: .center, spacing: 8) {
                TextField(placeholder, text: $store.draft, axis: .vertical)
                    .font(.system(.body, design: .rounded))
                    .lineLimit(1...6)
                    .focused(focus)
                    .padding(.vertical, 9)
                    .padding(.leading, 4)
                    #if os(iOS)
                    .textInputAutocapitalization(.sentences)
                    .keyboardType(.default)
                    #endif

                trailingControls
            }
        }
        .padding(.leading, 12)
        .padding(.trailing, 6)
        .padding(.vertical, 5)
        .glassEffect(.regular, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
    }

    @ViewBuilder
    private var trailingControls: some View {
        HStack(spacing: 6) {
            if store.isActiveTurn {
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

    private func sendButton(queuing: Bool) -> some View {
        Button {
            Task { await store.send(interject: false) }
        } label: {
            Image(systemName: "arrow.up")
                .font(.system(size: 16, weight: .bold))
                .frame(width: 22, height: 22)
        }
        .buttonStyle(.glassProminent)
        .buttonBorderShape(.circle)
        .controlSize(.regular)
        .tint(.accentColor)
        .disabled(!store.canSend)
        .accessibilityLabel(queuing ? "Queue message" : "Send message")
    }

    private var steerButton: some View {
        Button {
            Task { await store.send(interject: true) }
        } label: {
            Image(systemName: "bolt.fill")
                .font(.system(size: 13, weight: .bold))
                .frame(width: 18, height: 18)
        }
        .buttonStyle(.glass)
        .buttonBorderShape(.circle)
        .controlSize(.regular)
        .tint(.orange)
        .disabled(!store.canSend)
        .accessibilityLabel("Steer now")
    }

    private var stopButton: some View {
        Button {
            store.cancel()
        } label: {
            Group {
                if store.transcript.cancelling {
                    ProgressView().controlSize(.small)
                } else {
                    Image(systemName: "stop.fill")
                        .font(.system(size: 14, weight: .bold))
                }
            }
            .frame(width: 22, height: 22)
        }
        .buttonStyle(.glass)
        .buttonBorderShape(.circle)
        .controlSize(.large)
        .disabled(!store.canCancel)
        .accessibilityLabel(store.transcript.cancelling ? "Stopping" : "Stop response")
    }

    // MARK: Tool capsule

    private var toolCapsule: some View {
        HStack(spacing: 0) {
            attachMenu
            capsuleButton(
                symbol: "slider.horizontal.3",
                label: "Model details",
                disabled: false
            ) {
                onShowModelDetails()
            }
            modeMenu
            capsuleButton(
                symbol: "rectangle.compress.vertical",
                label: "Compact conversation",
                disabled: !store.canUseThreadTools
            ) {
                compactInstructions = ""
                showCompactAlert = true
            }
            if store.canRetry {
                capsuleButton(symbol: "arrow.clockwise", label: "Retry last turn", disabled: false) {
                    store.retry()
                }
            } else {
                capsuleButton(symbol: "chevron.left.forwardslash.chevron.right", label: "Insert code block", disabled: false) {
                    if !store.draft.isEmpty { store.draft.append("\n") }
                    store.draft.append("```\n")
                    focus.wrappedValue = true
                }
            }
            if focus.wrappedValue && !hasNewBelow {
                capsuleButton(symbol: "keyboard.chevron.compact.down", label: "Hide keyboard", disabled: false) {
                    focus.wrappedValue = false
                }
            } else {
                capsuleButton(symbol: "arrow.down.to.line", label: "Jump to latest", disabled: false, badge: hasNewBelow) {
                    onJumpToLatest()
                }
            }
        }
        .celesteToolGlass()
        .padding(.horizontal, 6)
    }

    private func toolIcon(_ symbol: String, badge: Bool = false) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 20, weight: .medium))
            .foregroundStyle(.primary)
            .overlay(alignment: .topTrailing) {
                if badge {
                    Circle()
                        .fill(Color.accentColor)
                        .frame(width: 7, height: 7)
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.85), lineWidth: 1))
                        .offset(x: 5, y: -3)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(Rectangle())
    }

    private func capsuleButton(
        symbol: String,
        label: String,
        disabled: Bool,
        badge: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            toolIcon(symbol, badge: badge)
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
            toolIcon("paperclip")
        }
        .tint(.primary)
        .accessibilityLabel("Attach photo or file")
    }

    private var modeMenu: some View {
        Menu {
            Section("Permission") {
                ForEach(ChatPermissionOption.all, id: \.value) { option in
                    Button {
                        store.setPermission(option.value)
                    } label: {
                        Label(
                            option.label + (store.transcript.permission == option.value ? "  ✓" : ""),
                            systemImage: option.symbol)
                    }
                }
            }
            Section("Approval") {
                ForEach(ChatApprovalOption.all, id: \.value) { option in
                    Button {
                        store.setApproval(option.value)
                    } label: {
                        Label(
                            option.label + (store.transcript.approvalMode == option.value ? "  ✓" : ""),
                            systemImage: option.symbol)
                    }
                }
            }
        } label: {
            toolIcon("checkmark.shield")
        }
        .tint(.primary)
        .disabled(!store.canUseThreadTools)
        .opacity(store.canUseThreadTools ? 1 : 0.32)
        .accessibilityLabel(
            "Permission \(ChatPermissionOption.label(store.transcript.permission)), approval \(ChatApprovalOption.label(store.transcript.approvalMode))")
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

    var body: some View {
        ZStack(alignment: .topTrailing) {
            if item.attachment.isImage, let image = ChatImageCache.image(for: item.attachment) {
                Image(platformImage: image)
                    .resizable()
                    .scaledToFill()
                    .frame(width: 54, height: 54)
                    .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(Color.primary.opacity(0.08), lineWidth: 0.7)
                    )
            } else {
                VStack(spacing: 3) {
                    Image(systemName: item.attachment.isPDF ? "doc.richtext" : "doc")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(Color.accentColor)
                    Text(item.attachment.displayName)
                        .font(.system(size: 9, weight: .medium, design: .rounded))
                        .lineLimit(1)
                        .padding(.horizontal, 4)
                }
                .frame(width: 54, height: 54)
                .background(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(Color.primary.opacity(0.06))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.7)
                )
            }

            Button(action: onRemove) {
                Image(systemName: "xmark")
                    .font(.system(size: 9, weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: 18, height: 18)
                    .background(Circle().fill(Color.black.opacity(0.62)))
                    .overlay(Circle().strokeBorder(Color.white.opacity(0.35), lineWidth: 0.5))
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
            .scaleEffect(configuration.isPressed ? 0.84 : 1)
            .opacity(configuration.isPressed ? 0.55 : 1)
            .animation(.spring(response: 0.24, dampingFraction: 0.68), value: configuration.isPressed)
    }
}

// MARK: - Metal aurora overlay

extension View {
    /// Shared floating accessory for the chat composer and terminal keyboard.
    func celesteToolGlass() -> some View {
        padding(.horizontal, 10)
            .frame(height: 54)
            .background { ComposerAuroraOverlay().clipShape(.capsule) }
            .glassEffect(.regular, in: .capsule)
    }
}

/// The SwiftUI shader bridge. If the `.metal` source hasn't been wired into
/// the target yet, `makeDefaultLibrary()` lacks `celesteAurora` and the
/// overlay is skipped entirely, leaving the plain Liquid Glass capsule.
enum CelesteShaderSupport {
    static let isAvailable: Bool = {
        guard let device = MTLCreateSystemDefaultDevice(),
              let library = device.makeDefaultLibrary()
        else { return false }
        return library.functionNames.contains("celesteAurora")
    }()
}

struct ComposerAuroraOverlay: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if CelesteShaderSupport.isAvailable {
            TimelineView(.animation(minimumInterval: 1.0 / 24.0, paused: reduceMotion)) { context in
                GeometryReader { geometry in
                    let time = context.date.timeIntervalSinceReferenceDate
                        .truncatingRemainder(dividingBy: 300)
                    Capsule(style: .continuous)
                        .fill(Color.white)
                        .colorEffect(
                            ShaderLibrary.celesteAurora(
                                .float2(geometry.size.width, geometry.size.height),
                                .float(Float(time)),
                                .color(HaloMood.tool.palette.base),
                                .color(HaloMood.streaming.palette.base),
                                .float(colorScheme == .dark ? 1.0 : 0.72)
                            )
                        )
                }
            }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }
}
