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

    var body: some View {
        ScrollView {
            VStack(spacing: 24) {
                VStack(spacing: 12) {
                    Image("Orbit").resizable().scaledToFit().frame(width: 100, height: 100)
                        .clipShape(.rect(cornerRadius: 25, style: .continuous))
                        .shadow(color: .indigo.opacity(0.32), radius: 24, y: 10)
                        .padding(.bottom, 10).accessibilityHidden(true)
                    Text("Celeste").font(.system(size: 40, weight: .bold, design: .rounded))
                    Text("Bring your workspace with you.").foregroundStyle(.secondary)
                }
                VStack(alignment: .leading, spacing: 16) {
                    Label("Connect both devices to Tailscale.", systemImage: "point.3.connected.trianglepath.dotted")
                    Label("On your computer, run:", systemImage: "terminal")
                    HStack {
                        Text("celeste remote up").font(.body.monospaced()).textSelection(.enabled)
                        Spacer()
                        #if os(iOS)
                        Button("Copy command", systemImage: "doc.on.doc") {
                            UIPasteboard.general.string = "celeste remote up"
                        }.labelStyle(.iconOnly)
                        #endif
                    }
                    .padding(.horizontal).frame(minHeight: 50)
                    .background(.quaternary, in: .rect(cornerRadius: 15))
                }
                .labelStyle(.titleAndIcon).symbolRenderingMode(.hierarchical)
                .padding(20).background(.thinMaterial, in: .rect(cornerRadius: 28))

                VStack(spacing: 14) {
                    #if os(iOS)
                    if DataScannerViewController.isSupported {
                        Button { scan = true } label: {
                            Label("Scan pairing code", systemImage: "qrcode.viewfinder")
                                .fontWeight(.semibold).frame(maxWidth: .infinity)
                        }.buttonStyle(.glassProminent).controlSize(.extraLarge)
                    }
                    #endif
                    HStack {
                        SecureField("Paste pairing code", text: $code)
                            .focused($editing).onSubmit(pair)
                            #if os(iOS)
                            .textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(.go)
                            #endif
                            .padding(.leading, 18)
                        Button("Connect", systemImage: "arrow.right") { pair() }
                            .labelStyle(.iconOnly).buttonStyle(.glassProminent).controlSize(.large)
                            .disabled(code.isEmpty)
                    }
                    .padding(5).glassEffect(.regular, in: Capsule())
                }.disabled(pairing)
                if pairing { ProgressView("Connecting…") }
                if let error { Text(error).foregroundStyle(.red).font(.callout) }
                Label("Only pair with your own computer. This gives the app full shell access.", systemImage: "lock.fill")
                    .font(.footnote).foregroundStyle(.secondary).padding(.horizontal, 8)
            }
            .frame(maxWidth: 440).padding(24).frame(maxWidth: .infinity)
        }
        .defaultScrollAnchor(.center, for: .alignment)
        .scrollDismissesKeyboard(.interactively)
        .background {
            ZStack {
                Color.clear.background(.background)
                RadialGradient(colors: [HaloMood.thinking.palette.pearl.opacity(0.50), .clear], center: .topLeading, startRadius: 0, endRadius: 400)
                RadialGradient(colors: [HaloMood.tool.palette.pearl.opacity(scheme == .dark ? 0.35 : 0.20), .clear], center: .trailing, startRadius: 0, endRadius: 450)
                SparkleField().frame(maxHeight: 280).frame(maxHeight: .infinity, alignment: .top)
            }.ignoresSafeArea()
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
