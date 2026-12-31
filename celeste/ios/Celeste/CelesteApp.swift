import SwiftUI
import Security

@main
struct CelesteApp: App {
    @Environment(\.scenePhase) private var phase
    @State private var remote: Remote?
    @State private var issue: String?

    init() {
        if let code = Keychain.read(), let pairing = try? Pairing(code) {
            _remote = State(initialValue: Remote(pairing))
        }
    }

    var body: some Scene {
        WindowGroup {
            Group {
                if let remote {
                    LibraryView(remote: remote, host: remote.address) {
                        remote.disconnect()
                        self.remote = nil
                        if !Keychain.delete() { issue = "Could not remove the saved code. Revoke it with celeste remote down." }
                    }
                } else {
                    PairView { connection, code in
                        if !Keychain.save(code) { issue = "Connected for this visit. Keychain couldn’t save the pairing code." }
                        remote = connection
                    }
                }
            }
            .overlay {
                if phase == .background {
                    Rectangle().fill(.background).ignoresSafeArea()
                        .overlay { Image(systemName: "sparkle").font(.largeTitle).foregroundStyle(.tint) }
                }
            }
            .alert("Pairing", isPresented: Binding(get: { issue != nil }, set: { if !$0 { issue = nil } })) {
                Button("OK") { issue = nil }
            } message: { Text(issue ?? "") }
        }
    }
}

private enum Keychain {
    static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: Bundle.main.bundleIdentifier ?? "Celeste",
         kSecAttrAccount as String: "remote.pairing.v1"]
    }

    static func read() -> String? {
        var request = query
        request[kSecReturnData as String] = true
        var result: CFTypeRef?
        guard SecItemCopyMatching(request as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func delete() -> Bool {
        let status = SecItemDelete(query as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }

    static func save(_ code: String) -> Bool {
        guard delete() else { return false }
        var item = query
        item[kSecValueData as String] = Data(code.utf8)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        return SecItemAdd(item as CFDictionary, nil) == errSecSuccess
    }
}
