import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

// Shared vocabulary for the library: theme, wire models, and the small
// presentation helpers used across the navigation and management screens.

// MARK: - Theme

/// Retro pixel angelcore accents for the library, pulled from `AngelPalette`
/// and adapted for midnight-plum dark mode and pearl-parchment light mode.
enum LibraryTheme {
    static let sky = adaptive(AngelPalette.cerulean(.dark), AngelPalette.cerulean(.light))
    static let iris = adaptive(AngelPalette.lavender(.dark), AngelPalette.lavender(.light))
    static let violet = adaptive(AngelPalette.rose(.dark), AngelPalette.rose(.light))
    static let gold = adaptive(AngelPalette.gold(.dark), AngelPalette.gold(.light))
    static let mint = adaptive(AngelPalette.mint(.dark), AngelPalette.mint(.light))
    static let crimson = adaptive(AngelPalette.crimson(.dark), AngelPalette.crimson(.light))

    static let aurora = LinearGradient(
        colors: [sky, iris, violet], startPoint: .topLeading, endPoint: .bottomTrailing)
    static let softAurora = LinearGradient(
        colors: [iris.opacity(0.22), sky.opacity(0.10)],
        startPoint: .topLeading, endPoint: .bottomTrailing)
    static let emblem = LinearGradient(
        colors: [iris, violet, sky], startPoint: .topLeading, endPoint: .bottomTrailing)

    static func canvas(_ scheme: ColorScheme) -> Color { AngelPalette.canvas(scheme) }
    static func surface(_ scheme: ColorScheme) -> Color { AngelPalette.surface(scheme) }
    static func recessed(_ scheme: ColorScheme) -> Color { AngelPalette.recessed(scheme) }
    static func border(_ scheme: ColorScheme) -> Color { AngelPalette.border(scheme) }

    private static func adaptive(_ dark: Color, _ light: Color) -> Color {
        #if canImport(UIKit)
        return Color(uiColor: UIColor { traits in
            traits.userInterfaceStyle == .dark ? UIColor(dark) : UIColor(light)
        })
        #else
        return dark
        #endif
    }
}

extension Font {
    /// Crisp retro monospaced display voice — the app's heading and label voice.
    static func library(_ style: Font.TextStyle, _ weight: Font.Weight = .regular) -> Font {
        AngelFont.display(style, weight: weight)
    }

    /// Monospaced face for identifiers, paths and model names.
    static func libraryMono(_ style: Font.TextStyle = .caption, _ weight: Font.Weight = .regular) -> Font {
        AngelFont.mono(style, weight: weight)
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

/// Fork, promote and session delete take no body. The server ignores it.
struct LibraryEmptyBody: Encodable {}

/// Several endpoints reply with JSON `null` or a value we don't need.
struct LibraryIgnoredResponse: Decodable {
    init(from decoder: Decoder) throws {}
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

extension WireModelDetails {
    // Match ModelDetails::allows in celeste-protocol.
    func allows(_ level: LibraryReasoning) -> Bool {
        if reasoning == false { return level == .off }
        if efforts.isEmpty && !toggle && !budget { return true }
        switch level {
        case .off: return toggle || efforts.contains("none")
        case .high: return efforts.contains("high") || (toggle && efforts.isEmpty)
        case .max: return efforts.contains("max") || efforts.contains("xhigh")
        default: return efforts.contains(level.rawValue)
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
        case "xai": "SpaceXSI"
        case "grok": "Grok"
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
    static func reasoningChoices(including current: String?, details: WireModelDetails?) -> [LibraryReasoningChoice] {
        var choices = [LibraryReasoningChoice(value: nil, title: "Provider default")]
        choices.append(contentsOf: LibraryReasoning.allCases.filter { details?.allows($0) ?? true }.map {
            LibraryReasoningChoice(value: $0.rawValue, title: $0.title)
        })
        if let current, !current.isEmpty, !choices.contains(where: { $0.value == current }) {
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
