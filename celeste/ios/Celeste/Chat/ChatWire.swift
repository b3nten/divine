import Foundation

// Wire models for the v3 live thread socket.
//
// Property names and enum tags mirror the server's serde output exactly; see
// `crates/celeste-protocol/src/lib.rs`, `http.rs`, `crates/celeste-core/src`
// and `crates/celeste-agent/src/runtime/{event,history}.rs`. The server tags
// its enums (`type`/`data`, `kind`/`data`, `kind`/`role`), so decoding is
// hand-written where the shape is not a plain struct.

// MARK: - Errors

enum ChatError: LocalizedError, Equatable {
    case server(String)
    case protocolError(String)
    case offline
    case attachment(String)

    var errorDescription: String? {
        switch self {
        case .server(let message): message
        case .protocolError(let message): "Unexpected reply from Celeste: \(message)"
        case .offline: "Not connected to Celeste."
        case .attachment(let message): message
        }
    }

    /// A snapshot `error` record is a refusal (bad model, missing thread…)
    /// that reconnecting will not fix on its own.
    var isServerRefusal: Bool {
        if case .server = self { return true }
        return false
    }

    static func describe(_ error: Error) -> String {
        if let chat = error as? ChatError {
            return chat.errorDescription ?? "Chat error."
        }
        if let localized = error as? LocalizedError,
           let description = localized.errorDescription, !description.isEmpty {
            return description
        }
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain {
            return nsError.localizedDescription
        }
        let described = String(describing: error)
        return described.isEmpty ? "Something went wrong." : described
    }
}

// MARK: - Dynamic coding key

/// Serde tags and fields are matched dynamically so one decoder can read every
/// event variant without a tower of CodingKeys enums.
struct AnyKey: CodingKey {
    var stringValue: String
    var intValue: Int?

    init(_ string: String) {
        stringValue = string
        intValue = nil
    }

    init?(stringValue: String) {
        self.stringValue = stringValue
        intValue = nil
    }

    init?(intValue: Int) {
        stringValue = String(intValue)
        self.intValue = intValue
    }
}

// MARK: - Reasoning

/// `Reasoning` serializes as a word (`"high"`) or a token budget (`4000`).
enum ReasoningLevel: Hashable, Sendable {
    case off, low, medium, high, max, budget(UInt32)

    init?(wireString: String) {
        let text = wireString.trimmingCharacters(in: .whitespacesAndNewlines)
        switch text.lowercased() {
        case "off", "none", "zero": self = .off
        case "low": self = .low
        case "medium", "med": self = .medium
        case "high": self = .high
        case "max", "maximum", "xhigh": self = .max
        default:
            guard let tokens = UInt32(text) else { return nil }
            self = .budget(tokens)
        }
    }

    /// The string form accepted by the server; `nil` for an explicit budget.
    var wireString: String? {
        switch self {
        case .off: "off"
        case .low: "low"
        case .medium: "medium"
        case .high: "high"
        case .max: "max"
        case .budget: nil
        }
    }

    var preferenceValue: String? {
        if case .budget(let tokens) = self { return String(tokens) }
        return wireString
    }

    var label: String {
        switch self {
        case .off: "Off"
        case .low: "Low"
        case .medium: "Medium"
        case .high: "High"
        case .max: "Max"
        case .budget(let tokens): "\(tokens) tokens"
        }
    }
}

extension ReasoningLevel: Codable {
    init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let tokens = try? container.decode(UInt32.self) {
            self = .budget(tokens)
            return
        }
        let text = try container.decode(String.self)
        guard let parsed = ReasoningLevel(wireString: text) else {
            throw DecodingError.dataCorruptedError(
                in: container, debugDescription: "Unknown reasoning level \(text).")
        }
        self = parsed
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .budget(let tokens): try container.encode(tokens)
        default: try container.encode(wireString ?? "high")
        }
    }
}

// MARK: - Arbitrary JSON

/// Tool arguments are schemaless JSON; keep them structured for pretty
/// printing and summary extraction.
enum JSONValue: Hashable, Sendable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])
}

extension JSONValue: Codable {
    init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() {
            self = .null
        } else if let value = try? container.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? container.decode(Double.self) {
            self = .number(value)
        } else if let value = try? container.decode(String.self) {
            self = .string(value)
        } else if let value = try? container.decode([JSONValue].self) {
            self = .array(value)
        } else if let value = try? container.decode([String: JSONValue].self) {
            self = .object(value)
        } else {
            throw DecodingError.dataCorruptedError(
                in: container, debugDescription: "Unsupported JSON value.")
        }
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .null: try container.encodeNil()
        case .bool(let value): try container.encode(value)
        case .number(let value): try container.encode(value)
        case .string(let value): try container.encode(value)
        case .array(let value): try container.encode(value)
        case .object(let value): try container.encode(value)
        }
    }
}

extension JSONValue {
    static func formatNumber(_ value: Double) -> String {
        if value.isFinite, value == value.rounded(), abs(value) < 1e15 {
            return String(Int64(value))
        }
        return String(value)
    }

    static func quote(_ text: String) -> String {
        var out = "\""
        for scalar in text.unicodeScalars {
            switch scalar {
            case "\"": out += "\\\""
            case "\\": out += "\\\\"
            case "\n": out += "\\n"
            case "\r": out += "\\r"
            case "\t": out += "\\t"
            default:
                if scalar.value < 0x20 {
                    out += String(format: "\\u%04x", scalar.value)
                } else {
                    out.unicodeScalars.append(scalar)
                }
            }
        }
        return out + "\""
    }

    /// Indented, key-sorted JSON for the tool detail pane.
    func prettyJSON(indent: Int = 0) -> String {
        let pad = String(repeating: "  ", count: indent)
        switch self {
        case .null: return "null"
        case .bool(let value): return value ? "true" : "false"
        case .number(let value): return Self.formatNumber(value)
        case .string(let value): return Self.quote(value)
        case .array(let items):
            if items.isEmpty { return "[]" }
            let inner = items.map { pad + "  " + $0.prettyJSON(indent: indent + 1) }
                .joined(separator: ",\n")
            return "[\n\(inner)\n\(pad)]"
        case .object(let object):
            if object.isEmpty { return "{}" }
            let inner = object.keys.sorted().compactMap { key -> String? in
                guard let value = object[key] else { return nil }
                return pad + "  " + Self.quote(key) + ": " + value.prettyJSON(indent: indent + 1)
            }.joined(separator: ",\n")
            return "{\n\(inner)\n\(pad)}"
        }
    }

    /// A one-line hint about what a tool call is doing, taken from the most
    /// telling argument the tools use.
    var argumentSummary: String? {
        if case .string(let text) = self {
            return Self.singleLine(text)
        }
        guard case .object(let object) = self else { return nil }
        let preferred = [
            "command", "cmd", "path", "file_path", "file", "pattern", "query",
            "url", "task", "prompt", "name", "title", "description",
        ]
        for key in preferred {
            guard let value = object[key] else { continue }
            switch value {
            case .string(let text) where !text.isEmpty:
                return Self.singleLine(text)
            case .array(let items):
                let strings = items.compactMap { item -> String? in
                    if case .string(let text) = item { return text }
                    return nil
                }
                if !strings.isEmpty { return Self.singleLine(strings.joined(separator: " ")) }
            default:
                continue
            }
        }
        for key in object.keys.sorted() {
            if case .string(let text) = object[key]!, !text.isEmpty {
                return Self.singleLine(text)
            }
        }
        return nil
    }

    private static func singleLine(_ text: String) -> String {
        text.replacingOccurrences(of: "\r\n", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

// MARK: - Options and thread metadata

struct WireModelConfig: Codable, Equatable, Sendable {
    var provider: String
    var model: String
    var reasoning: ReasoningLevel?
}

struct WireSessionOptions: Codable, Equatable, Sendable {
    var provider: String
    var model: String
    var context_window: UInt32?
    var system: String?
    var reasoning: ReasoningLevel?
    var worker: WireModelConfig?

    init(
        provider: String,
        model: String,
        context_window: UInt32? = nil,
        system: String? = nil,
        reasoning: ReasoningLevel? = nil,
        worker: WireModelConfig? = nil
    ) {
        self.provider = provider
        self.model = model
        self.context_window = context_window
        self.system = system
        self.reasoning = reasoning
        self.worker = worker
    }
}

extension WireSessionOptions {
    /// Core's `SessionOptions` keeps reasoning as the string a person types;
    /// an explicit numeric budget survives as its decimal spelling.
    init(_ options: SessionOptions) {
        self.init(
            provider: options.provider,
            model: options.model,
            reasoning: options.reasoning.flatMap(ReasoningLevel.init(wireString:)),
            worker: options.worker.map {
                WireModelConfig(
                    provider: $0.provider,
                    model: $0.model,
                    reasoning: $0.reasoning.flatMap(ReasoningLevel.init(wireString:)))
            })
    }

    func core() -> SessionOptions {
        SessionOptions(
            provider: provider,
            model: model,
            reasoning: reasoning?.preferenceValue,
            worker: worker.map {
                ModelConfig(
                    provider: $0.provider,
                    model: $0.model,
                    reasoning: $0.reasoning?.preferenceValue)
            })
    }

    var modelLabel: String {
        if model.isEmpty { return "Celeste" }
        return model
    }
}

struct WireThreadInfo: Codable, Equatable, Sendable {
    var id: UInt64
    var session_id: UInt64
    var title: String
    var parent_thread_id: UInt64?
    var fork_point: Int?
    var options: WireSessionOptions
    var permission: String?
    var approval: String?

    func core() -> ThreadInfo {
        ThreadInfo(
            id: id,
            session_id: session_id,
            title: title,
            parent_thread_id: parent_thread_id,
            options: options.core(),
            permission: permission ?? "write",
            approval: approval ?? "ask")
    }
}

struct WireSessionInfo: Decodable, Equatable, Sendable {
    var id: UInt64
    var workspace_id: UInt64
    var main_thread_id: UInt64?
    var title: String
}

// MARK: - Attachments and tool payloads

struct WireAttachment: Codable, Equatable, Sendable {
    var name: String?
    var pages: UInt32?
    var media_type: String
    /// Standard base64, matching `base64_bytes` in celeste-core.
    var data: String
}

/// A decoded attachment. Bytes stay in memory with the transcript row.
struct ChatAttachment: Equatable, Sendable {
    var name: String?
    var mediaType: String
    var data: Data
    var pages: Int?

    var isImage: Bool { mediaType.hasPrefix("image/") }
    var isPDF: Bool { mediaType == "application/pdf" }
    var byteCount: Int { data.count }

    var displayName: String {
        if let name, !name.isEmpty { return name }
        if isImage { return "Image" }
        if isPDF { return "PDF" }
        return "File"
    }

    var byteCountText: String {
        ByteCountFormatter.string(fromByteCount: Int64(data.count), countStyle: .file)
    }

    var wire: WireAttachment {
        WireAttachment(
            name: name,
            pages: pages.map { UInt32($0) },
            media_type: mediaType,
            data: data.base64EncodedString())
    }

    init(name: String?, mediaType: String, data: Data, pages: Int? = nil) {
        self.name = name
        self.mediaType = mediaType
        self.data = data
        self.pages = pages
    }

    init(wire: WireAttachment) {
        name = wire.name
        mediaType = wire.media_type
        data = Data(base64Encoded: wire.data, options: .ignoreUnknownCharacters) ?? Data()
        pages = wire.pages.map(Int.init)
    }
}

struct WireToolCall: Codable, Equatable, Sendable {
    var id: String
    var name: String
    var arguments: JSONValue
    var echo: JSONValue?

    init(id: String, name: String, arguments: JSONValue = .null, echo: JSONValue? = nil) {
        self.id = id
        self.name = name
        self.arguments = arguments
        self.echo = echo
    }

    enum CodingKeys: String, CodingKey {
        case id, name, arguments, echo
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        name = try container.decode(String.self, forKey: .name)
        arguments = try container.decodeIfPresent(JSONValue.self, forKey: .arguments) ?? .null
        echo = try container.decodeIfPresent(JSONValue.self, forKey: .echo)
    }
}

enum WireToolStatus: Decodable, Equatable, Sendable {
    case ok
    case invalidArguments
    case failed
    case timedOut
    case cancelled
    case denied(String)

    enum DeniedKey: String, CodingKey {
        case denied
    }

    init(from decoder: Decoder) throws {
        if let container = try? decoder.singleValueContainer(),
           let text = try? container.decode(String.self) {
            switch text {
            case "ok": self = .ok
            case "invalid_arguments": self = .invalidArguments
            case "failed": self = .failed
            case "timed_out": self = .timedOut
            case "cancelled": self = .cancelled
            default: self = .failed
            }
            return
        }
        let container = try decoder.container(keyedBy: DeniedKey.self)
        self = .denied(try container.decode(String.self, forKey: .denied))
    }
}

struct WireDiff: Decodable, Equatable, Sendable {
    var path: String
    var before: String
    var after: String
}

struct WireTruncation: Decodable, Equatable, Sendable {
    var original_bytes: Int?
    var original_lines: Int?
}

/// Rust's `std::time::Duration` serializes as `{secs, nanos}`.
struct WireDuration: Decodable, Equatable, Sendable {
    var seconds: Double

    enum CodingKeys: String, CodingKey {
        case secs, nanos
    }

    init(from decoder: Decoder) throws {
        if let single = try? decoder.singleValueContainer(),
           let value = try? single.decode(Double.self) {
            seconds = value
            return
        }
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let secs = try container.decodeIfPresent(UInt64.self, forKey: .secs) ?? 0
        let nanos = try container.decodeIfPresent(UInt64.self, forKey: .nanos) ?? 0
        seconds = Double(secs) + Double(nanos) / 1_000_000_000
    }
}

struct WireToolOutput: Decodable, Equatable, Sendable {
    var text: String
    var annotation: String?
    var written: [String]
    var diff: WireDiff?
    var attachments: [WireAttachment]
    var truncated: WireTruncation?
    var exit_code: Int32?
    var duration: Double?

    enum CodingKeys: String, CodingKey {
        case text, annotation, written, diff, attachments, truncated, exit_code, duration
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        text = try container.decodeIfPresent(String.self, forKey: .text) ?? ""
        annotation = try container.decodeIfPresent(String.self, forKey: .annotation)
        written = try container.decodeIfPresent([String].self, forKey: .written) ?? []
        diff = try? container.decodeIfPresent(WireDiff.self, forKey: .diff)
        // Current servers send an array; older records stored one `image`.
        if let many = try? container.decodeIfPresent([WireAttachment].self, forKey: .attachments) {
            attachments = many
        } else if let one = try? container.decodeIfPresent(WireAttachment.self, forKey: .attachments) {
            attachments = [one]
        } else {
            attachments = []
        }
        truncated = try? container.decodeIfPresent(WireTruncation.self, forKey: .truncated)
        exit_code = try? container.decodeIfPresent(Int32.self, forKey: .exit_code)
        duration = (try? container.decodeIfPresent(WireDuration.self, forKey: .duration))?.seconds
    }

    init(
        text: String,
        annotation: String? = nil,
        written: [String] = [],
        diff: WireDiff? = nil,
        attachments: [WireAttachment] = [],
        truncated: WireTruncation? = nil,
        exit_code: Int32? = nil,
        duration: Double? = nil
    ) {
        self.text = text
        self.annotation = annotation
        self.written = written
        self.diff = diff
        self.attachments = attachments
        self.truncated = truncated
        self.exit_code = exit_code
        self.duration = duration
    }
}

struct WireToolResult: Decodable, Equatable, Sendable {
    var id: String
    var tool: String
    var status: WireToolStatus
    var output: WireToolOutput
    var failure: String?

    enum CodingKeys: String, CodingKey {
        case id, tool, status, output, failure
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        tool = try container.decode(String.self, forKey: .tool)
        status = try container.decode(WireToolStatus.self, forKey: .status)
        output = try container.decodeIfPresent(WireToolOutput.self, forKey: .output)
            ?? WireToolOutput(text: "")
        failure = try? container.decodeIfPresent(String.self, forKey: .failure)
    }

    init(id: String, tool: String, status: WireToolStatus, output: WireToolOutput, failure: String? = nil) {
        self.id = id
        self.tool = tool
        self.status = status
        self.output = output
        self.failure = failure
    }
}

// MARK: - Messages

enum WireUserPart: Codable, Equatable, Sendable {
    case text(String)
    case attachment(WireAttachment)
    case unknown(kind: String)

    enum CodingKeys: String, CodingKey {
        case kind, text, name, pages, media_type, data
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "text":
            self = .text(try container.decodeIfPresent(String.self, forKey: .text) ?? "")
        case "attachment", "image":
            self = .attachment(try WireAttachment(from: decoder))
        default:
            self = .unknown(kind: kind)
        }
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .text(let text):
            try container.encode("text", forKey: .kind)
            try container.encode(text, forKey: .text)
        case .attachment(let attachment):
            try container.encode("attachment", forKey: .kind)
            try container.encodeIfPresent(attachment.name, forKey: .name)
            try container.encodeIfPresent(attachment.pages, forKey: .pages)
            try container.encode(attachment.media_type, forKey: .media_type)
            try container.encode(attachment.data, forKey: .data)
        case .unknown(let kind):
            try container.encode(kind, forKey: .kind)
        }
    }
}

struct WireUsage: Decodable, Equatable, Sendable {
    var input_tokens: UInt32
    var output_tokens: UInt32
    var cached_input_tokens: UInt32?
    var reasoning_tokens: UInt32?

    enum CodingKeys: String, CodingKey {
        case input_tokens, output_tokens, cached_input_tokens, reasoning_tokens
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        input_tokens = try container.decodeIfPresent(UInt32.self, forKey: .input_tokens) ?? 0
        output_tokens = try container.decodeIfPresent(UInt32.self, forKey: .output_tokens) ?? 0
        cached_input_tokens = try? container.decodeIfPresent(UInt32.self, forKey: .cached_input_tokens)
        reasoning_tokens = try? container.decodeIfPresent(UInt32.self, forKey: .reasoning_tokens)
    }

    init(input_tokens: UInt32, output_tokens: UInt32, cached_input_tokens: UInt32? = nil, reasoning_tokens: UInt32? = nil) {
        self.input_tokens = input_tokens
        self.output_tokens = output_tokens
        self.cached_input_tokens = cached_input_tokens
        self.reasoning_tokens = reasoning_tokens
    }
}

enum WireAssistantPart: Decodable, Equatable, Sendable {
    case text(String)
    case reasoning(String)
    case toolCall(WireToolCall)
    case signature(String)
    case unknown(kind: String)

    enum CodingKeys: String, CodingKey {
        case kind, text, data
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "text":
            self = .text(try container.decodeIfPresent(String.self, forKey: .text) ?? "")
        case "reasoning":
            self = .reasoning(try container.decodeIfPresent(String.self, forKey: .text) ?? "")
        case "tool_call":
            self = .toolCall(try WireToolCall(from: decoder))
        case "signature":
            self = .signature(try container.decodeIfPresent(String.self, forKey: .data) ?? "")
        default:
            self = .unknown(kind: kind)
        }
    }
}

struct WireAssistantMessage: Decodable, Equatable, Sendable {
    var parts: [WireAssistantPart]
    var stop: JSONValue?
    var usage: WireUsage?

    enum CodingKeys: String, CodingKey {
        case parts, stop, usage
    }

    init(parts: [WireAssistantPart], stop: JSONValue? = nil, usage: WireUsage? = nil) {
        self.parts = parts
        self.stop = stop
        self.usage = usage
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        parts = try container.decodeIfPresent([WireAssistantPart].self, forKey: .parts) ?? []
        stop = try? container.decodeIfPresent(JSONValue.self, forKey: .stop)
        usage = try? container.decodeIfPresent(WireUsage.self, forKey: .usage)
    }
}

struct WireNotice: Equatable, Sendable {
    var kind: String
    var title: String?
    var body: String
    var meta: [String: JSONValue]

    init(kind: String, title: String? = nil, body: String, meta: [String: JSONValue] = [:]) {
        self.kind = kind
        self.title = title
        self.body = body
        self.meta = meta
    }
}

enum WireMessage: Decodable, Equatable, Sendable {
    case system(String)
    case user(text: String, attachments: [ChatAttachment])
    case assistant(WireAssistantMessage)
    case tool([WireToolResult])
    case notice(WireNotice)
    case unknown(role: String)

    enum CodingKeys: String, CodingKey {
        case role, text, parts, results, stop, usage, kind, title, body, meta, subagent_report
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let role = try container.decode(String.self, forKey: .role)
        switch role {
        case "system":
            let text = try container.decodeIfPresent(String.self, forKey: .text) ?? ""
            self = .system(text)
        case "user":
            let parts = try container.decodeIfPresent([WireUserPart].self, forKey: .parts)
            var text = ""
            var attachments: [ChatAttachment] = []
            if let parts {
                for part in parts {
                    switch part {
                    case .text(let value): text += value
                    case .attachment(let wire): attachments.append(ChatAttachment(wire: wire))
                    case .unknown: continue
                    }
                }
            } else if let legacy = try? container.decodeIfPresent(String.self, forKey: .text) {
                text = legacy
            }
            let report = try container.decodeIfPresent(Bool.self, forKey: .subagent_report) ?? false
            if report {
                self = .notice(WireNotice(kind: "subagent.report", title: nil, body: text))
            } else {
                self = .user(text: text, attachments: attachments)
            }
        case "assistant":
            if let parts = try container.decodeIfPresent([WireAssistantPart].self, forKey: .parts) {
                var message = WireAssistantMessage(parts: parts)
                message.stop = try? container.decodeIfPresent(JSONValue.self, forKey: .stop)
                message.usage = try? container.decodeIfPresent(WireUsage.self, forKey: .usage)
                self = .assistant(message)
            } else {
                let text = try container.decodeIfPresent(String.self, forKey: .text) ?? ""
                self = .assistant(WireAssistantMessage(parts: [.text(text)]))
            }
        case "tool":
            if let results = try container.decodeIfPresent([WireToolResult].self, forKey: .results) {
                self = .tool(results)
            } else {
                self = .tool([])
            }
        case "notice":
            let kind = try container.decodeIfPresent(String.self, forKey: .kind) ?? "notice"
            let title = try container.decodeIfPresent(String.self, forKey: .title)
            let body = try container.decodeIfPresent(String.self, forKey: .body) ?? ""
            let meta = (try? container.decodeIfPresent([String: JSONValue].self, forKey: .meta)) ?? [:]
            self = .notice(WireNotice(kind: kind, title: title, body: body, meta: meta))
        default:
            self = .unknown(role: role)
        }
    }
}

// MARK: - Notices (ported from celeste-client display.rs)

struct NoticePresentation: Equatable, Sendable {
    var label: String
    var body: String
    var expandedByDefault: Bool
}

extension WireNotice {
    var presentation: NoticePresentation {
        let rawTitle = title.map { value -> String in
            if value.hasPrefix("Subagent ") {
                return String(value.dropFirst("Subagent ".count))
            }
            return value
        }
        let metaChild: String? = {
            if case .string(let child)? = meta["child"], !child.isEmpty { return child }
            return nil
        }()
        let child: String? = metaChild ?? {
            guard let title = rawTitle, title != "awaiting answer" else { return nil }
            for separator in [" · ", " asks", " stopped", " failed"] {
                if let range = title.range(of: separator) {
                    let name = String(title[..<range.lowerBound])
                    if !name.isEmpty { return name }
                }
            }
            return nil
        }()
        let role: String? = {
            if case .string(let role)? = meta["role"], !role.isEmpty, role != "worker" {
                return role
            }
            return nil
        }()
        let label: String
        switch kind {
        case "subagent.question":
            label = child.map { "\($0) asks" } ?? "Worker asks"
        case "subagent.waiting":
            label = child.map { "\($0) awaiting answer" } ?? "Awaiting answer"
        case "subagent.error":
            let stopped = rawTitle?.contains("stopped") ?? false
            switch (child, stopped) {
            case (let child?, true): label = "\(child) stopped"
            case (let child?, false): label = "\(child) failed"
            case (nil, true): label = "Worker stopped"
            case (nil, false): label = "Worker failed"
            }
        case "subagent.report":
            switch (child, role) {
            case (let child?, let role?): label = "\(child) · \(role)"
            case (let child?, nil): label = child
            case (nil, _): label = rawTitle ?? "Worker"
            }
        default:
            label = rawTitle ?? "Notice"
        }
        let expandedByDefault = ["subagent.question", "subagent.error", "subagent.waiting"].contains(kind)
            || rawTitle.map { title in
                title.contains(" asks (")
                    || title == "awaiting answer"
                    || title.hasSuffix(" failed")
                    || title.hasSuffix("stopped at the round limit")
            } ?? false
        return NoticePresentation(
            label: label,
            body: body.trimmingCharacters(in: .whitespacesAndNewlines),
            expandedByDefault: expandedByDefault)
    }
}

// MARK: - History items

enum WireCompactionOutcome: Decodable, Equatable, Sendable {
    case completed(summary: String, coveredMessages: Int, estimatedTokens: Int)
    case failed(error: String)
    case cancelled
    case unknown(kind: String)

    enum CodingKeys: String, CodingKey {
        case kind, data
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "completed":
            let data = try container.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            self = .completed(
                summary: try data.decodeIfPresent(String.self, forKey: AnyKey("summary")) ?? "",
                coveredMessages: try data.decodeIfPresent(Int.self, forKey: AnyKey("covered_messages")) ?? 0,
                estimatedTokens: try data.decodeIfPresent(Int.self, forKey: AnyKey("estimated_tokens")) ?? 0)
        case "failed":
            let data = try container.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            self = .failed(error: try data.decodeIfPresent(String.self, forKey: AnyKey("error")) ?? "")
        case "cancelled":
            self = .cancelled
        default:
            self = .unknown(kind: kind)
        }
    }
}

enum WireCompactionRecord: Decodable, Equatable, Sendable {
    case started(id: UInt64, automatic: Bool, instructions: String?)
    case ended(id: UInt64, outcome: WireCompactionOutcome)
    case unknown(kind: String)

    enum CodingKeys: String, CodingKey {
        case kind, data
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "started":
            let data = try container.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            self = .started(
                id: try data.decode(UInt64.self, forKey: AnyKey("id")),
                automatic: try data.decodeIfPresent(Bool.self, forKey: AnyKey("automatic")) ?? false,
                instructions: try data.decodeIfPresent(String.self, forKey: AnyKey("instructions")))
        case "ended":
            let data = try container.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            self = .ended(
                id: try data.decode(UInt64.self, forKey: AnyKey("id")),
                outcome: try data.decode(WireCompactionOutcome.self, forKey: AnyKey("outcome")))
        default:
            self = .unknown(kind: kind)
        }
    }
}

struct WireConfiguredEntry: Decodable, Equatable, Sendable {
    var provider: String
    var model: String
    var context_window: UInt32?
    var reasoning: ReasoningLevel?

    enum CodingKeys: String, CodingKey {
        case provider, model, context_window, reasoning
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        provider = try container.decodeIfPresent(String.self, forKey: .provider) ?? ""
        model = try container.decodeIfPresent(String.self, forKey: .model) ?? ""
        context_window = try? container.decodeIfPresent(UInt32.self, forKey: .context_window)
        reasoning = try? container.decodeIfPresent(ReasoningLevel.self, forKey: .reasoning)
    }
}

struct WireStatusReport: Decodable, Equatable, Sendable {
    var summary: String
    var completed: [String]
    var in_progress: [String]
    var blockers: [String]
    var next_steps: [String]

    enum CodingKeys: String, CodingKey {
        case summary, completed, in_progress, blockers, next_steps
    }

    init(
        summary: String,
        completed: [String] = [],
        in_progress: [String] = [],
        blockers: [String] = [],
        next_steps: [String] = []
    ) {
        self.summary = summary
        self.completed = completed
        self.in_progress = in_progress
        self.blockers = blockers
        self.next_steps = next_steps
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        summary = try container.decodeIfPresent(String.self, forKey: .summary) ?? ""
        completed = try container.decodeIfPresent([String].self, forKey: .completed) ?? []
        in_progress = try container.decodeIfPresent([String].self, forKey: .in_progress) ?? []
        blockers = try container.decodeIfPresent([String].self, forKey: .blockers) ?? []
        next_steps = try container.decodeIfPresent([String].self, forKey: .next_steps) ?? []
    }
}

enum WireStatusRecord: Decodable, Equatable, Sendable {
    case requested(id: UInt64)
    case received(id: UInt64, report: WireStatusReport)
    case failed(id: UInt64, error: String)
    case unknown(kind: String)

    enum CodingKeys: String, CodingKey {
        case kind, data
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "requested":
            let data = try container.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            self = .requested(id: try data.decode(UInt64.self, forKey: AnyKey("id")))
        case "received":
            let data = try container.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            self = .received(
                id: try data.decode(UInt64.self, forKey: AnyKey("id")),
                report: try data.decode(WireStatusReport.self, forKey: AnyKey("report")))
        case "failed":
            let data = try container.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            self = .failed(
                id: try data.decode(UInt64.self, forKey: AnyKey("id")),
                error: try data.decodeIfPresent(String.self, forKey: AnyKey("error")) ?? "")
        default:
            self = .unknown(kind: kind)
        }
    }
}

enum WireServerExtension: Decodable, Equatable, Sendable {
    case status(WireStatusRecord)
    case unknown(kind: String)

    enum CodingKeys: String, CodingKey {
        case kind, data
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        if kind == "status" {
            self = .status(try container.decode(WireStatusRecord.self, forKey: .data))
        } else {
            self = .unknown(kind: kind)
        }
    }
}

enum WireServerItem: Decodable, Equatable, Sendable {
    case message(WireMessage)
    case compaction(WireCompactionRecord)
    case configured(WireConfiguredEntry)
    case custom(WireServerExtension)
    case unknown(kind: String)

    enum CodingKeys: String, CodingKey {
        case kind, data
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "message":
            self = .message(try container.decode(WireMessage.self, forKey: .data))
        case "compaction":
            self = .compaction(try container.decode(WireCompactionRecord.self, forKey: .data))
        case "configured":
            self = .configured(try container.decode(WireConfiguredEntry.self, forKey: .data))
        case "custom":
            self = .custom(try container.decode(WireServerExtension.self, forKey: .data))
        default:
            self = .unknown(kind: kind)
        }
    }
}

// MARK: - Snapshot

struct WireTurnStatus: Decodable, Equatable, Sendable {
    var active: UInt64?
    var last_outcome: String?

    init(active: UInt64? = nil, last_outcome: String? = nil) {
        self.active = active
        self.last_outcome = last_outcome
    }

    enum CodingKeys: String, CodingKey {
        case active, last_outcome
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        active = try container.decodeIfPresent(UInt64.self, forKey: .active)
        last_outcome = try container.decodeIfPresent(String.self, forKey: .last_outcome)
    }
}

struct WirePendingMessage: Decodable, Equatable, Sendable {
    var id: UInt64
    var kind: String
    var text: String

    enum CodingKeys: String, CodingKey {
        case id, kind, text
    }

    init(id: UInt64, kind: String, text: String) {
        self.id = id
        self.kind = kind
        self.text = text
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(UInt64.self, forKey: .id)
        kind = try container.decodeIfPresent(String.self, forKey: .kind) ?? "say"
        text = try container.decodeIfPresent(String.self, forKey: .text) ?? ""
    }

    var isInterjection: Bool { kind == "interject" }
}

struct WireSnapshotStart: Decodable, Equatable, Sendable {
    var id: UInt64
    var options: WireSessionOptions
    var permission: String
    var approval: String
    var count: Int
    var active: Bool
    var turn: WireTurnStatus
    var pending: [WirePendingMessage]

    enum CodingKeys: String, CodingKey {
        case id, options, permission, approval, count, active, turn, pending
    }

    init(
        id: UInt64,
        options: WireSessionOptions,
        permission: String = "write",
        approval: String = "ask",
        count: Int = 0,
        active: Bool = false,
        turn: WireTurnStatus = WireTurnStatus(),
        pending: [WirePendingMessage] = []
    ) {
        self.id = id
        self.options = options
        self.permission = permission
        self.approval = approval
        self.count = count
        self.active = active
        self.turn = turn
        self.pending = pending
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(UInt64.self, forKey: .id)
        options = try container.decode(WireSessionOptions.self, forKey: .options)
        permission = try container.decodeIfPresent(String.self, forKey: .permission) ?? "write"
        approval = try container.decodeIfPresent(String.self, forKey: .approval) ?? "ask"
        count = try container.decodeIfPresent(Int.self, forKey: .count) ?? 0
        active = try container.decodeIfPresent(Bool.self, forKey: .active) ?? false
        turn = try container.decodeIfPresent(WireTurnStatus.self, forKey: .turn) ?? WireTurnStatus()
        pending = try container.decodeIfPresent([WirePendingMessage].self, forKey: .pending) ?? []
    }
}

enum WireSnapshot: Decodable, Equatable, Sendable {
    case start(WireSnapshotStart)
    case end
    case error(String)

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: AnyKey.self)
        let type = try container.decode(String.self, forKey: AnyKey("type"))
        switch type {
        case "start":
            self = .start(try WireSnapshotStart(from: decoder))
        case "end":
            self = .end
        case "error":
            self = .error(try container.decodeIfPresent(String.self, forKey: AnyKey("error")) ?? "The server refused the thread.")
        default:
            throw ChatError.protocolError("Unknown snapshot record \"\(type)\".")
        }
    }
}

// MARK: - Live events

enum WireDelta: Decodable, Equatable, Sendable {
    case text(String)
    case reasoning(String)
    case toolCallStarted(id: String, name: String)
    case toolCallArguments(id: String, arguments: JSONValue)
    case unknown(kind: String)

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: AnyKey.self)
        let kind = try container.decode(String.self, forKey: AnyKey("kind"))
        switch kind {
        case "text":
            self = .text(try container.decodeIfPresent(String.self, forKey: AnyKey("text")) ?? "")
        case "reasoning":
            self = .reasoning(try container.decodeIfPresent(String.self, forKey: AnyKey("text")) ?? "")
        case "tool_call_started":
            self = .toolCallStarted(
                id: try container.decodeIfPresent(String.self, forKey: AnyKey("id")) ?? "",
                name: try container.decodeIfPresent(String.self, forKey: AnyKey("name")) ?? "")
        case "tool_call_arguments":
            self = .toolCallArguments(
                id: try container.decodeIfPresent(String.self, forKey: AnyKey("id")) ?? "",
                arguments: try container.decodeIfPresent(JSONValue.self, forKey: AnyKey("arguments")) ?? .null)
        default:
            self = .unknown(kind: kind)
        }
    }
}

struct WireSubagentInstance: Decodable, Equatable, Sendable, Identifiable {
    var id: String
    var role: String
    var model: String
    var task: String
    var running: Bool
    var queued: Int

    enum CodingKeys: String, CodingKey {
        case id, role, model, task, running, queued
    }

    init(id: String, role: String, model: String = "", task: String, running: Bool, queued: Int = 0) {
        self.id = id
        self.role = role
        self.model = model
        self.task = task
        self.running = running
        self.queued = queued
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decodeIfPresent(String.self, forKey: .id) ?? ""
        role = try container.decodeIfPresent(String.self, forKey: .role) ?? ""
        model = try container.decodeIfPresent(String.self, forKey: .model) ?? ""
        task = try container.decodeIfPresent(String.self, forKey: .task) ?? ""
        running = try container.decodeIfPresent(Bool.self, forKey: .running) ?? false
        queued = try container.decodeIfPresent(Int.self, forKey: .queued) ?? 0
    }
}

enum WireEventKind: Decodable, Equatable, Sendable {
    case turnStarted(turn: UInt64)
    case reasoningRequested
    case delta(WireDelta)
    case committed(WireMessage)
    case queueUpdated([WirePendingMessage])
    case queueDropRejected(id: UInt64, reason: String)
    case steerRejected(reason: String)
    case retryRejected(reason: String)
    case turnFinished(turn: UInt64, outcome: String)
    case compactionStarted(id: UInt64, automatic: Bool, instructions: String?)
    case compactionEnded(id: UInt64, outcome: WireCompactionOutcome)
    case toolRequested(WireToolCall)
    case toolFinished(WireToolResult)
    case configured(model: String, provider: String, contextWindow: UInt32?, reasoning: ReasoningLevel?)
    case configureFailed(reason: String)
    case subagentActivity(running: Int, waiting: Bool, instances: [WireSubagentInstance])
    case childSpawned(child: UInt64)
    case childSaid(child: UInt64, text: String)
    case childStopped(child: UInt64, error: String?)
    case failed(error: String)
    case idle(reason: String)
    case unknown(kind: String)

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: AnyKey.self)
        let kind = try container.decode(String.self, forKey: AnyKey("kind"))
        switch kind {
        case "turn_started":
            self = .turnStarted(turn: try container.decodeIfPresent(UInt64.self, forKey: AnyKey("turn")) ?? 0)
        case "reasoning_requested":
            self = .reasoningRequested
        case "delta":
            self = .delta(try container.decode(WireDelta.self, forKey: AnyKey("delta")))
        case "committed":
            self = .committed(try container.decode(WireMessage.self, forKey: AnyKey("content")))
        case "queue_updated":
            self = .queueUpdated(
                try container.decodeIfPresent([WirePendingMessage].self, forKey: AnyKey("pending")) ?? [])
        case "queue_drop_rejected":
            self = .queueDropRejected(
                id: try container.decodeIfPresent(UInt64.self, forKey: AnyKey("id")) ?? 0,
                reason: try container.decodeIfPresent(String.self, forKey: AnyKey("reason")) ?? "")
        case "steer_rejected":
            self = .steerRejected(
                reason: try container.decodeIfPresent(String.self, forKey: AnyKey("reason")) ?? "")
        case "retry_rejected":
            self = .retryRejected(
                reason: try container.decodeIfPresent(String.self, forKey: AnyKey("reason")) ?? "")
        case "turn_finished":
            self = .turnFinished(
                turn: try container.decodeIfPresent(UInt64.self, forKey: AnyKey("turn")) ?? 0,
                outcome: try container.decodeIfPresent(String.self, forKey: AnyKey("outcome")) ?? "")
        case "compaction_started":
            self = .compactionStarted(
                id: try container.decodeIfPresent(UInt64.self, forKey: AnyKey("id")) ?? 0,
                automatic: try container.decodeIfPresent(Bool.self, forKey: AnyKey("automatic")) ?? false,
                instructions: try container.decodeIfPresent(String.self, forKey: AnyKey("instructions")))
        case "compaction_ended":
            self = .compactionEnded(
                id: try container.decodeIfPresent(UInt64.self, forKey: AnyKey("id")) ?? 0,
                outcome: try container.decode(WireCompactionOutcome.self, forKey: AnyKey("outcome")))
        case "tool_requested":
            self = .toolRequested(try container.decode(WireToolCall.self, forKey: AnyKey("call")))
        case "tool_finished":
            // Newtype variant: the result's fields are inlined into the event.
            self = .toolFinished(try WireToolResult(from: decoder))
        case "configured":
            self = .configured(
                model: try container.decodeIfPresent(String.self, forKey: AnyKey("model")) ?? "",
                provider: try container.decodeIfPresent(String.self, forKey: AnyKey("provider")) ?? "",
                contextWindow: try? container.decodeIfPresent(UInt32.self, forKey: AnyKey("context_window")),
                reasoning: try? container.decodeIfPresent(ReasoningLevel.self, forKey: AnyKey("reasoning")))
        case "configure_failed":
            self = .configureFailed(
                reason: try container.decodeIfPresent(String.self, forKey: AnyKey("reason")) ?? "")
        case "subagent_activity":
            self = .subagentActivity(
                running: try container.decodeIfPresent(Int.self, forKey: AnyKey("running")) ?? 0,
                waiting: try container.decodeIfPresent(Bool.self, forKey: AnyKey("waiting")) ?? false,
                instances: try container.decodeIfPresent([WireSubagentInstance].self, forKey: AnyKey("instances")) ?? [])
        case "child_spawned":
            self = .childSpawned(child: try container.decodeIfPresent(UInt64.self, forKey: AnyKey("child")) ?? 0)
        case "child_said":
            self = .childSaid(
                child: try container.decodeIfPresent(UInt64.self, forKey: AnyKey("child")) ?? 0,
                text: try container.decodeIfPresent(String.self, forKey: AnyKey("text")) ?? "")
        case "child_stopped":
            self = .childStopped(
                child: try container.decodeIfPresent(UInt64.self, forKey: AnyKey("child")) ?? 0,
                error: try container.decodeIfPresent(String.self, forKey: AnyKey("error")))
        case "failed":
            self = .failed(error: try container.decodeIfPresent(String.self, forKey: AnyKey("error")) ?? "")
        case "idle":
            self = .idle(reason: try container.decodeIfPresent(String.self, forKey: AnyKey("reason")) ?? "")
        default:
            self = .unknown(kind: kind)
        }
    }
}

struct WireAgentEvent: Decodable, Equatable, Sendable {
    var thread: UInt64
    var kind: WireEventKind
}

struct WireApproval: Decodable, Equatable, Sendable {
    var id: UInt64
    var subagent: String?
    var call: WireToolCall
    var reason: String?

    enum CodingKeys: String, CodingKey {
        case id, subagent, call, reason
    }

    init(id: UInt64, subagent: String? = nil, call: WireToolCall, reason: String? = nil) {
        self.id = id
        self.subagent = subagent
        self.call = call
        self.reason = reason
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(UInt64.self, forKey: .id)
        subagent = try container.decodeIfPresent(String.self, forKey: .subagent)
        call = try container.decode(WireToolCall.self, forKey: .call)
        reason = try container.decodeIfPresent(String.self, forKey: .reason)
    }
}

enum WireReviewEvent: Decodable, Equatable, Sendable {
    case started(callID: String, tool: String, gateReason: String)
    case finished(callID: String, tool: String, decision: String, reason: String)
    case failed(callID: String, tool: String, error: String)
    case unknown(phase: String)

    var callID: String {
        switch self {
        case .started(let callID, _, _), .finished(let callID, _, _, _), .failed(let callID, _, _):
            callID
        case .unknown:
            ""
        }
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: AnyKey.self)
        let phase = try container.decode(String.self, forKey: AnyKey("phase"))
        let callID = try container.decodeIfPresent(String.self, forKey: AnyKey("call_id")) ?? ""
        let tool = try container.decodeIfPresent(String.self, forKey: AnyKey("tool")) ?? ""
        switch phase {
        case "started":
            self = .started(
                callID: callID,
                tool: tool,
                gateReason: try container.decodeIfPresent(String.self, forKey: AnyKey("gate_reason")) ?? "")
        case "finished":
            self = .finished(
                callID: callID,
                tool: tool,
                decision: try container.decodeIfPresent(String.self, forKey: AnyKey("decision")) ?? "",
                reason: try container.decodeIfPresent(String.self, forKey: AnyKey("reason")) ?? "")
        case "failed":
            self = .failed(
                callID: callID,
                tool: tool,
                error: try container.decodeIfPresent(String.self, forKey: AnyKey("error")) ?? "")
        default:
            self = .unknown(phase: phase)
        }
    }
}

enum WireServerEvent: Decodable, Equatable, Sendable {
    case agent(WireAgentEvent)
    case workerWarning(String)
    case item(WireServerItem)
    case approval(WireApproval)
    case review(WireReviewEvent)
    case settled(UInt64)
    case sessionUpdated(WireSessionInfo)
    case threadUpdated(WireThreadInfo)
    case unknown(type: String)

    enum CodingKeys: String, CodingKey {
        case type, data
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "agent":
            self = .agent(try container.decode(WireAgentEvent.self, forKey: .data))
        case "worker_warning":
            self = .workerWarning(try container.decodeIfPresent(String.self, forKey: .data) ?? "")
        case "item":
            self = .item(try container.decode(WireServerItem.self, forKey: .data))
        case "approval":
            self = .approval(try container.decode(WireApproval.self, forKey: .data))
        case "review":
            self = .review(try container.decode(WireReviewEvent.self, forKey: .data))
        case "settled":
            self = .settled(try container.decode(UInt64.self, forKey: .data))
        case "session_updated":
            self = .sessionUpdated(try container.decode(WireSessionInfo.self, forKey: .data))
        case "thread_updated":
            self = .threadUpdated(try container.decode(WireThreadInfo.self, forKey: .data))
        default:
            self = .unknown(type: type)
        }
    }
}

// MARK: - Provider catalog

struct WireModelDetails: Decodable, Equatable, Sendable {
    var context: UInt32?
    var max_output: UInt32?
    var text: Bool?
    var reasoning: Bool?
    var tools: Bool?
    var image: Bool
    var pdf: Bool
    var deprecated: Bool
    var efforts: [String]
    var toggle: Bool
    var budget: Bool

    enum CodingKeys: String, CodingKey {
        case context, max_output, text, reasoning, tools, image, pdf, deprecated, efforts, toggle, budget
    }

    init(
        context: UInt32? = nil,
        max_output: UInt32? = nil,
        text: Bool? = nil,
        reasoning: Bool? = nil,
        tools: Bool? = nil,
        image: Bool = false,
        pdf: Bool = false,
        deprecated: Bool = false,
        efforts: [String] = [],
        toggle: Bool = false,
        budget: Bool = false
    ) {
        self.context = context
        self.max_output = max_output
        self.text = text
        self.reasoning = reasoning
        self.tools = tools
        self.image = image
        self.pdf = pdf
        self.deprecated = deprecated
        self.efforts = efforts
        self.toggle = toggle
        self.budget = budget
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        context = try? container.decodeIfPresent(UInt32.self, forKey: .context)
        max_output = try? container.decodeIfPresent(UInt32.self, forKey: .max_output)
        text = try? container.decodeIfPresent(Bool.self, forKey: .text)
        reasoning = try? container.decodeIfPresent(Bool.self, forKey: .reasoning)
        tools = try? container.decodeIfPresent(Bool.self, forKey: .tools)
        image = try container.decodeIfPresent(Bool.self, forKey: .image) ?? false
        pdf = try container.decodeIfPresent(Bool.self, forKey: .pdf) ?? false
        deprecated = try container.decodeIfPresent(Bool.self, forKey: .deprecated) ?? false
        efforts = try container.decodeIfPresent([String].self, forKey: .efforts) ?? []
        toggle = try container.decodeIfPresent(Bool.self, forKey: .toggle) ?? false
        budget = try container.decodeIfPresent(Bool.self, forKey: .budget) ?? false
    }
}

struct WireProviderInfo: Decodable, Equatable, Sendable, Identifiable {
    var id: String
    var models: [String]
    var details: [String: WireModelDetails]

    enum CodingKeys: String, CodingKey {
        case id, models, details
    }

    init(id: String, models: [String], details: [String: WireModelDetails] = [:]) {
        self.id = id
        self.models = models
        self.details = details
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decodeIfPresent(String.self, forKey: .id) ?? ""
        models = try container.decodeIfPresent([String].self, forKey: .models) ?? []
        details = try container.decodeIfPresent([String: WireModelDetails].self, forKey: .details) ?? [:]
    }
}

// MARK: - Outgoing commands

struct ChatUserMessage: Equatable, Sendable {
    var text: String?
    var attachments: [ChatAttachment]

    init(text: String? = nil, attachments: [ChatAttachment] = []) {
        self.text = text
        self.attachments = attachments
    }

    var parts: [WireUserPart] {
        var parts: [WireUserPart] = []
        if let text, !text.isEmpty { parts.append(.text(text)) }
        parts.append(contentsOf: attachments.map { .attachment($0.wire) })
        return parts
    }

    var isEmpty: Bool {
        let hasText = !(text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return !hasText && attachments.isEmpty
    }
}

/// `Open` is sent bare (not wrapped in `ClientCommand`).
enum ChatOpen: Encodable, Equatable {
    case attach(id: UInt64)
    case create(sessionID: UInt64?, options: WireSessionOptions, permission: String?, approval: String?)

    enum CodingKeys: String, CodingKey {
        case op, id, session_id, options, permission, approval
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .attach(let id):
            try container.encode("attach", forKey: .op)
            try container.encode(id, forKey: .id)
        case .create(let sessionID, let options, let permission, let approval):
            try container.encode("create", forKey: .op)
            if let sessionID {
                try container.encode(sessionID, forKey: .session_id)
            } else {
                try container.encodeNil(forKey: .session_id)
            }
            try container.encode(options, forKey: .options)
            try container.encodeIfPresent(permission, forKey: .permission)
            try container.encodeIfPresent(approval, forKey: .approval)
        }
    }
}

struct ChatSettingsChange: Encodable, Equatable {
    var model: String?
    var reasoning: ReasoningLevel?
}

/// `ClientCommand` is adjacently tagged: `{"type":"agent","data":{…}}` and
/// `{"type":"decide","data":{"id":…,"allow":…}}`.
enum ChatClientCommand: Encodable, Equatable {
    case say(ChatUserMessage)
    case interject(ChatUserMessage)
    case dropQueued(id: UInt64)
    case retry
    case compact(instructions: String)
    case cancel(scope: String)
    case configure(ChatSettingsChange)
    case decide(id: UInt64, allow: Bool)

    enum CodingKeys: String, CodingKey {
        case type, data
    }

    func encode(to encoder: Encoder) throws {
        var root = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .decide(let id, let allow):
            try root.encode("decide", forKey: .type)
            var data = root.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try data.encode(id, forKey: AnyKey("id"))
            try data.encode(allow, forKey: AnyKey("allow"))
        case .say(let message), .interject(let message):
            try root.encode("agent", forKey: .type)
            var data = root.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            let kind: String
            if case .interject = self { kind = "interject" } else { kind = "say" }
            try data.encode(kind, forKey: AnyKey("kind"))
            var body = data.nestedContainer(keyedBy: AnyKey.self, forKey: AnyKey("message"))
            try body.encode("user", forKey: AnyKey("role"))
            try body.encode(message.parts, forKey: AnyKey("parts"))
        case .dropQueued(let id):
            try root.encode("agent", forKey: .type)
            var data = root.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try data.encode("drop_queued", forKey: AnyKey("kind"))
            try data.encode(id, forKey: AnyKey("id"))
        case .retry:
            try root.encode("agent", forKey: .type)
            var data = root.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try data.encode("retry", forKey: AnyKey("kind"))
        case .compact(let instructions):
            try root.encode("agent", forKey: .type)
            var data = root.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try data.encode("compact", forKey: AnyKey("kind"))
            try data.encode(instructions, forKey: AnyKey("instructions"))
        case .cancel(let scope):
            try root.encode("agent", forKey: .type)
            var data = root.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try data.encode("cancel", forKey: AnyKey("kind"))
            try data.encode(scope, forKey: AnyKey("scope"))
        case .configure(let settings):
            try root.encode("agent", forKey: .type)
            var data = root.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try data.encode("configure", forKey: AnyKey("kind"))
            var body = data.nestedContainer(keyedBy: AnyKey.self, forKey: AnyKey("settings"))
            if let model = settings.model {
                try body.encode(model, forKey: AnyKey("model"))
            } else {
                try body.encodeNil(forKey: AnyKey("model"))
            }
            if let reasoning = settings.reasoning {
                try body.encode(reasoning, forKey: AnyKey("reasoning"))
            } else {
                try body.encodeNil(forKey: AnyKey("reasoning"))
            }
        }
    }
}

/// PATCH /v3/threads/{id}; the server denies unknown fields, so omitted keys
/// must stay omitted.
struct ChatUpdateThread: Encodable, Equatable {
    var permission: String?
    var approval: String?

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: AnyKey.self)
        try container.encodeIfPresent(permission, forKey: AnyKey("permission"))
        try container.encodeIfPresent(approval, forKey: AnyKey("approval"))
    }
}

struct ChatEmptyBody: Encodable {}

// MARK: - Framing

/// Reassembles the server's chunked records: a record larger than 256 KiB is
/// sent as binary chunks followed by an empty binary frame. Small records
/// arrive as one text frame. See `send_record` in transport.rs.
struct ChatFrameAssembler: Equatable, Sendable {
    private(set) var chunks = Data()
    let maxRecord: Int

    init(maxRecord: Int = 64 * 1024 * 1024) {
        self.maxRecord = maxRecord
    }

    var isAssembling: Bool { !chunks.isEmpty }

    mutating func reset() {
        chunks = Data()
    }

    /// Returns a complete record once one is available, otherwise `nil`.
    mutating func ingest(_ message: URLSessionWebSocketTask.Message) throws -> Data? {
        switch message {
        case .string(let text):
            guard chunks.isEmpty else {
                reset()
                throw ChatError.protocolError("Text frame arrived mid-record.")
            }
            return Data(text.utf8)
        case .data(let data):
            if data.isEmpty {
                let record = chunks
                chunks = Data()
                return record.isEmpty ? nil : record
            }
            guard chunks.count + data.count <= maxRecord else {
                reset()
                throw ChatError.protocolError("Record exceeds size limit.")
            }
            chunks.append(data)
            return nil
        @unknown default:
            return nil
        }
    }
}

// MARK: - Wire facade

enum ChatWire {
    static let decoder = JSONDecoder()
    static let encoder = JSONEncoder()

    static func encode<T: Encodable>(_ value: T) throws -> String {
        let data = try encoder.encode(value)
        return String(decoding: data, as: UTF8.self)
    }

    static func encodeData<T: Encodable>(_ value: T) throws -> Data {
        try encoder.encode(value)
    }

    static func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        try decoder.decode(type, from: data)
    }

    static func decode<T: Decodable>(_ type: T.Type, from text: String) throws -> T {
        try decode(type, from: Data(text.utf8))
    }

    static func decodeSnapshot(_ data: Data) throws -> WireSnapshot {
        try decoder.decode(WireSnapshot.self, from: data)
    }

    static func decodeServerItem(_ data: Data) throws -> WireServerItem {
        try decoder.decode(WireServerItem.self, from: data)
    }

    static func decodeServerEvent(_ data: Data) throws -> WireServerEvent {
        try decoder.decode(WireServerEvent.self, from: data)
    }

    static func decodeEvent(_ text: String) throws -> WireServerEvent {
        try decodeServerEvent(Data(text.utf8))
    }
}
