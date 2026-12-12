import ChairsideCoreKit
import XCTest
@testable import Chairside

/// Release fail-fast: a Release build must refuse to talk to anything but an `https://` Supabase
/// origin with a non-empty anon key, and must never fall back to `sample_edition.json`.
final class ReleaseConfigurationTests: XCTestCase {
    private let lockedPathAndQuery = "/rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360"

    private func assertRejected(
        url: String,
        key: String,
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let result = AppConfiguration.validateFeedRequest(supabaseURL: url, supabaseAnonKey: key, isReleaseBuild: true)
        guard case let .failure(issue) = result else {
            XCTFail("Expected Release validation to reject url=\(url.isEmpty ? "<empty>" : url)", file: file, line: line)
            return
        }
        XCTAssertFalse(issue.detail.isEmpty, file: file, line: line)
    }

    func testReleaseValidatorRejectsEmptyURL() {
        assertRejected(url: "", key: "anon-test-key")
        assertRejected(url: "   ", key: "anon-test-key")
    }

    func testReleaseValidatorRejectsNonHTTPSURL() {
        assertRejected(url: "http://example.supabase.co", key: "anon-test-key")
        assertRejected(url: "example.supabase.co", key: "anon-test-key")
        assertRejected(url: "ftp://example.supabase.co", key: "anon-test-key")
    }

    func testReleaseValidatorRejectsMissingKey() {
        assertRejected(url: "https://example.supabase.co", key: "")
        assertRejected(url: "https://example.supabase.co", key: "  \n")
    }

    func testReleaseValidatorRejectsUnsubstitutedBuildPlaceholders() {
        assertRejected(url: "$(CHAIRSIDE_SUPABASE_URL)", key: "anon-test-key")
        assertRejected(url: "https://example.supabase.co", key: "$(CHAIRSIDE_SUPABASE_ANON_KEY)")
    }

    func testReleaseValidatorAcceptsHTTPSOriginAndBuildsTheSingleLockedRequest() throws {
        let result = AppConfiguration.validateFeedRequest(
            supabaseURL: "https://example.supabase.co",
            supabaseAnonKey: "anon-test-key",
            isReleaseBuild: true
        )
        let spec = try result.get()
        XCTAssertTrue(spec.url.hasPrefix("https://example.supabase.co"))
        XCTAssertTrue(spec.url.hasSuffix(lockedPathAndQuery), spec.url)
        XCTAssertFalse(spec.url.contains("cancer_tag"))
        XCTAssertEqual(spec.apikeyHeader, "anon-test-key")
        XCTAssertEqual(spec.authorizationHeader, "Bearer anon-test-key")
    }

    func testLegacyJWTAnonKeySendsApikeyAndBearerAuthorization() throws {
        // JWT-shaped but too short to trip the verify_ios_resources.py committed-key guard.
        let legacyKey = "eyJhbGciOiJIUzI1NiJ9.e30.sig"
        let spec = try AppConfiguration.validateFeedRequest(
            supabaseURL: "https://example.supabase.co",
            supabaseAnonKey: legacyKey,
            isReleaseBuild: true
        ).get()
        XCTAssertEqual(spec.authorizationHeader, "Bearer \(legacyKey)")

        let request = try EditionClient.makeRequest(spec)
        XCTAssertEqual(request.httpMethod, "GET")
        XCTAssertEqual(request.value(forHTTPHeaderField: "apikey"), legacyKey)
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer \(legacyKey)")
    }

    func testOpaqueSupabaseKeysSendApikeyOnlyWithNoAuthorizationHeader() throws {
        for key in ["sb_publishable_test_key_123", "SB_Publishable_Mixed_Case", "sb_secret_test_key_456"] {
            let spec = try AppConfiguration.validateFeedRequest(
                supabaseURL: "https://example.supabase.co",
                supabaseAnonKey: key,
                isReleaseBuild: true
            ).get()
            XCTAssertTrue(spec.url.hasSuffix(lockedPathAndQuery), spec.url)
            XCTAssertEqual(spec.apikeyHeader, key)
            XCTAssertEqual(spec.authorizationHeader, "", "opaque key \(key) must never become a Bearer token")

            let request = try EditionClient.makeRequest(spec)
            XCTAssertEqual(request.value(forHTTPHeaderField: "apikey"), key)
            XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"), key)
            XCTAssertEqual(request.allHTTPHeaderFields?.keys.sorted(), ["apikey"])
        }
    }

    @MainActor
    func testMisconfiguredReleaseStoreShowsHonestStateAndNoSampleEdition() async throws {
        let suiteName = "chairside-release-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let cacheDirectory = FileManager.default.temporaryDirectory
            .appendingPathComponent("chairside-release-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: cacheDirectory) }

        let configuration = AppConfiguration(
            supabaseURL: "http://insecure.example",
            supabaseAnonKey: "",
            isReleaseBuild: true,
            launchOptions: .none
        )
        let store = ReaderStore(
            configuration: configuration,
            defaults: defaults,
            cache: EditionCacheStore(directory: cacheDirectory),
            sampleEditionLoader: {
                XCTFail("Release configuration must never load sample_edition.json")
                return nil
            }
        )
        await store.loadEdition()

        guard case .misconfigured = store.phase else {
            XCTFail("Expected misconfigured phase, got \(store.phase)")
            return
        }
        XCTAssertNil(store.edition)
        XCTAssertTrue(store.session.visibleStories.isEmpty)
    }

    func testLaunchOptionsAreDebugOnly() {
        let options = LaunchOptions.parse(["Chairside", "-UITestSampleEdition", "-UITestComfortScale", "1.4"])
        #if DEBUG
        XCTAssertTrue(options.useSampleEdition)
        XCTAssertEqual(options.comfortScaleOverride ?? 0, 1.4, accuracy: 0.0001)
        #else
        XCTAssertEqual(options, .none)
        #endif
    }
}
