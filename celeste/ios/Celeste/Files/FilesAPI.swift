import Foundation

// Wire models and endpoint paths for the remote file browser.
//
// Property names mirror the server's snake_case keys because Remote encodes
// and decodes with default strategies. See crates/celeste-server/src/transport/files.rs.

struct FileEntry: Decodable, Identifiable, Hashable {
    let name: String
    let path: String
    let kind: String
    let size: UInt64
    let modified: Int64

    var id: String { path }
    var isDirectory: Bool { kind == "dir" }
    var isFile: Bool { kind == "file" }
    var isOpenable: Bool { isDirectory || isFile }
    var modifiedDate: Date { Date(timeIntervalSince1970: TimeInterval(modified)) }
}

struct DirectoryListing: Decodable {
    let path: String
    let entries: [FileEntry]
    let truncated: Bool
}

struct TextDocument: Decodable {
    let path: String
    let text: String
    let revision: String
    let size: UInt64
    let modified: Int64
    let eol: String
    let bom: Bool
    let lines: Int

    /// The same document after a successful save.
    func updated(with result: SaveResult, text: String) -> TextDocument {
        TextDocument(
            path: result.path,
            text: text,
            revision: result.revision,
            size: result.size,
            modified: result.modified,
            eol: result.eol,
            bom: result.bom,
            lines: FilesAPI.lineCount(text)
        )
    }
}

struct FilePreview: Decodable {
    let path: String
    let kind: String
    let size: UInt64
    let modified: Int64
    let mime: String?
    let text: String?
    let data: String?
    let truncated: Bool
    let editable: Bool
    let too_large: Bool

    var decodedData: Data? {
        guard let data else { return nil }
        return Data(base64Encoded: data)
    }

    var modifiedDate: Date { Date(timeIntervalSince1970: TimeInterval(modified)) }
}

struct SaveRequest: Encodable {
    let path: String
    let text: String
    let base_revision: String?
    let eol: String
    let bom: Bool
}

struct SaveResult: Decodable {
    let path: String
    let revision: String
    let size: UInt64
    let modified: Int64
    let eol: String
    let bom: Bool
    let created: Bool
}

enum FilesAPI {
    static func base(_ workspace: Workspace) -> String {
        "/v3/workspaces/\(workspace.id)/files"
    }

    static func list(_ workspace: Workspace, path: String, hidden: Bool) -> String {
        "\(base(workspace))?path=\(query(path))&hidden=\(hidden ? "true" : "false")"
    }

    static func text(_ workspace: Workspace, path: String) -> String {
        "\(base(workspace))/text?path=\(query(path))"
    }

    static func preview(_ workspace: Workspace, path: String) -> String {
        "\(base(workspace))/preview?path=\(query(path))"
    }

    static func save(_ workspace: Workspace) -> String {
        "\(base(workspace))/save"
    }

    /// Percent-encode a relative path for use as a query value. `+`, `&`, `=`
    /// and `#` must be escaped; otherwise query parsing would treat them
    /// specially. Slashes are safe in a query value and stay readable.
    static func query(_ value: String) -> String {
        var allowed = CharacterSet.urlQueryAllowed
        allowed.remove(charactersIn: "&+=?#%")
        return value.addingPercentEncoding(withAllowedCharacters: allowed) ?? value
    }

    /// Line count using the same rule as the server (`str::lines`).
    static func lineCount(_ text: String) -> Int {
        guard !text.isEmpty else { return 0 }
        var count = 0
        for byte in text.utf8 where byte == 0x0A {
            count += 1
        }
        if !text.hasSuffix("\n") { count += 1 }
        return count
    }
}
