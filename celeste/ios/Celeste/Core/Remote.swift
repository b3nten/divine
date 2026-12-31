import CryptoKit
import Foundation
import Security

enum RemoteError: LocalizedError {
    case invalidCode, unauthorized, incompatible, failure(String)

    var errorDescription: String? {
        switch self {
        case .invalidCode: "Scan or paste the complete pairing code from celeste remote up."
        case .unauthorized: "This code has expired. Run celeste remote up and pair again."
        case .incompatible: "Unexpected reply. Check that the app and Celeste server are up to date."
        case .failure(let detail): detail
        }
    }
}

struct Pairing: Sendable {
    let address: String
    fileprivate let pin: String
    fileprivate let token: String

    init(_ code: String) throws {
        let fields = code.split(whereSeparator: \.isWhitespace).map(String.init)
        guard fields.count == 4, fields[0] == "celeste1",
              fields[2...].allSatisfy({ $0.utf8.count == 64 && $0.allSatisfy { $0.isASCII && $0.isHexDigit } })
        else { throw RemoteError.invalidCode }
        let parts = fields[1].split(separator: ":", omittingEmptySubsequences: false)
        let octets = parts[0].split(separator: ".", omittingEmptySubsequences: false).compactMap { UInt8($0) }
        guard parts.count == 2, let port = UInt16(parts[1]), port > 0,
              octets.count == 4, octets[0] == 100, (64...127).contains(octets[1]),
              fields[1] == octets.map(String.init).joined(separator: ".") + ":\(port)"
        else { throw RemoteError.invalidCode }
        address = fields[1]
        pin = fields[2].lowercased()
        token = fields[3]
    }
}

// Each pairing keeps its certificate across restarts. Trust only its exact DER
// fingerprint, delivered out of band with the secret, even on a trusted VPN.
private final class PinnedDelegate: NSObject, URLSessionTaskDelegate {
    let pin: String
    init(pin: String) { self.pin = pin }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let trust = challenge.protectionSpace.serverTrust,
              let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let leaf = chain.first,
              SHA256.hash(data: SecCertificateCopyData(leaf) as Data).map({ String(format: "%02x", $0) }).joined() == pin
        else { completionHandler(.cancelAuthenticationChallenge, nil); return }
        // ATS still evaluates trust after the delegate returns a credential.
        // Only the paired leaf may anchor this challenge; keep the original
        // SSL policy (including the requested IP address) in force.
        guard SecTrustSetAnchorCertificates(trust, [leaf] as CFArray) == errSecSuccess,
              SecTrustSetAnchorCertificatesOnly(trust, true) == errSecSuccess,
              SecTrustEvaluateWithError(trust, nil) else {
            completionHandler(.cancelAuthenticationChallenge, nil)
            return
        }
        completionHandler(.useCredential, URLCredential(trust: trust))
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

struct Remote: Sendable {
    private let pairing: Pairing
    private let session: URLSession
    var address: String { pairing.address }

    init(_ pairing: Pairing) {
        self.pairing = pairing
        let config = URLSessionConfiguration.ephemeral
        config.urlCache = nil
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.timeoutIntervalForRequest = 95
        session = URLSession(configuration: config, delegate: PinnedDelegate(pin: pairing.pin), delegateQueue: nil)
    }

    func disconnect() { session.invalidateAndCancel() }

    private func authorized(_ path: String, scheme: String) -> URLRequest {
        precondition(path.hasPrefix("/v3/"))
        var req = URLRequest(url: URL(string: "\(scheme)://\(address)\(path)")!)
        req.setValue("Bearer \(pairing.token)", forHTTPHeaderField: "Authorization")
        return req
    }

    func socket(_ path: String) -> URLSessionWebSocketTask {
        let task = session.webSocketTask(with: authorized(path, scheme: "wss"))
        task.maximumMessageSize = 16 * 1024 * 1024
        return task
    }

    func get<T: Decodable>(_ path: String) async throws -> T {
        try await perform(authorized(path, scheme: "https"))
    }

    func post<B: Encodable, T: Decodable>(_ path: String, _ body: B) async throws -> T {
        try await request("POST", path, body)
    }

    func request<B: Encodable, T: Decodable>(_ method: String, _ path: String, _ body: B) async throws -> T {
        var req = authorized(path, scheme: "https")
        req.httpMethod = method
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONEncoder().encode(body)
        return try await perform(req)
    }

    private func perform<T: Decodable>(_ req: URLRequest) async throws -> T {
        let (data, response) = try await session.data(for: req)
        guard let http = response as? HTTPURLResponse else { throw RemoteError.incompatible }
        if http.statusCode == 401 { throw RemoteError.unauthorized }
        guard (200..<300).contains(http.statusCode) else {
            let detail = try? JSONDecoder().decode(String.self, from: data)
            throw RemoteError.failure(detail ?? "Server returned HTTP \(http.statusCode).")
        }
        do { return try JSONDecoder().decode(T.self, from: data) }
        catch { throw RemoteError.incompatible }
    }
}
