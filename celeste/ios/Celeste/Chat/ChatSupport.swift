import Foundation
import ImageIO
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

// Limits, attachment preparation and small formatting helpers shared by the
// chat store and views. Everything here is Foundation + ImageIO so it can be
// exercised by macOS unit tests.

enum ChatLimits {
    /// Aggregate raw attachment bytes per user message (`MAX_INPUT`).
    static let maxInputBytes = 8 * 1024 * 1024
    static let maxAttachments = 6
    /// Images at or below this size keep their original encoding.
    static let maxOriginalImageBytes = 2_500_000
    static let maxImageDimension = 2048
    static let jpegQuality = 0.82
    /// Tool output longer than this is clipped in the expanded detail pane.
    static let maxToolOutputCharacters = 24_000
    static let maxHistoryAttachmentBytes = 8 * 1024 * 1024
}

enum ChatConnectionPhase: Equatable {
    case idle
    case connecting
    case live
    case reconnecting(attempt: Int)
    case failed(String)

    var isConnected: Bool { self == .live }

    var isReconnecting: Bool {
        if case .reconnecting = self { return true }
        return false
    }

    var isBusy: Bool {
        switch self {
        case .connecting, .reconnecting: true
        default: false
        }
    }

    var statusText: String? {
        switch self {
        case .connecting: "Connecting…"
        case .reconnecting(let attempt): attempt <= 1 ? "Reconnecting…" : "Reconnecting (\(attempt))…"
        case .failed: "Offline"
        case .live, .idle: nil
        }
    }
}

// MARK: - Staged attachments

struct StagedAttachment: Identifiable, Equatable {
    let id: UUID
    var attachment: ChatAttachment

    init(id: UUID = UUID(), attachment: ChatAttachment) {
        self.id = id
        self.attachment = attachment
    }
}

// MARK: - Banners

struct ChatBanner: Identifiable, Equatable {
    enum Kind: Equatable {
        case error
        case info
        case connection
    }

    let id = UUID()
    var kind: Kind
    var message: String

    static func error(_ message: String) -> ChatBanner {
        ChatBanner(kind: .error, message: message)
    }

    static func info(_ message: String) -> ChatBanner {
        ChatBanner(kind: .info, message: message)
    }

    static func connection(_ message: String) -> ChatBanner {
        ChatBanner(kind: .connection, message: message)
    }
}

// MARK: - Pasteboard

enum ChatPasteboard {
    static func copy(_ text: String) {
        #if canImport(UIKit)
        UIPasteboard.general.string = text
        #elseif canImport(AppKit)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #endif
    }
}

// MARK: - Formatting

enum ChatFormat {
    static func tokenCount(_ value: UInt32?) -> String? {
        guard let value, value > 0 else { return nil }
        if value >= 1_000_000 {
            let millions = Double(value) / 1_000_000
            return millions == millions.rounded()
                ? "\(Int(millions))M tokens"
                : String(format: "%.1fM tokens", millions)
        }
        if value >= 1_000 {
            let thousands = Double(value) / 1_000
            return thousands == thousands.rounded()
                ? "\(Int(thousands))k tokens"
                : String(format: "%.1fk tokens", thousands)
        }
        return "\(value) tokens"
    }

    static func relativeTime(since date: Date, now: Date = Date()) -> String {
        let seconds = max(0, Int(now.timeIntervalSince(date)))
        if seconds < 5 { return "just now" }
        if seconds < 60 { return "\(seconds)s ago" }
        let minutes = seconds / 60
        if minutes < 60 { return "\(minutes)m ago" }
        let hours = minutes / 60
        return "\(hours)h ago"
    }
}

// MARK: - Image preparation

enum ImagePrep {
    /// Sniffs the container format from its magic bytes.
    static func detectMediaType(_ data: Data) -> String? {
        let bytes = [UInt8](data.prefix(12))
        if bytes.count >= 8, Array(bytes[0..<8]) == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
            return "image/png"
        }
        if bytes.count >= 3, Array(bytes[0..<3]) == [0xFF, 0xD8, 0xFF] {
            return "image/jpeg"
        }
        if bytes.count >= 6, Array(bytes[0..<6]) == [0x47, 0x49, 0x46, 0x38, 0x37, 0x61]
            || Array(bytes[0..<6]) == [0x47, 0x49, 0x46, 0x38, 0x39, 0x61] {
            return "image/gif"
        }
        if bytes.count >= 12, Array(bytes[0..<4]) == [0x52, 0x49, 0x46, 0x46],
           Array(bytes[8..<12]) == [0x57, 0x45, 0x42, 0x50] {
            return "image/webp"
        }
        return nil
    }

    static let acceptedImageTypes: Set<String> = [
        "image/png", "image/jpeg", "image/gif", "image/webp",
    ]

    /// Maps the UTI ImageIO reports to a MIME type. `UTType(_:)` can decline
    /// identifiers it has not loaded, so the common image types are spelled
    /// out here.
    static func mimeType(forImageIOType identifier: String) -> String? {
        switch identifier {
        case "public.png": return "image/png"
        case "public.jpeg": return "image/jpeg"
        case "com.compuserve.gif": return "image/gif"
        case "org.webmproject.webp": return "image/webp"
        case "public.heic", "public.heif": return "image/heic"
        case "public.tiff": return "image/tiff"
        case "com.microsoft.bmp": return "image/bmp"
        default: return UTType(identifier)?.preferredMIMEType
        }
    }

    /// Normalises a picked image: small web-friendly images pass through
    /// untouched; anything else (large photos, HEIC, BMP…) is downscaled and
    /// re-encoded as JPEG so it fits the server's input budget and the
    /// providers' image modalities.
    static func prepare(
        data: Data,
        name: String?,
        maxBytes: Int = ChatLimits.maxInputBytes
    ) -> ChatAttachment? {
        guard !data.isEmpty, let source = CGImageSourceCreateWithData(data as CFData, nil) else {
            return nil
        }
        let sniffed = detectMediaType(data)
        let sourceType = CGImageSourceGetType(source) as String?
        let identified = sniffed ?? sourceType.flatMap(mimeType(forImageIOType:))
        // Only a positively identified, provider-friendly image passes through
        // untouched; everything else is decoded and re-encoded as JPEG.
        if data.count <= ChatLimits.maxOriginalImageBytes,
           let identified, acceptedImageTypes.contains(identified) {
            return ChatAttachment(name: name, mediaType: identified, data: data)
        }

        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: ChatLimits.maxImageDimension,
            kCGImageSourceCreateThumbnailWithTransform: true,
        ]
        guard let thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
            // Undecodable data is only passed through when its magic bytes
            // proved it is an image type providers accept.
            if let sniffed, acceptedImageTypes.contains(sniffed), data.count <= maxBytes {
                return ChatAttachment(name: name, mediaType: sniffed, data: data)
            }
            return nil
        }
        let output = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(
            output, UTType.jpeg.identifier as CFString, 1, nil)
        else { return nil }
        let properties: [CFString: Any] = [
            kCGImageDestinationLossyCompressionQuality: ChatLimits.jpegQuality,
        ]
        CGImageDestinationAddImage(destination, thumbnail, properties as CFDictionary)
        guard CGImageDestinationFinalize(destination), output.length > 0, output.length <= maxBytes else {
            return nil
        }
        let jpegName = name.map { ($0 as NSString).deletingPathExtension + ".jpg" }
        return ChatAttachment(name: jpegName, mediaType: "image/jpeg", data: output as Data)
    }
}

// MARK: - Attachment loading

enum AttachmentLoader {
    /// Reads a file chosen in the document picker. Only images and PDFs are
    /// accepted; the file's security scope is released before returning.
    static func load(url: URL) throws -> ChatAttachment {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let values = try? url.resourceValues(forKeys: [.contentTypeKey, .fileSizeKey])
        let contentType = values?.contentType
        let mediaType = contentType?.preferredMIMEType ?? "application/octet-stream"
        let name = url.lastPathComponent

        if mediaType.hasPrefix("image/") {
            let data = try Data(contentsOf: url, options: [.mappedIfSafe])
            guard let prepared = ImagePrep.prepare(data: data, name: name) else {
                throw ChatError.attachment("\(name) couldn't be read as an image.")
            }
            return prepared
        }
        if contentType?.conforms(to: .pdf) == true || mediaType == "application/pdf" || url.pathExtension.lowercased() == "pdf" {
            if let size = values?.fileSize, size > ChatLimits.maxInputBytes {
                throw ChatError.attachment("\(name) is larger than 8 MB.")
            }
            let data = try Data(contentsOf: url, options: [.mappedIfSafe])
            guard data.count <= ChatLimits.maxInputBytes else {
                throw ChatError.attachment("\(name) is larger than 8 MB.")
            }
            return ChatAttachment(name: name, mediaType: "application/pdf", data: data)
        }
        throw ChatError.attachment("Only images and PDF files can be attached.")
    }
}
