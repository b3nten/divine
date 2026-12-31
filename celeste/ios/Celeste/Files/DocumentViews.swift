#if canImport(UIKit)
import PDFKit
import QuickLook
import SwiftUI
import UIKit

/// Renders a PDF from memory with PDFKit's native scroll, zoom and page
/// shadows. The page background stays legible in both appearances.
struct PdfPreview: View {
    @State private var document: PDFDocument?

    init(data: Data) {
        _document = State(initialValue: PDFDocument(data: data))
    }

    var body: some View {
        if let document {
            PDFKitView(document: document)
        } else {
            ContentUnavailableView(
                "Can't Open PDF",
                systemImage: "doc.richtext",
                description: Text("The PDF data couldn't be read.")
            )
        }
    }
}

struct PDFKitView: UIViewRepresentable {
    let document: PDFDocument

    func makeUIView(context: Context) -> PDFView {
        let view = PDFView()
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.displayDirection = .vertical
        view.pageShadowsEnabled = true
        view.displaysPageBreaks = true
        view.backgroundColor = .secondarySystemBackground
        view.document = document
        return view
    }

    func updateUIView(_ view: PDFView, context: Context) {
        if view.document !== document {
            view.document = document
        }
    }
}

/// For binary files: a metadata card, plus a Quick Look preview when the
/// payload fits the preview limit.
struct BinaryPreview: View {
    let preview: FilePreview
    let name: String

    @State private var fileURL: URL?
    @State private var presentedURL: URL?
    @State private var prepared = false

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                FileTypeIcon(name: name, kind: "file")
                    .scaleEffect(1.7)
                    .padding(.top, 36)
                    .padding(.bottom, 6)
                Text(name)
                    .font(.system(.title3, design: .rounded).weight(.semibold))
                    .multilineTextAlignment(.center)
                if let fileURL {
                    Button {
                        presentedURL = fileURL
                    } label: {
                        Label("Preview with Quick Look", systemImage: "eye")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glassProminent)
                } else if preview.too_large {
                    Text("\(Int64(clamping: preview.size).formatted(.byteCount(style: .file))) is larger than the 8 MB preview limit.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                } else if !prepared {
                    ProgressView()
                        .controlSize(.large)
                        .padding(.vertical, 4)
                } else {
                    Text("The file couldn't be prepared for preview.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                FileMetadataCard(preview: preview)
                    .padding(.top, 6)
            }
            .frame(maxWidth: .infinity)
            .padding(24)
        }
        .task(id: name) {
            prepare()
        }
        .quickLookPreview($presentedURL)
    }

    /// Write the decoded payload to a private temporary file so Quick Look
    /// can read it; the original name (and extension) is kept for type
    /// detection. Temporary directories are left for the system to purge.
    private func prepare() {
        defer { prepared = true }
        guard let data = preview.decodedData, !preview.too_large else {
            fileURL = nil
            return
        }
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("celeste-preview", isDirectory: true)
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        let url = directory.appendingPathComponent(safeName)
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            try data.write(to: url, options: .atomic)
        } catch {
            fileURL = nil
            return
        }
        fileURL = url
    }

    private var safeName: String {
        let cleaned = name
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: ":", with: "_")
            .replacingOccurrences(of: "\0", with: "_")
        return cleaned.isEmpty || cleaned == "." || cleaned == ".." ? "file" : cleaned
    }
}
#endif
