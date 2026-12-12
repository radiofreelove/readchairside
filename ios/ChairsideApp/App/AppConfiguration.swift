import ChairsideCoreKit
import Foundation

/// Why the edition endpoint cannot be used.
struct ConfigurationIssue: Error, Equatable, Sendable {
    let detail: String
}

/// Deterministic launch switches honoured only by `#if DEBUG` builds (XCUITest and previews).
/// Release builds always ignore them, so `sample_edition.json` can never replace the live feed.
struct LaunchOptions: Sendable, Equatable {
    var useSampleEdition = false
    var resetLocalState = false
    var comfortScaleOverride: Double?
    var forceAccessibility5 = false

    static let none = LaunchOptions()

    static func parse(_ arguments: [String]) -> LaunchOptions {
        #if DEBUG
        var options = LaunchOptions()
        options.useSampleEdition = arguments.contains("-UITestSampleEdition")
        options.resetLocalState = arguments.contains("-UITestResetState")
        options.forceAccessibility5 = arguments.contains("-UITestDynamicTypeAX5")
        if let flagIndex = arguments.firstIndex(of: "-UITestComfortScale"),
           arguments.indices.contains(flagIndex + 1),
           let value = Double(arguments[flagIndex + 1]) {
            options.comfortScaleOverride = normalizeTextScale(rawScale: value)
        }
        return options
        #else
        _ = arguments
        return .none
        #endif
    }
}

/// Build-time configuration read from `Info.plist` (`ChairsideSupabaseURL`, `ChairsideSupabaseAnonKey`),
/// populated from `CHAIRSIDE_SUPABASE_URL` / `CHAIRSIDE_SUPABASE_ANON_KEY` build settings.
struct AppConfiguration: Sendable {
    static let supabaseURLInfoKey = "ChairsideSupabaseURL"
    static let supabaseAnonKeyInfoKey = "ChairsideSupabaseAnonKey"

    let supabaseURL: String
    let supabaseAnonKey: String
    let isReleaseBuild: Bool
    let launchOptions: LaunchOptions

    /// The single unparameterized `published_stories` request, or the reason it is unavailable.
    let feedRequest: Result<FeedRequestSpec, ConfigurationIssue>

    init(supabaseURL: String, supabaseAnonKey: String, isReleaseBuild: Bool, launchOptions: LaunchOptions) {
        self.supabaseURL = supabaseURL
        self.supabaseAnonKey = supabaseAnonKey
        self.isReleaseBuild = isReleaseBuild
        self.launchOptions = launchOptions
        feedRequest = Self.validateFeedRequest(
            supabaseURL: supabaseURL,
            supabaseAnonKey: supabaseAnonKey,
            isReleaseBuild: isReleaseBuild
        )
    }

    static var compiledAsRelease: Bool {
        #if DEBUG
        false
        #else
        true
        #endif
    }

    static func fromMainBundle(
        _ bundle: Bundle = .main,
        arguments: [String] = ProcessInfo.processInfo.arguments
    ) -> AppConfiguration {
        AppConfiguration(
            supabaseURL: bundle.object(forInfoDictionaryKey: supabaseURLInfoKey) as? String ?? "",
            supabaseAnonKey: bundle.object(forInfoDictionaryKey: supabaseAnonKeyInfoKey) as? String ?? "",
            isReleaseBuild: compiledAsRelease,
            launchOptions: LaunchOptions.parse(arguments)
        )
    }

    /// Release fail-fast validator: `SUPABASE_URL` must be a bare `https://` origin (no query, no
    /// fragment, no credentials) and `SUPABASE_ANON_KEY` must be non-empty. Unsubstituted build
    /// placeholders such as `$(CHAIRSIDE_SUPABASE_URL)` are rejected as well.
    static func validateFeedRequest(
        supabaseURL: String,
        supabaseAnonKey: String,
        isReleaseBuild: Bool
    ) -> Result<FeedRequestSpec, ConfigurationIssue> {
        let trimmedURL = supabaseURL.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedKey = supabaseAnonKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmedURL.lowercased().hasPrefix("https://") else {
            return .failure(ConfigurationIssue(detail: "SUPABASE_URL must start with https://."))
        }
        guard !trimmedKey.isEmpty, !trimmedKey.contains("$(") else {
            return .failure(ConfigurationIssue(detail: "SUPABASE_ANON_KEY is missing."))
        }
        do {
            let spec = try buildPublishedStoriesFeedRequest(
                supabaseUrl: trimmedURL,
                supabaseAnonKey: trimmedKey,
                isReleaseBuild: isReleaseBuild
            )
            return .success(spec)
        } catch let error as ChairsideCoreError {
            switch error {
            case let .InvalidReleaseConfig(detail), let .InvalidFeedJson(detail), let .SerializationFailure(detail):
                return .failure(ConfigurationIssue(detail: detail))
            }
        } catch {
            return .failure(ConfigurationIssue(detail: "SUPABASE_URL or SUPABASE_ANON_KEY is invalid."))
        }
    }
}
