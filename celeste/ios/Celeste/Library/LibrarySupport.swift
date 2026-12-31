import SwiftUI

// Shared vocabulary for the library: theme, wire models, and the small
// presentation helpers used across the navigation and management screens.

// MARK: - Theme

enum LibraryTheme {
    // Rose pearl, plum, silver-blue and warm gold from the halo palettes.
    static let sky = HaloMood.tool.palette.base
    static let iris = HaloMood.thinking.palette.base
    static let violet = HaloMood.tool.palette.pearl
    static let gold = HaloMood.approval.palette.base
    static let aurora = LinearGradient(
        colors: [sky, violet, iris], startPoint: .topLeading, endPoint: .bottomTrailing)
    static let softAurora = LinearGradient(
        colors: [HaloMood.thinking.palette.pearl.opacity(0.34), violet.opacity(0.16)],
        startPoint: .topLeading, endPoint: .bottomTrailing)
    static let emblem = LinearGradient(
        colors: [HaloMood.streaming.palette.base, iris, violet],
        startPoint: .topLeading, endPoint: .bottomTrailing)
}

extension Font {
    /// SF Rounded at the given text style — the app's heading and label voice.
    static func library(_ style: Font.TextStyle, _ weight: Font.Weight = .regular) -> Font {
        .system(style, design: .rounded, weight: weight)
    }

    /// Monospaced face for identifiers, paths and model names.
    static func libraryMono(_ style: Font.TextStyle = .caption, _ weight: Font.Weight = .regular) -> Font {
        .system(style, design: .monospaced, weight: weight)
    }
}

// MARK: - Errors

enum LibraryErrorText {
    /// `RemoteError` is a `LocalizedError` carrying the server's JSON error
    /// string, so prefer that and fall back to readable transport wording.
    static func describe(_ error: Error) -> String {
        if let localized = error as? LocalizedError,
           let description = localized.errorDescription, !description.isEmpty {
            return description
        }
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain {
            switch URLError.Code(rawValue: nsError.code) {
            case .notConnectedToInternet, .networkConnectionLost:
                return "The connection to your host was interrupted. Check Tailscale and try again."
            case .timedOut:
                return "Your host took too long to respond. It may be busy or unreachable."
            case .cannotConnectToHost, .cannotFindHost, .dnsLookupFailed:
                return "Couldn't reach your host. Check that Tailscale is connected and celeste remote up is running."
            case .secureConnectionFailed, .serverCertificateUntrusted, .serverCertificateHasBadDate,
                 .serverCertificateHasUnknownRoot, .serverCertificateNotYetValid:
                return "Your host's certificate didn't match this pairing. Run celeste remote up and pair again."
            case .cancelled:
                return "Cancelled."
            default:
                break
            }
        }
        if nsError.domain == NSCocoaErrorDomain || nsError.domain == NSPOSIXErrorDomain {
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

// MARK: - Endpoints and wire models

// Property names mirror the server's snake_case keys because Remote encodes and
// decodes with default strategies. See crates/celeste-protocol/src/http.rs.
enum LibraryAPI {
    static let workspaces = "/v3/workspaces"
    static let preferences = "/v3/preferences"
    static let providers = "/v3/providers"

    static func sessions(_ workspaceID: UInt64) -> String { "/v3/workspaces/\(workspaceID)/sessions" }
    static func session(_ id: UInt64) -> String { "/v3/sessions/\(id)" }
    static func sessionTitle(_ id: UInt64) -> String { "/v3/sessions/\(id)/title" }
    static func threads(_ sessionID: UInt64) -> String { "/v3/sessions/\(sessionID)/threads" }
    static func thread(_ id: UInt64) -> String { "/v3/threads/\(id)" }
    static func threadTitle(_ id: UInt64) -> String { "/v3/threads/\(id)/title" }
    static func threadFork(_ id: UInt64) -> String { "/v3/threads/\(id)/fork" }
    static func threadPromote(_ id: UInt64) -> String { "/v3/threads/\(id)/promote" }
}

struct LibraryCreateWorkspaceBody: Encodable {
    let directory: String
}

struct LibraryCreateSessionBody: Encodable {
    let title: String
}

struct LibrarySetTitleBody: Encodable {
    let title: String
}

/// `PATCH /v3/threads/{id}`. Nil fields are omitted, matching the server's
/// `deny_unknown_fields` update body.
struct LibraryUpdateThreadBody: Encodable {
    var permission: String? = nil
    var approval: String? = nil
}

/// Fork, promote and session delete take no body. The server ignores it.
struct LibraryEmptyBody: Encodable {}

/// `PATCH /v3/preferences` with `{setting, value}` — only the default model is
/// written from the composer.
struct LibraryPreferenceUpdate: Encodable {
    let setting: String
    let value: ModelConfig
}

/// Several endpoints reply with JSON `null` or a value we don't need.
struct LibraryIgnoredResponse: Decodable {
    init(from decoder: Decoder) throws {}
}

// MARK: - Policy and reasoning vocabulary

enum LibraryPermission: String, CaseIterable, Identifiable {
    case chat
    case readOnly = "read_only"
    case write

    var id: String { rawValue }

    var title: String {
        switch self {
        case .chat: "Chat"
        case .readOnly: "Read-only"
        case .write: "Write"
        }
    }

    var symbol: String {
        switch self {
        case .chat: "bubble.left.and.bubble.right.fill"
        case .readOnly: "eye.fill"
        case .write: "square.and.pencil"
        }
    }

    var tint: Color {
        switch self {
        case .chat: .indigo
        case .readOnly: .teal
        case .write: .blue
        }
    }

    var detail: String {
        switch self {
        case .chat: "Just conversation. No tools or file access."
        case .readOnly: "Can read and explore files, but never change them."
        case .write: "Can edit files and run commands, gated by approval."
        }
    }

    static func title(for raw: String) -> String {
        LibraryPermission(rawValue: raw)?.title ?? LibrarySupport.humanize(raw)
    }

    static func symbol(for raw: String) -> String {
        LibraryPermission(rawValue: raw)?.symbol ?? "questionmark.circle.fill"
    }

    static func tint(for raw: String) -> Color {
        LibraryPermission(rawValue: raw)?.tint ?? .gray
    }

    static func detail(for raw: String) -> String {
        LibraryPermission(rawValue: raw)?.detail ?? "Custom permission set by the server."
    }

    /// All known choices, plus the current value if the server sent one this
    /// build doesn't know about, so a menu picker never shows a blank value.
    static func choices(including current: String) -> [LibraryPolicyChoice] {
        var choices = allCases.map {
            LibraryPolicyChoice(value: $0.rawValue, title: $0.title, symbol: $0.symbol)
        }
        if !allCases.contains(where: { $0.rawValue == current }) {
            choices.append(
                LibraryPolicyChoice(
                    value: current,
                    title: LibrarySupport.humanize(current),
                    symbol: "questionmark.circle.fill"
                )
            )
        }
        return choices
    }
}

enum LibraryApproval: String, CaseIterable, Identifiable {
    case ask
    case autoReview = "auto_review"
    case yolo

    var id: String { rawValue }

    var title: String {
        switch self {
        case .ask: "Ask"
        case .autoReview: "Auto-review"
        case .yolo: "YOLO"
        }
    }

    var symbol: String {
        switch self {
        case .ask: "hand.raised.fill"
        case .autoReview: "checkmark.shield.fill"
        case .yolo: "bolt.fill"
        }
    }

    var tint: Color {
        switch self {
        case .ask: .orange
        case .autoReview: .indigo
        case .yolo: .red
        }
    }

    var detail: String {
        switch self {
        case .ask: "Every tool call waits for your approval."
        case .autoReview: "A reviewer model approves routine calls; risky ones still ask."
        case .yolo: "Tools run without asking. Only use this where you trust the model completely."
        }
    }

    static func title(for raw: String) -> String {
        LibraryApproval(rawValue: raw)?.title ?? LibrarySupport.humanize(raw)
    }

    static func symbol(for raw: String) -> String {
        LibraryApproval(rawValue: raw)?.symbol ?? "questionmark.circle.fill"
    }

    static func tint(for raw: String) -> Color {
        LibraryApproval(rawValue: raw)?.tint ?? .gray
    }

    static func detail(for raw: String) -> String {
        LibraryApproval(rawValue: raw)?.detail ?? "Custom approval mode set by the server."
    }

    static func isRisky(_ raw: String) -> Bool {
        raw == LibraryApproval.yolo.rawValue
    }

    static func choices(including current: String) -> [LibraryPolicyChoice] {
        var choices = allCases.map {
            LibraryPolicyChoice(value: $0.rawValue, title: $0.title, symbol: $0.symbol)
        }
        if !allCases.contains(where: { $0.rawValue == current }) {
            choices.append(
                LibraryPolicyChoice(
                    value: current,
                    title: LibrarySupport.humanize(current),
                    symbol: "questionmark.circle.fill"
                )
            )
        }
        return choices
    }
}

struct LibraryPolicyChoice: Identifiable, Hashable {
    let value: String
    let title: String
    let symbol: String
    var id: String { value }
}

enum LibraryReasoning: String, CaseIterable, Identifiable {
    case off
    case low
    case medium
    case high
    case max

    var id: String { rawValue }

    var title: String {
        switch self {
        case .off: "Off"
        case .low: "Low"
        case .medium: "Medium"
        case .high: "High"
        case .max: "Max"
        }
    }
}

struct LibraryReasoningChoice: Identifiable, Hashable {
    /// Nil means the provider's own default — no reasoning preference is sent.
    let value: String?
    let title: String
    var id: String { value ?? "default" }
}

enum LibraryProvider {
    static func displayName(_ id: String) -> String {
        switch id.lowercased() {
        case "openai": "OpenAI"
        case "codex": "Codex"
        case "mistral": "Mistral"
        case "deepseek": "DeepSeek"
        case "openrouter": "OpenRouter"
        case "fireworks": "Fireworks"
        default: LibrarySupport.humanize(id)
        }
    }
}

// MARK: - Small helpers

enum LibrarySupport {
    /// A workspace without a directory cannot serve files, Git or terminal.
    static func isBound(_ workspace: Workspace) -> Bool {
        guard let directory = workspace.directory else { return false }
        return !directory.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    static func humanize(_ raw: String) -> String {
        let words = raw.split(whereSeparator: { $0 == "_" || $0 == "-" || $0 == " " })
        guard !words.isEmpty else { return raw }
        return words.map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined(separator: " ")
    }

    static func reasoningTitle(_ raw: String?) -> String {
        guard let raw, !raw.isEmpty else { return "Provider default" }
        if let known = LibraryReasoning(rawValue: raw) { return known.title }
        if let budget = UInt32(raw) {
            return "Budget · \(Int(budget).formatted()) tokens"
        }
        return humanize(raw)
    }

    /// Reasoning choices for the composer, including a budget/custom value
    /// carried over from preferences so the picker always has a matching tag.
    static func reasoningChoices(including current: String?) -> [LibraryReasoningChoice] {
        var choices = [LibraryReasoningChoice(value: nil, title: "Provider default")]
        choices.append(contentsOf: LibraryReasoning.allCases.map {
            LibraryReasoningChoice(value: $0.rawValue, title: $0.title)
        })
        if let current, !current.isEmpty, LibraryReasoning(rawValue: current) == nil {
            choices.append(LibraryReasoningChoice(value: current, title: reasoningTitle(current)))
        }
        return choices
    }

    static func trimmed(_ text: String) -> String {
        text.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

/// Transient success message shown as a banner and dismissed automatically.
struct LibraryNotice: Identifiable, Equatable, Sendable {
    let id: UUID
    let message: String

    init(message: String) {
        self.id = UUID()
        self.message = message
    }
}
