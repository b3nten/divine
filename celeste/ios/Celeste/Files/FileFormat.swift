import SwiftUI
import UniformTypeIdentifiers

/// How a file or folder is drawn in lists. Colours are system colours so
/// they adapt to light and dark mode; folders use the inherited accent.
enum FileKindStyle {
    case folder
    case image
    case pdf
    case code
    case text
    case archive
    case media
    case sheet
    case other

    var symbol: String {
        switch self {
        case .folder: "folder.fill"
        case .image: "photo.fill"
        case .pdf: "doc.richtext.fill"
        case .code: "curlybraces"
        case .text: "doc.text.fill"
        case .archive: "doc.zipper"
        case .media: "play.rectangle.fill"
        case .sheet: "tablecells.fill"
        case .other: "doc.fill"
        }
    }

    var tint: Color {
        switch self {
        case .folder: .accentColor
        case .image: .teal
        case .pdf: .red
        case .code: .purple
        case .text: .blue
        case .archive: .brown
        case .media: .pink
        case .sheet: .green
        case .other: .secondary
        }
    }
}

enum FileFormat {
    static func style(name: String, kind: String) -> FileKindStyle {
        switch kind {
        case "dir": .folder
        case "file": style(forName: name)
        default: .other
        }
    }

    static func style(forName name: String) -> FileKindStyle {
        let lower = name.lowercased()
        let ext = (name as NSString).pathExtension.lowercased()
        if ext.isEmpty {
            if name.hasPrefix(".")
                || ["makefile", "dockerfile", "license", "readme", "procfile", "gemfile", "rakefile", "justfile", "cmakelists.txt"].contains(lower) {
                return .text
            }
            return .other
        }
        if let type = UTType(filenameExtension: ext) {
            if type.conforms(to: .image) { return .image }
            if type.conforms(to: .pdf) { return .pdf }
            if type.conforms(to: .sourceCode) { return .code }
            if type.conforms(to: .archive) || type.conforms(to: .zip) { return .archive }
            if type.conforms(to: .audiovisualContent) || type.conforms(to: .audio) { return .media }
            if type.conforms(to: .spreadsheet) { return .sheet }
            if type.conforms(to: .text) || type.conforms(to: .json) || type.conforms(to: .xml)
                || type.conforms(to: .yaml) || type.conforms(to: .html) {
                return .text
            }
        }
        switch ext {
        case "md", "markdown", "txt", "log", "csv", "tsv", "toml", "yaml", "yml", "ini", "cfg",
             "conf", "env", "lock", "json", "jsonl", "xml", "plist", "rs", "swift", "py", "js",
             "mjs", "ts", "tsx", "jsx", "go", "c", "h", "cc", "cpp", "hpp", "m", "mm", "java",
             "kt", "rb", "sh", "zsh", "bash", "fish", "sql", "html", "htm", "css", "scss", "vue",
             "svelte", "zig", "lua", "ex", "exs", "erl", "hs", "ml", "tex":
            return .text
        case "zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar":
            return .archive
        case "mp3", "wav", "m4a", "flac", "aac", "mp4", "mov", "m4v", "mkv", "webm", "avi":
            return .media
        case "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "bmp", "tiff", "tif", "svg", "ico":
            return .image
        case "pdf":
            return .pdf
        default:
            return .other
        }
    }
}

extension FileEntry {
    /// Subtle secondary line under the file name.
    var detail: String {
        switch kind {
        case "dir":
            return "Folder"
        case "file":
            let bytes = Int64(clamping: size).formatted(.byteCount(style: .file))
            let when = modifiedDate.formatted(.relative(presentation: .named))
            return "\(bytes) · \(when)"
        case "link":
            return "Link — not opened"
        default:
            return "Not a regular file"
        }
    }
}
