import SwiftUI

/// Detail screen for one file. Text files within the edit limit open in the
/// editor; everything else is previewed read-only — text, images, PDFs, or a
/// Quick Look / metadata card for other types.
struct FileScreen: View {
    @StateObject private var model: FileModel
    @Environment(\.dismiss) private var dismiss
    @State private var showDiscard = false

    init(remote: Remote, workspace: Workspace, path: String, name: String) {
        _model = StateObject(
            wrappedValue: FileModel(remote: remote, workspace: workspace, path: path, name: name)
        )
    }

    var body: some View {
        Group {
            switch model.phase {
            case .loading:
                loadingState
            case .failed(let message):
                errorState(message)
            case .editor:
                editor
            case .preview(let preview):
                previewBody(preview)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.background)
        .navigationTitle(model.name)
        .modifier(FileDirectorySubtitle(directory: model.directory))
        .toolbarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(model.isDirty)
        .toolbar { toolbar }
        .task { await model.loadIfNeeded() }
        .alert("Couldn't Save", isPresented: errorBinding) {
            Button("OK", role: .cancel) { model.errorMessage = nil }
        } message: {
            Text(model.errorMessage ?? "")
        }
        .confirmationDialog(
            "File Changed on Disk",
            isPresented: conflictBinding,
            titleVisibility: .visible,
            presenting: model.conflict
        ) { conflict in
            conflictActions(conflict)
        } message: { conflict in
            Text(conflict.message)
        }
    }

    // MARK: - Editor

    private var editor: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                if let status = model.statusLine {
                    Text(status)
                        .font(.system(.caption, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
                Spacer(minLength: 8)
                if model.isSaving {
                    HStack(spacing: 5) {
                        ProgressView().controlSize(.small)
                        Text("Saving…")
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                } else if model.isDirty {
                    HStack(spacing: 5) {
                        Circle()
                            .fill(.orange)
                            .frame(width: 6, height: 6)
                        Text("Edited")
                    }
                    .font(.caption.weight(.medium))
                    .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            Divider().opacity(0.5)
            #if canImport(UIKit)
            CodeEditor(text: $model.draft, isEditable: !model.isSaving, fileName: model.name)
            #else
            ScrollView {
                Text(model.draft)
                    .font(.system(.footnote, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                    .padding(12)
            }
            #endif
        }
        .confirmationDialog(
            "Discard Unsaved Changes?",
            isPresented: $showDiscard,
            titleVisibility: .visible
        ) {
            Button("Discard Changes", role: .destructive) {
                dismiss()
            }
            Button("Keep Editing", role: .cancel) {}
        } message: {
            Text("Your changes to \(model.name) haven't been saved.")
        }
    }

    // MARK: - Read-only previews

    @ViewBuilder private func previewBody(_ preview: FilePreview) -> some View {
        switch preview.kind {
        case "text":
            ReadOnlyTextPreview(preview: preview)
        case "image":
            #if canImport(UIKit)
            if let data = preview.decodedData {
                ImagePreview(data: data, name: model.name)
            } else {
                PreviewUnavailable(name: model.name, preview: preview, kind: "image")
            }
            #else
            PreviewUnavailable(name: model.name, preview: preview, kind: "image")
            #endif
        case "pdf":
            #if canImport(UIKit)
            if let data = preview.decodedData {
                PdfPreview(data: data)
            } else {
                PreviewUnavailable(name: model.name, preview: preview, kind: "PDF")
            }
            #else
            PreviewUnavailable(name: model.name, preview: preview, kind: "PDF")
            #endif
        default:
            #if canImport(UIKit)
            BinaryPreview(preview: preview, name: model.name)
            #else
            PreviewUnavailable(name: model.name, preview: preview, kind: "file")
            #endif
        }
    }

    private var loadingState: some View {
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Opening \(model.name)…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ContentUnavailableView {
            Label("Couldn't Open File", systemImage: "exclamationmark.triangle")
        } description: {
            Text(message)
        } actions: {
            Button {
                Task { await model.load() }
            } label: {
                Label("Try Again", systemImage: "arrow.clockwise")
            }
            .buttonStyle(.glassProminent)
        }
    }

    // MARK: - Toolbar

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        if model.isDirty {
            ToolbarItem(placement: .navigation) {
                Button {
                    showDiscard = true
                } label: {
                    Label("Back", systemImage: "chevron.left")
                }
            }
        }
        ToolbarItemGroup(placement: .primaryAction) {
            if model.isEditor {
                Button {
                    Task { await model.save() }
                } label: {
                    Label("Save", systemImage: "square.and.arrow.down")
                }
                .buttonStyle(.glassProminent)
                .disabled(!model.isDirty || model.isSaving)

                Menu {
                    Button {
                        model.revert()
                    } label: {
                        Label("Revert Changes", systemImage: "arrow.uturn.backward")
                    }
                    .disabled(!model.isDirty || model.isSaving)
                    Button {
                        Task { await model.reloadFromDisk() }
                    } label: {
                        Label("Reload from Disk", systemImage: "arrow.clockwise")
                    }
                    .disabled(model.isSaving)
                    Divider()
                    Button {
                        model.copyPath()
                    } label: {
                        Label("Copy Path", systemImage: "doc.on.doc")
                    }
                } label: {
                    Label("More", systemImage: "ellipsis.circle")
                }
                .disabled(model.isSaving)
            } else {
                Button {
                    model.copyPath()
                } label: {
                    Label("Copy Path", systemImage: "doc.on.doc")
                }
            }
        }
    }

    // MARK: - Dialogs

    private var errorBinding: Binding<Bool> {
        Binding(
            get: { model.errorMessage != nil },
            set: { if !$0 { model.errorMessage = nil } }
        )
    }

    private var conflictBinding: Binding<Bool> {
        Binding(
            get: { model.conflict != nil },
            set: { if !$0 { model.conflict = nil } }
        )
    }

    @ViewBuilder private func conflictActions(_ conflict: SaveConflict) -> some View {
        if conflict.current != nil {
            Button("Overwrite with My Changes", role: .destructive) {
                Task { await model.overwriteFromConflict(conflict) }
            }
            Button("Discard Changes & Reload") {
                Task { await model.reloadFromConflict(conflict) }
            }
        } else {
            Button("Reload") {
                Task { await model.reloadFromConflict(conflict) }
            }
        }
        Button("Cancel", role: .cancel) {}
    }
}

/// Shows the containing folder under the file name; root files need no
/// subtitle, and repeating the file name adds noise.
private struct FileDirectorySubtitle: ViewModifier {
    let directory: String

    @ViewBuilder func body(content: Content) -> some View {
        if directory.isEmpty {
            content
        } else {
            content.navigationSubtitle(directory)
        }
    }
}

/// Read-only view of a text file that is larger than the edit limit. The
/// server sends only the first 64 KiB.
struct ReadOnlyTextPreview: View {
    let preview: FilePreview

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                Image(systemName: "lock.fill")
                    .font(.caption2)
                Text(note)
                    .font(.caption)
                    .lineLimit(2)
                Spacer(minLength: 0)
            }
            .foregroundStyle(.secondary)
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            Divider().opacity(0.5)
            ScrollView([.vertical, .horizontal]) {
                Text(preview.text ?? "")
                    .font(.system(.footnote, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(16)
            }
        }
    }

    private var note: String {
        let bytes = Int64(clamping: preview.size).formatted(.byteCount(style: .file))
        if preview.truncated {
            return "Read-only · showing the first 64 KiB of \(bytes)"
        }
        return "Read-only · \(bytes)"
    }
}

/// Shown when a preview has no payload: either the file is over the 8 MB
/// preview limit or its data could not be loaded.
struct PreviewUnavailable: View {
    let name: String
    let preview: FilePreview
    let kind: String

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
                Text(reason)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 8)
                FileMetadataCard(preview: preview)
                    .padding(.top, 6)
            }
            .frame(maxWidth: .infinity)
            .padding(24)
        }
    }

    private var reason: String {
        let bytes = Int64(clamping: preview.size).formatted(.byteCount(style: .file))
        if preview.too_large {
            return "\(bytes) is larger than the 8 MB preview limit."
        }
        return "The \(kind) data couldn't be loaded."
    }
}

/// Size, modification date and MIME type in a subtle glass card.
struct FileMetadataCard: View {
    let preview: FilePreview

    var body: some View {
        VStack(spacing: 0) {
            row(
                label: "Size",
                value: Int64(clamping: preview.size).formatted(.byteCount(style: .file))
            )
            Divider().opacity(0.5)
            row(
                label: "Modified",
                value: preview.modifiedDate.formatted(
                    .dateTime.year().month(.abbreviated).day().hour().minute()
                )
            )
            if let mime = preview.mime, !mime.isEmpty {
                Divider().opacity(0.5)
                row(label: "Type", value: mime)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 2)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(.primary.opacity(0.07))
        )
    }

    private func row(label: String, value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 16) {
            Text(label)
                .font(.subheadline)
                .foregroundStyle(.secondary)
            Spacer(minLength: 0)
            Text(value)
                .font(.system(.subheadline, design: .monospaced))
                .multilineTextAlignment(.trailing)
        }
        .padding(.vertical, 10)
    }
}
