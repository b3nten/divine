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
                    PrivacyCover()
                }
            }
            .alert("Pairing", isPresented: Binding(get: { issue != nil }, set: { if !$0 { issue = nil } })) {
                Button("OK") { issue = nil }
            } message: { Text(issue ?? "") }
        }
    }
}

/// Pixel-art privacy cover shown in the app-switcher snapshot while backgrounded.
private struct PrivacyCover: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack {
            AngelicSkyBackdrop(animated: false)
            VStack(spacing: 16) {
                crest
                Text("CELESTE // LOCKED")
                    .font(AngelFont.tag(12))
                    .tracking(1.8)
                    .foregroundStyle(AngelPalette.lavender(scheme))
            }
        }
        .ignoresSafeArea()
    }

    private var crest: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .circular)
        let fill = scheme == .dark
            ? Color(red: 0.17, green: 0.09, blue: 0.31)
            : Color(red: 0.36, green: 0.20, blue: 0.56)
        return ZStack {
            shape
                .fill(AngelPalette.pixelShadow(scheme))
                .offset(x: 4, y: 4)
            shape.fill(fill)
            Image("Orbit")
                .resizable()
                .interpolation(.none)
                .scaledToFit()
                .frame(width: 88, height: 88)
                .clipShape(RoundedRectangle(cornerRadius: 4, style: .circular))
        }
        .frame(width: 116, height: 116)
        .overlay {
            shape.strokeBorder(AngelPalette.lavender(scheme).opacity(0.85), lineWidth: 2)
        }
        .overlay(alignment: .top) {
            Rectangle()
                .fill(AngelPalette.bevelHighlight(scheme))
                .frame(height: 1)
                .padding(.horizontal, 8)
                .padding(.top, 2)
        }
        .overlay(alignment: .bottomTrailing) {
            PixelIcon(glyph: .star4, size: 12, color: AngelPalette.gold(scheme))
                .padding(9)
        }
        .accessibilityHidden(true)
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
