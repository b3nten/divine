import SwiftUI
#if os(iOS)
import VisionKit
#endif

struct PairView: View {
    let connect: (Remote, String) -> Void
    @State private var code = ""
    @State private var scan = false
    @State private var pairing = false
    @State private var error: String?
    @FocusState private var editing: Bool
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ScrollView {
            VStack(spacing: 22) {
                header
                linkCard
                pairingControls
                if pairing {
                    HStack(spacing: 8) {
                        PixelSpinner(size: 16)
                        Text("CONNECTING…")
                            .font(AngelFont.tag(10.5))
                            .tracking(1.0)
                            .foregroundStyle(AngelPalette.lavender(scheme))
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel(Text("Connecting…"))
                }
                if let error {
                    errorRow(error)
                }
                securityNote
            }
            .frame(maxWidth: 440)
            .padding(.horizontal, 22)
            .padding(.vertical, 28)
            .frame(maxWidth: .infinity)
        }
        .defaultScrollAnchor(.center, for: .alignment)
        .scrollDismissesKeyboard(.interactively)
        .background {
            AngelicSkyBackdrop()
        }
        #if os(iOS)
        .sheet(isPresented: $scan) {
            NavigationStack {
                Scanner { result in
                    scan = false
                    guard let result else {
                        error = "Camera unavailable. Check camera access in Settings or paste the code instead."
                        return
                    }
                    code = result
                    pair()
                }
                .ignoresSafeArea().navigationTitle("Scan your Celeste code").navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { scan = false } } }
            }
        }
        #endif
    }

    // MARK: - Header

    private var header: some View {
        VStack(spacing: 14) {
            HStack(spacing: 16) {
                PixelIcon(glyph: .star4, size: 14, color: AngelPalette.gold(scheme))
                bobbingEmblem
                PixelIcon(glyph: .star4, size: 11, color: AngelPalette.rose(scheme))
            }
            VStack(spacing: 6) {
                Text("CELESTE")
                    .font(AngelFont.display(.title, weight: .bold))
                    .tracking(2.5)
                    .foregroundStyle(AngelPalette.pearl(scheme))
                Text("✦ REMOTE COMPANION // TAILSCALE ✦")
                    .font(AngelFont.tag(11))
                    .tracking(1.2)
                    .foregroundStyle(AngelPalette.lavender(scheme))
                    .multilineTextAlignment(.center)
            }
        }
        .padding(.bottom, 4)
    }

    private var bobbingEmblem: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 4.0, paused: reduceMotion)) { context in
            let frame = reduceMotion
                ? 0
                : Int(context.date.timeIntervalSinceReferenceDate * 4.0) % 4
            let offsets: [CGFloat] = [0, -3, -5, -3]
            emblemFrame.offset(y: offsets[frame])
        }
        .accessibilityHidden(true)
    }

    private var emblemFrame: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .circular)
        let fill = scheme == .dark
            ? Color(red: 0.17, green: 0.09, blue: 0.31)
            : Color(red: 0.36, green: 0.20, blue: 0.56)
        return ZStack {
            shape
                .fill(AngelPalette.pixelShadow(scheme))
                .offset(x: 4, y: 4)
            shape.fill(fill)
            Image("Orbit")
                .resizable()
                .interpolation(.none)
                .scaledToFit()
                .frame(width: 82, height: 82)
                .clipShape(RoundedRectangle(cornerRadius: 4, style: .circular))
        }
        .frame(width: 108, height: 108)
        .overlay {
            shape.strokeBorder(AngelPalette.lavender(scheme).opacity(0.85), lineWidth: 2)
        }
        .overlay(alignment: .top) {
            Rectangle()
                .fill(AngelPalette.bevelHighlight(scheme))
                .frame(height: 1)
                .padding(.horizontal, 8)
                .padding(.top, 2)
        }
        .overlay(alignment: .bottomTrailing) {
            PixelIcon(glyph: .star4, size: 12, color: AngelPalette.gold(scheme))
                .padding(9)
        }
    }

    // MARK: - Terminal card

    private var linkCard: some View {
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                PixelIcon(glyph: .star4, size: 9, color: AngelPalette.gold(scheme))
                Text("LINK HOST")
                    .font(AngelFont.tag(9.5))
                    .tracking(1.1)
                    .foregroundStyle(AngelPalette.lavender(scheme))
                Spacer(minLength: 6)
                HStack(spacing: 4) {
                    Rectangle()
                        .fill(pairing ? AngelPalette.gold(scheme) : AngelPalette.mint(scheme))
                        .frame(width: 6, height: 6)
                    Text(pairing ? "SYNCING" : "READY")
                        .font(AngelFont.tag(9.5))
                        .tracking(0.6)
                        .foregroundStyle(pairing ? AngelPalette.gold(scheme) : AngelPalette.mint(scheme))
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(AngelPalette.recessed(scheme))
            Rectangle()
                .fill(AngelPalette.border(scheme).opacity(0.65))
                .frame(height: 1)
            VStack(alignment: .leading, spacing: 12) {
                instructionRow(
                    glyph: .antenna,
                    text: "Connect both devices to Tailscale.",
                    color: AngelPalette.cerulean(scheme)
                )
                instructionRow(
                    glyph: .terminal,
                    text: "On your computer, run:",
                    color: AngelPalette.lavender(scheme)
                )
                commandRow
            }
            .padding(14)
        }
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .circular))
        .pixelPanel(
            fill: AngelPalette.surface(scheme).opacity(0.94),
            border: AngelPalette.lavender(scheme).opacity(0.65),
            corner: 6,
            shadowOffset: 4
        )
    }

    private func instructionRow(glyph: PixelGlyph, text: String, color: Color) -> some View {
        HStack(alignment: .top, spacing: 9) {
            PixelIcon(glyph: glyph, size: 13, color: color)
            Text(text)
                .font(AngelFont.body(.subheadline))
                .foregroundStyle(AngelPalette.pearl(scheme))
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
    }

    private var commandRow: some View {
        HStack(spacing: 8) {
            Text("$")
                .font(AngelFont.mono(.callout, weight: .bold))
                .foregroundStyle(AngelPalette.gold(scheme))
            Text("celeste remote up")
                .font(AngelFont.mono(.callout, weight: .semibold))
                .foregroundStyle(AngelPalette.pearl(scheme))
                .textSelection(.enabled)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
            Spacer(minLength: 6)
            #if os(iOS)
            Button {
                UIPasteboard.general.string = "celeste remote up"
                AngelHaptics.tap()
            } label: {
                HStack(spacing: 4) {
                    PixelIcon(glyph: .copy, size: 10, color: AngelPalette.lavender(scheme))
                    Text("COPY")
                        .font(AngelFont.tag(9))
                        .tracking(0.5)
                        .foregroundStyle(AngelPalette.lavender(scheme))
                }
                .padding(.horizontal, 6)
                .padding(.vertical, 4)
                .background(
                    RoundedRectangle(cornerRadius: 2, style: .circular)
                        .fill(AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.14 : 0.09))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 2, style: .circular)
                        .strokeBorder(AngelPalette.lavender(scheme).opacity(0.4), lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("Copy command"))
            #endif
        }
        .padding(.horizontal, 10)
        .frame(minHeight: 44)
        .background(
            RoundedRectangle(cornerRadius: 4, style: .circular)
                .fill(AngelPalette.recessed(scheme))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 4, style: .circular)
                .strokeBorder(AngelPalette.border(scheme), lineWidth: 1)
        )
    }

    // MARK: - Pairing controls

    private var pairingControls: some View {
        VStack(spacing: 12) {
            #if os(iOS)
            if DataScannerViewController.isSupported {
                Button { scan = true } label: {
                    HStack(spacing: 8) {
                        PixelIcon(glyph: .search, size: 12)
                        Text("SCAN QR CODE")
                            .tracking(1.0)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(LibraryPixelButtonStyle(prominent: true))
                .accessibilityLabel(Text("Scan pairing code"))
            }
            #endif
            HStack(spacing: 8) {
                PixelIcon(glyph: .lock, size: 13, color: AngelPalette.lavender(scheme))
                SecureField("Paste pairing code", text: $code)
                    .font(AngelFont.mono(.callout))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .focused($editing)
                    .onSubmit(pair)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.go)
                    #endif
                Button { pair() } label: {
                    HStack(spacing: 5) {
                        Text("CONNECT")
                            .tracking(0.6)
                        PixelIcon(glyph: .chevronRight, size: 9)
                    }
                }
                .buttonStyle(LibraryPixelButtonStyle(prominent: true, compact: true))
                .disabled(code.isEmpty)
                .accessibilityLabel(Text("Connect"))
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .pixelPanel(
                fill: AngelPalette.surface(scheme).opacity(0.94),
                border: AngelPalette.lavender(scheme).opacity(code.isEmpty ? 0.35 : 0.7),
                corner: 4,
                shadowOffset: 3
            )
        }
        .disabled(pairing)
    }

    private func errorRow(_ message: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            PixelIcon(glyph: .warning, size: 14, color: AngelPalette.crimson(scheme))
            Text(message)
                .font(AngelFont.body(.footnote))
                .foregroundStyle(AngelPalette.crimson(scheme))
                .fixedSize(horizontal: false, vertical: true)
                .multilineTextAlignmentLeading()
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .pixelPanel(
            fill: AngelPalette.surface(scheme).opacity(0.94),
            border: AngelPalette.crimson(scheme).opacity(0.55),
            corner: 4,
            shadowOffset: 2
        )
    }

    private var securityNote: some View {
        HStack(alignment: .top, spacing: 7) {
            PixelIcon(glyph: .lock, size: 11, color: AngelPalette.gold(scheme))
            Text("Only pair with your own computer. This gives the app full shell access.")
                .font(AngelFont.mono(.caption2))
                .foregroundStyle(AngelPalette.muted(scheme))
                .fixedSize(horizontal: false, vertical: true)
                .multilineTextAlignmentLeading()
        }
        .padding(.horizontal, 8)
    }

    // MARK: - Pairing

    private func pair() {
        guard !pairing else { return }
        editing = false
        error = nil
        pairing = true
        let value = code
        Task {
            defer { pairing = false }
            do {
                let remote = Remote(try Pairing(value))
                do {
                    let _: [Workspace] = try await remote.get("/v3/workspaces")
                    connect(remote, value)
                } catch {
                    remote.disconnect()
                    throw error
                }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}

#if os(iOS)
private struct Scanner: UIViewControllerRepresentable {
    let receive: (String?) -> Void
    func makeCoordinator() -> Coordinator { Coordinator(receive) }
    func makeUIViewController(context: Context) -> DataScannerViewController {
        let view = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])])
        view.delegate = context.coordinator
        Task { @MainActor in
            do { try view.startScanning() } catch { context.coordinator.finish(nil) }
        }
        return view
    }
    func updateUIViewController(_ controller: DataScannerViewController, context: Context) {}
    static func dismantleUIViewController(_ controller: DataScannerViewController, coordinator: Coordinator) {
        controller.stopScanning()
    }

    @MainActor final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private var receive: ((String?) -> Void)?
        init(_ receive: @escaping (String?) -> Void) { self.receive = receive }
        func finish(_ code: String?) {
            receive?(code)
            receive = nil
        }
        func dataScanner(_ scanner: DataScannerViewController, didAdd addedItems: [RecognizedItem], allItems: [RecognizedItem]) {
            for case .barcode(let qr) in addedItems {
                if let code = qr.payloadStringValue, code.hasPrefix("celeste1 ") {
                    scanner.stopScanning()
                    finish(code)
                    break
                }
            }
        }
        func dataScanner(_ scanner: DataScannerViewController, becameUnavailableWithError error: DataScannerViewController.ScanningUnavailable) {
            finish(nil)
        }
    }
}
#endif
