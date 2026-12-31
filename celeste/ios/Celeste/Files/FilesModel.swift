import Combine
import Foundation
#if canImport(UIKit)
import UIKit
#endif

enum FilesError {
    /// `RemoteError` is a `LocalizedError` that carries the server's JSON
    /// error string, so prefer that; otherwise fall back to a readable
    /// description for URL, file-system or unexpected errors.
    static func describe(_ error: Error) -> String {
        if let localized = error as? LocalizedError,
           let description = localized.errorDescription, !description.isEmpty {
            return description
        }
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain || nsError.domain == NSCocoaErrorDomain
            || nsError.domain == NSPOSIXErrorDomain {
            return nsError.localizedDescription
        }
        let described = String(describing: error)
        return described.isEmpty ? "Something went wrong." : described
    }

    static func isCancellation(_ error: Error) -> Bool {
        if error is CancellationError { return true }
        if let urlError = error as? URLError, urlError.code == .cancelled { return true }
        return Task.isCancelled
    }
}

@MainActor
final class DirectoryModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace
    /// Workspace-relative directory path; empty for the workspace root.
    let path: String

    @Published private(set) var entries: [FileEntry] = []
    @Published private(set) var truncated = false
    @Published private(set) var isLoading = false
    @Published private(set) var errorMessage: String?
    @Published private(set) var showHidden = false
    @Published var query = ""

    private var loaded = false
    private var generation = 0

    init(remote: Remote, workspace: Workspace, path: String) {
        self.remote = remote
        self.workspace = workspace
        self.path = path
    }

    var title: String {
        if path.isEmpty { return workspace.name }
        return (path as NSString).lastPathComponent
    }

    var subtitle: String {
        if path.isEmpty { return workspace.directory ?? "Workspace root" }
        return path
    }

    var visibleEntries: [FileEntry] {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !needle.isEmpty else { return entries }
        return entries.filter { $0.name.localizedCaseInsensitiveContains(needle) }
    }

    func loadIfNeeded() async {
        guard !loaded else { return }
        await load()
    }

    func load() async {
        generation += 1
        let current = generation
        isLoading = true
        do {
            let listing: DirectoryListing = try await remote.get(
                FilesAPI.list(workspace, path: path, hidden: showHidden)
            )
            guard current == generation else { return }
            entries = listing.entries
            truncated = listing.truncated
            errorMessage = nil
            loaded = true
        } catch {
            guard current == generation else { return }
            if !FilesError.isCancellation(error) {
                errorMessage = FilesError.describe(error)
            }
        }
        if current == generation {
            isLoading = false
        }
    }

    func setHidden(_ value: Bool) async {
        guard value != showHidden else { return }
        showHidden = value
        await load()
    }

    /// Create an empty file in this directory. Returns a message on failure,
    /// or nil once the file exists and the listing has been refreshed.
    func createFile(named rawName: String) async -> String? {
        let name = rawName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return "Enter a file name." }
        guard name != ".", name != "..", !name.contains("/"), !name.contains("\0") else {
            return "Use a plain file name without slashes."
        }
        let relative = path.isEmpty ? name : "\(path)/\(name)"
        do {
            let _: SaveResult = try await remote.post(
                FilesAPI.save(workspace),
                SaveRequest(path: relative, text: "", base_revision: nil, eol: "lf", bom: false)
            )
            if name.hasPrefix(".") { showHidden = true }
            await load()
            return nil
        } catch {
            return FilesError.describe(error)
        }
    }
}

enum FilePhase {
    case loading
    case editor
    case preview(FilePreview)
    case failed(String)
}

struct SaveConflict: Identifiable {
    let id = UUID()
    /// The file as it exists on disk now, or nil when it was removed or can
    /// no longer be edited as text.
    let current: TextDocument?
    let message: String
}

@MainActor
final class FileModel: ObservableObject {
    let remote: Remote
    let workspace: Workspace
    /// Workspace-relative file path.
    let path: String
    let name: String

    @Published private(set) var phase: FilePhase = .loading
    @Published var draft: String = ""
    @Published private(set) var savedText: String = ""
    @Published private(set) var document: TextDocument?
    @Published private(set) var isSaving = false
    @Published var conflict: SaveConflict?
    @Published var errorMessage: String?

    private var loaded = false

    init(remote: Remote, workspace: Workspace, path: String, name: String) {
        self.remote = remote
        self.workspace = workspace
        self.path = path
        self.name = name
    }

    var isEditor: Bool {
        if case .editor = phase { return true }
        return false
    }

    var isDirty: Bool {
        isEditor && draft != savedText
    }

    /// Folder containing the file, relative to the workspace; empty at root.
    var directory: String {
        (path as NSString).deletingLastPathComponent
    }

    var statusLine: String? {
        guard let document else { return nil }
        let bytes = Int64(clamping: document.size).formatted(.byteCount(style: .file))
        let lines = document.lines == 1 ? "1 line" : "\(document.lines) lines"
        let eol = document.eol == "crlf" ? "CRLF" : "LF"
        let encoding = document.bom ? "UTF-8 BOM" : "UTF-8"
        return "\(encoding) · \(eol) · \(bytes) · \(lines)"
    }

    func loadIfNeeded() async {
        guard !loaded else { return }
        await load()
    }

    func load() async {
        phase = .loading
        document = nil
        do {
            let preview: FilePreview = try await remote.get(FilesAPI.preview(workspace, path: path))
            if preview.kind == "text" && preview.editable {
                do {
                    let doc: TextDocument = try await remote.get(
                        FilesAPI.text(workspace, path: path)
                    )
                    document = doc
                    draft = doc.text
                    savedText = doc.text
                    phase = .editor
                } catch {
                    if FilesError.isCancellation(error) { return }
                    // The file may have grown past the edit limit between the
                    // preview and the text request; show it read-only instead.
                    if let retry: FilePreview = try? await remote.get(
                        FilesAPI.preview(workspace, path: path)
                    ), !(retry.kind == "text" && retry.editable) {
                        phase = .preview(retry)
                    } else {
                        phase = .failed(FilesError.describe(error))
                    }
                }
            } else {
                phase = .preview(preview)
            }
            loaded = true
        } catch {
            if FilesError.isCancellation(error) { return }
            phase = .failed(FilesError.describe(error))
        }
    }

    func save() async {
        guard let base = document, !isSaving else { return }
        let attempted = draft
        isSaving = true
        defer { isSaving = false }
        do {
            let result: SaveResult = try await remote.post(
                FilesAPI.save(workspace),
                SaveRequest(
                    path: path,
                    text: attempted,
                    base_revision: base.revision,
                    eol: base.eol,
                    bom: base.bom
                )
            )
            apply(result: result, text: attempted)
        } catch {
            if FilesError.isCancellation(error) { return }
            await classifySaveFailure(error, base: base)
        }
    }

    /// Resolve a conflict by overwriting the version now on disk. The fresh
    /// revision still guards the write, so a second change is caught again.
    func overwriteFromConflict(_ pending: SaveConflict) async {
        guard isEditor, let current = pending.current, !isSaving else { return }
        conflict = nil
        let text = draft
        isSaving = true
        defer { isSaving = false }
        do {
            let result: SaveResult = try await remote.post(
                FilesAPI.save(workspace),
                SaveRequest(
                    path: path,
                    text: text,
                    base_revision: current.revision,
                    eol: current.eol,
                    bom: current.bom
                )
            )
            apply(result: result, text: text)
        } catch {
            if FilesError.isCancellation(error) { return }
            await classifySaveFailure(error, base: current)
        }
    }

    /// Resolve a conflict by loading the version on disk and dropping local edits.
    func reloadFromConflict(_ pending: SaveConflict) async {
        conflict = nil
        if let current = pending.current {
            document = current
            draft = current.text
            savedText = current.text
            phase = .editor
            loaded = true
        } else {
            await load()
        }
    }

    /// Discard local edits back to the last loaded or saved text.
    func revert() {
        guard isEditor, isDirty else { return }
        draft = savedText
    }

    /// Re-fetch the file from the server, discarding local edits.
    func reloadFromDisk() async {
        loaded = false
        await load()
    }

    func copyPath() {
        #if canImport(UIKit)
        UIPasteboard.general.string = path
        #endif
    }

    private func apply(result: SaveResult, text: String) {
        if let current = document {
            document = current.updated(with: result, text: text)
        }
        savedText = text
    }

    /// `Remote` surfaces only the server's error string, so ask the server
    /// for the file's current state to tell a stale-revision conflict apart
    /// from any other failure (network, permission, disk).
    private func classifySaveFailure(_ error: Error, base: TextDocument) async {
        if let current: TextDocument = try? await remote.get(FilesAPI.text(workspace, path: path)) {
            if current.revision != base.revision {
                conflict = SaveConflict(
                    current: current,
                    message: "This file was modified elsewhere since you opened it. Reload the latest version, or overwrite it with your changes."
                )
            } else {
                errorMessage = FilesError.describe(error)
            }
            return
        }
        if let preview: FilePreview = try? await remote.get(
            FilesAPI.preview(workspace, path: path)
        ) {
            if preview.kind != "text" || !preview.editable {
                conflict = SaveConflict(
                    current: nil,
                    message: "This file changed on disk and can no longer be edited here. Reload to see its current state."
                )
            } else {
                errorMessage = FilesError.describe(error)
            }
        } else {
            errorMessage = FilesError.describe(error)
        }
    }
}
