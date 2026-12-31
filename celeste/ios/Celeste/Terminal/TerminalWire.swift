import Foundation

/// A terminal grid size clamped to the limits the server accepts.
struct TerminalSize: Equatable, Sendable {
    static let minCols = 1
    static let maxCols = 500
    static let minRows = 1
    static let maxRows = 300

    let cols: Int
    let rows: Int

    init(cols: Int, rows: Int) {
        self.cols = min(max(cols, Self.minCols), Self.maxCols)
        self.rows = min(max(rows, Self.minRows), Self.maxRows)
    }

    var query: String { "cols=\(cols)&rows=\(rows)" }
}

/// How the remote shell ended.
struct TerminalExit: Equatable, Sendable {
    let code: Int?
    let signal: Int?

    var summary: String {
        if let code { return "Shell exited with code \(code)." }
        if let signal { return "Shell ended by signal \(signal)." }
        return "Shell exited."
    }
}

/// Server banner sent once the PTY is running.
struct TerminalReady: Equatable, Sendable {
    let shell: String
    let cwd: String
    let cols: Int
    let rows: Int
}

enum TerminalProtocolError: Error, Equatable {
    case unknownType(String)
    case invalidMessage
    case invalidBase64
}

/// Messages the app sends to the terminal WebSocket.
enum TerminalClientMessage: Encodable, Equatable {
    case input(Data)
    case resize(cols: Int, rows: Int)

    private enum CodingKeys: String, CodingKey {
        case type, data, cols, rows
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .input(let data):
            try container.encode("input", forKey: .type)
            try container.encode(data.base64EncodedString(), forKey: .data)
        case .resize(let cols, let rows):
            try container.encode("resize", forKey: .type)
            try container.encode(cols, forKey: .cols)
            try container.encode(rows, forKey: .rows)
        }
    }
}

/// Messages the server sends over the terminal WebSocket.
enum TerminalServerMessage: Decodable, Equatable {
    case ready(TerminalReady)
    case output(Data)
    case exit(TerminalExit)
    case error(String)

    private enum CodingKeys: String, CodingKey {
        case type, shell, cwd, cols, rows, data, code, signal, message
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "ready":
            self = .ready(
                TerminalReady(
                    shell: try container.decode(String.self, forKey: .shell),
                    cwd: try container.decode(String.self, forKey: .cwd),
                    cols: try container.decode(Int.self, forKey: .cols),
                    rows: try container.decode(Int.self, forKey: .rows)))
        case "output":
            let encoded = try container.decode(String.self, forKey: .data)
            guard let data = Data(base64Encoded: encoded) else {
                throw TerminalProtocolError.invalidBase64
            }
            self = .output(data)
        case "exit":
            self = .exit(
                TerminalExit(
                    code: try container.decodeIfPresent(Int.self, forKey: .code),
                    signal: try container.decodeIfPresent(Int.self, forKey: .signal)))
        case "error":
            self = .error(try container.decode(String.self, forKey: .message))
        default:
            throw TerminalProtocolError.unknownType(type)
        }
    }
}

/// Wire encoding shared by the live session and the parser tests.
enum TerminalWire {
    static let defaultChunkBytes = 8 * 1024

    static func path(workspaceID: UInt64, size: TerminalSize) -> String {
        "/v3/workspaces/\(workspaceID)/terminal?\(size.query)"
    }

    static func encode(_ message: TerminalClientMessage) throws -> String {
        let data = try JSONEncoder().encode(message)
        guard let text = String(data: data, encoding: .utf8) else {
            throw TerminalProtocolError.invalidMessage
        }
        return text
    }

    static func decode(_ text: String) throws -> TerminalServerMessage {
        guard let data = text.data(using: .utf8) else {
            throw TerminalProtocolError.invalidMessage
        }
        return try JSONDecoder().decode(TerminalServerMessage.self, from: data)
    }

    /// Splits raw input into frames comfortably below the server's 64 KiB
    /// per-message limit, so a large paste never trips its frame ceiling.
    static func inputChunks(for data: Data, maxBytes: Int = defaultChunkBytes) -> [Data] {
        guard !data.isEmpty else { return [] }
        let size = max(1, maxBytes)
        var chunks: [Data] = []
        chunks.reserveCapacity((data.count + size - 1) / size)
        var start = data.startIndex
        while start < data.endIndex {
            let end = data.index(start, offsetBy: size, limitedBy: data.endIndex) ?? data.endIndex
            chunks.append(data[start..<end])
            start = end
        }
        return chunks
    }
}
