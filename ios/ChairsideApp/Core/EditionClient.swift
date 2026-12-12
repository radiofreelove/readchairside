import ChairsideCoreKit
import Foundation

enum EditionClientError: Error, Equatable, Sendable {
    case invalidURL
    case httpStatus(Int)
    case undecodableBody
}

/// Zero-PII edition client.
///
/// Issues exactly one unparameterized `GET <SUPABASE_URL>/rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360`
/// (built and locked by `chairside-core`) with only the `apikey` header, plus `Authorization: Bearer <anon key>`
/// for legacy JWT anon keys. Opaque `sb_publishable_...` keys are not JWTs (hosted PostgREST answers
/// `401` when they arrive as Bearer tokens), so `chairside-core` leaves `authorizationHeader` empty
/// and no `Authorization` header is sent. Filters, saved IDs, nods, questions, and device identifiers
/// never leave the device.
/// The ephemeral session keeps zero cookies, zero persistent HTTP cache, and zero credentials.
struct EditionClient: Sendable {
    private let session: URLSession

    init() {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieAcceptPolicy = .never
        configuration.httpShouldSetCookies = false
        configuration.httpCookieStorage = nil
        configuration.urlCache = nil
        configuration.urlCredentialStorage = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        configuration.waitsForConnectivity = false
        configuration.allowsCellularAccess = true
        session = URLSession(configuration: configuration)
    }

    /// Builds the single locked `URLRequest` for `spec` without touching the network.
    static func makeRequest(_ spec: FeedRequestSpec) throws -> URLRequest {
        guard let url = URL(string: spec.url), url.scheme?.lowercased() == "https" else {
            throw EditionClientError.invalidURL
        }
        var request = URLRequest(
            url: url,
            cachePolicy: .reloadIgnoringLocalAndRemoteCacheData,
            timeoutInterval: TimeInterval(spec.timeoutSeconds)
        )
        request.httpMethod = "GET"
        request.httpShouldHandleCookies = false
        request.setValue(spec.apikeyHeader, forHTTPHeaderField: "apikey")
        if !spec.authorizationHeader.isEmpty {
            request.setValue(spec.authorizationHeader, forHTTPHeaderField: "Authorization")
        }
        return request
    }

    func fetchPublishedStories(_ spec: FeedRequestSpec) async throws -> String {
        let request = try Self.makeRequest(spec)

        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse else {
            throw EditionClientError.httpStatus(0)
        }
        guard (200 ..< 300).contains(http.statusCode) else {
            throw EditionClientError.httpStatus(http.statusCode)
        }
        guard let body = String(data: data, encoding: .utf8) else {
            throw EditionClientError.undecodableBody
        }
        return body
    }
}
