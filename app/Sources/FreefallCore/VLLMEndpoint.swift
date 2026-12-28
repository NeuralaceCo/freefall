import Foundation

/// The same base URL is used for discovery, consent, the Keychain and inference.
public struct VLLMEndpoint: Equatable, Sendable {
    public let base: String
    public let requiresLANConsent: Bool
    public static let keyVariable = "FREEFALL_VLLM_API_KEY"
    public var account: String { "vllm:" + base }

    public enum Problem: String, LocalizedError {
        case invalid = "Enter a server URL such as https://gpu.example.com/v1 without credentials, a query or a fragment."
        case insecure = "Use HTTPS for a remote server. For a tunnel, enter its localhost address."
        case auth = "The server refused access. Check the API key."
        case response = "Expected a model list. Check the base URL ends at the API root (usually /v1)."
        case unavailable = "Could not reach the server. Check the address, network and TLS certificate."
        public var errorDescription: String? { rawValue }
    }

    public init(_ input: String) throws {
        let raw = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard raw.utf8.allSatisfy({ (33...126).contains($0) }),
              !raw.contains("\\"), !raw.contains("%"),
              var c = URLComponents(string: raw), let scheme = c.scheme?.lowercased(),
              ["http", "https"].contains(scheme), let host = c.host?.lowercased(), !host.isEmpty,
              c.user == nil, c.password == nil, c.query == nil, c.fragment == nil,
              (1...65535).contains(c.port ?? 80), c.url != nil else { throw Problem.invalid }
        let kind = BrainLaunch.hostKind(host)
        if scheme == "http", kind == .remote { throw Problem.insecure }
        requiresLANConsent = scheme == "http" && kind == .lan
        c.scheme = scheme
        c.host = host
        while c.path.hasSuffix("/") { c.path.removeLast() }
        if c.path.isEmpty { c.path = "/v1" }
        guard !c.path.hasSuffix("/chat/completions"), !c.path.hasSuffix("/models"),
              !c.path.split(separator: "/").contains(where: { $0 == "." || $0 == ".." }),
              let url = c.url, !url.absoluteString.contains("%") else { throw Problem.invalid }
        base = url.absoluteString
    }

    public static func validModel(_ id: String) -> Bool {
        !id.isEmpty && !id.contains(where: { $0.isWhitespace || $0.isNewline })
            && id.rangeOfCharacter(from: .controlCharacters) == nil
    }

    public func models(key: String?) async throws -> [String] {
        try await models(key: key) { request in
            let session = URLSession(configuration: .ephemeral, delegate: NoModelRedirect(), delegateQueue: nil)
            defer { session.invalidateAndCancel() }
            let (data, response) = try await session.data(for: request)
            return (data, (response as? HTTPURLResponse)?.statusCode ?? 0)
        }
    }

    func models(key: String?, send: (URLRequest) async throws -> (Data, Int)) async throws -> [String] {
        guard let url = URL(string: base + "/models") else { throw Problem.invalid }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
        if let key, !key.isEmpty { request.setValue("Bearer " + key, forHTTPHeaderField: "Authorization") }
        let (data, status) = try await send(request)
        if status == 401 || status == 403 { throw Problem.auth }
        struct Catalog: Decodable {
            struct Model: Decodable { let id: String }
            let data: [Model]
        }
        guard status == 200, let catalog = try? JSONDecoder().decode(Catalog.self, from: data) else {
            throw Problem.response
        }
        return Set(catalog.data.map(\.id).filter(Self.validModel)).sorted()
    }
}

/// Never forward a server credential to a redirect target.
private final class NoModelRedirect: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}
