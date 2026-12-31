import Foundation

// Keep the v3 spelling on the wire, including acronym-bearing keys.
struct Workspace: Codable, Identifiable, Hashable, Sendable {
    let id: UInt64
    let name: String
    let directory: String?
}

struct SessionInfo: Codable, Identifiable, Hashable, Sendable {
    let id: UInt64
    let workspace_id: UInt64
    let main_thread_id: UInt64?
    let title: String
}

// Celeste serializes named reasoning levels as strings and budgets as integers.
@propertyWrapper
struct ReasoningValue: Codable, Hashable, Sendable {
    var wrappedValue: String?
    init(wrappedValue: String?) { self.wrappedValue = wrappedValue }
    init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if let budget = try? value.decode(UInt32.self) { wrappedValue = String(budget) }
        else { wrappedValue = try value.decode(String?.self) }
    }
    func encode(to encoder: Encoder) throws {
        var value = encoder.singleValueContainer()
        if let text = wrappedValue, let budget = UInt32(text) { try value.encode(budget) }
        else { try value.encode(wrappedValue) }
    }
}

extension KeyedDecodingContainer {
    func decode(_ type: ReasoningValue.Type, forKey key: Key) throws -> ReasoningValue {
        try decodeIfPresent(type, forKey: key) ?? ReasoningValue(wrappedValue: nil)
    }
}

struct ModelConfig: Codable, Hashable, Sendable {
    let provider: String
    let model: String
    @ReasoningValue var reasoning: String? = nil

    // The server stores one favorite per provider/model pair, including its reasoning.
    func sameModel(as other: ModelConfig?) -> Bool {
        provider == other?.provider && model == other?.model
    }
}

struct SessionOptions: Codable, Hashable, Sendable {
    let provider: String
    let model: String
    @ReasoningValue var reasoning: String? = nil
    var worker: ModelConfig? = nil
}

struct ThreadInfo: Codable, Identifiable, Hashable, Sendable {
    let id: UInt64
    let session_id: UInt64
    let title: String
    let parent_thread_id: UInt64?
    let options: SessionOptions
    let permission: String
    let approval: String
}

struct Preferences: Decodable, Sendable {
    let model: ModelConfig?
    let worker: ModelConfig?
    var favourites: [ModelConfig]? = nil
}

enum ThreadTarget: Hashable, Sendable {
    case attach(ThreadInfo)
    case create(SessionOptions, permission: String, approval: String)
}
