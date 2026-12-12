import ChairsideCoreKit
import XCTest
@testable import Chairside

/// Upgrade-safety tests: `NSUserDefaults` `v1` blobs written by the Flutter app (via
/// `shared_preferences`, which prefixes keys with `flutter.`) must hydrate into the native reader
/// without losing a single comfort setting, nod, bookmark, snapshot, or clinic question.
final class ReaderPersistenceTests: XCTestCase {
    // MARK: Fixtures

    private func makeDefaults() throws -> (UserDefaults, String) {
        let suiteName = "chairside-tests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
        defaults.removePersistentDomain(forName: suiteName)
        return (defaults, suiteName)
    }

    private func makeCacheDirectory() -> URL {
        FileManager.default.temporaryDirectory
            .appendingPathComponent("chairside-cache-\(UUID().uuidString)", isDirectory: true)
    }

    private func fixtureEditionString() throws -> String {
        let url = try XCTUnwrap(
            Bundle(for: ReaderPersistenceTests.self).url(forResource: "sample_edition", withExtension: "json")
        )
        return try String(contentsOf: url, encoding: .utf8)
    }

    private func fixtureStories() throws -> [[String: Any]] {
        let data = Data(try fixtureEditionString().utf8)
        let object = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        return try XCTUnwrap(object["stories"] as? [[String: Any]])
    }

    private func jsonString(_ object: Any) throws -> String {
        let data = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        return String(decoding: data, as: UTF8.self)
    }

    /// Writes exactly what the Flutter app stored on device: a JSON comfort string, native string
    /// lists for nods and saved IDs, a JSON snapshot map, and a plain visit note string.
    private func writeFlutterBlobs(into defaults: UserDefaults, storyJSON: [String: Any], storyId: String) throws {
        defaults.set(
            #"{"paperMode":true,"textScale":1.4,"thumbAlignment":"left","cancerTag":"GI"}"#,
            forKey: "flutter.chairside_comfort_preferences_v1"
        )
        defaults.set(["nod-b", "nod-a", "nod-b"], forKey: "flutter.chairside_nodded_ids_v1")
        defaults.set([storyId], forKey: "flutter.chairside_saved_ids_v1")
        let snapshots: [String: Any] = [
            storyId: [
                "story": storyJSON,
                "question": "Does this apply to my cancer type and stage?",
                "saved_at": "2026-12-06T15:30:00Z",
            ],
        ]
        defaults.set(try jsonString(snapshots), forKey: "flutter.chairside_saved_snapshots_v1")
        defaults.set("Ask about scan timing", forKey: "flutter.chairside_visit_note_v1")
    }

    // MARK: Flutter -> native hydration

    func testFlutterWrittenBlobsHydrateWithoutDataLossAndMigrateToCanonicalV1Keys() throws {
        let (defaults, suiteName) = try makeDefaults()
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let storyJSON = try XCTUnwrap(try fixtureStories().first)
        let storyId = try XCTUnwrap(storyJSON["id"] as? String)
        try writeFlutterBlobs(into: defaults, storyJSON: storyJSON, storyId: storyId)

        let state = LocalStatePersistence(defaults: defaults).hydrateAndMigrate()

        XCTAssertTrue(state.comfortPreferences.paperMode)
        XCTAssertEqual(state.comfortPreferences.textScale, 1.4, accuracy: 0.0001)
        XCTAssertEqual(state.comfortPreferences.thumbAlignment, .left)
        XCTAssertEqual(state.comfortPreferences.cancerTag, "Colorectal & GI")
        XCTAssertEqual(state.noddedIds, ["nod-a", "nod-b"])
        XCTAssertEqual(state.savedIds, [storyId])
        XCTAssertEqual(state.savedSnapshots.count, 1)
        let snapshot = try XCTUnwrap(state.savedSnapshots.first)
        XCTAssertEqual(snapshot.story.id, storyId)
        XCTAssertEqual(snapshot.story.headline, storyJSON["headline"] as? String)
        XCTAssertEqual(snapshot.story.primarySourceUrl, storyJSON["primary_source_url"] as? String)
        XCTAssertEqual(snapshot.question, "Does this apply to my cancer type and stage?")
        XCTAssertEqual(snapshot.savedAt, "2026-12-06T15:30:00Z")
        XCTAssertEqual(state.generalVisitNote, "Ask about scan timing")

        // Legacy `flutter.` keys are migrated to the exact canonical v1 keys, then removed.
        for legacyKey in [
            "flutter.chairside_comfort_preferences_v1",
            "flutter.chairside_nodded_ids_v1",
            "flutter.chairside_saved_ids_v1",
            "flutter.chairside_saved_snapshots_v1",
            "flutter.chairside_visit_note_v1",
        ] {
            XCTAssertNil(defaults.object(forKey: legacyKey), "\(legacyKey) should be migrated")
        }
        XCTAssertNotNil(defaults.string(forKey: "chairside_comfort_preferences_v1"))
        XCTAssertEqual(defaults.stringArray(forKey: "chairside_nodded_ids_v1"), ["nod-a", "nod-b"])
        XCTAssertEqual(defaults.stringArray(forKey: "chairside_saved_ids_v1"), [storyId])
        XCTAssertNotNil(defaults.string(forKey: "chairside_saved_snapshots_v1"))
        XCTAssertEqual(defaults.string(forKey: "chairside_visit_note_v1"), "Ask about scan timing")

        // A second launch reads the canonical keys back identically.
        let again = LocalStatePersistence(defaults: defaults).hydrate()
        XCTAssertEqual(again.comfortPreferences, state.comfortPreferences)
        XCTAssertEqual(again.noddedIds, state.noddedIds)
        XCTAssertEqual(again.savedIds, state.savedIds)
        XCTAssertEqual(again.generalVisitNote, state.generalVisitNote)
        XCTAssertEqual(again.savedSnapshots.map(\.story.id), state.savedSnapshots.map(\.story.id))
        XCTAssertEqual(again.savedSnapshots.map(\.question), state.savedSnapshots.map(\.question))
        XCTAssertEqual(again.savedSnapshots.map(\.savedAt), state.savedSnapshots.map(\.savedAt))
    }

    func testCanonicalV1JsonBlobsAndLegacyPipeComfortDecode() throws {
        let (defaults, suiteName) = try makeDefaults()
        defer { defaults.removePersistentDomain(forName: suiteName) }
        defaults.set("paper|1.2|left|Blood", forKey: "chairside_comfort_preferences_v1")
        defaults.set(#"["b-id","a-id"]"#, forKey: "chairside_saved_ids_v1")
        defaults.set(["z-id"], forKey: "chairside_nodded_ids_v1")

        let persistence = LocalStatePersistence(defaults: defaults)
        XCTAssertFalse(persistence.hasLegacyFlutterState)
        let state = persistence.hydrateAndMigrate()

        XCTAssertTrue(state.comfortPreferences.paperMode)
        XCTAssertEqual(state.comfortPreferences.textScale, 1.2, accuracy: 0.0001)
        XCTAssertEqual(state.comfortPreferences.thumbAlignment, .left)
        XCTAssertEqual(state.comfortPreferences.cancerTag, "Blood & Marrow")
        XCTAssertEqual(state.savedIds, ["a-id", "b-id"])
        XCTAssertEqual(state.noddedIds, ["z-id"])
        // Without legacy keys nothing is rewritten.
        XCTAssertEqual(defaults.string(forKey: "chairside_comfort_preferences_v1"), "paper|1.2|left|Blood")
    }

    @MainActor
    func testReaderStoreLoadsFlutterStateIntoTheSessionWithoutDataLoss() async throws {
        let (defaults, suiteName) = try makeDefaults()
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let stories = try fixtureStories()
        let storyJSON = try XCTUnwrap(stories.first)
        let storyId = try XCTUnwrap(storyJSON["id"] as? String)
        try writeFlutterBlobs(into: defaults, storyJSON: storyJSON, storyId: storyId)
        let fixture = try fixtureEditionString()
        let cacheDirectory = makeCacheDirectory()
        defer { try? FileManager.default.removeItem(at: cacheDirectory) }

        let configuration = AppConfiguration(
            supabaseURL: "",
            supabaseAnonKey: "",
            isReleaseBuild: false,
            launchOptions: LaunchOptions(useSampleEdition: true)
        )
        let store = ReaderStore(
            configuration: configuration,
            defaults: defaults,
            cache: EditionCacheStore(directory: cacheDirectory),
            sampleEditionLoader: { fixture }
        )

        XCTAssertTrue(store.comfort.paperMode)
        XCTAssertEqual(store.comfort.cancerTag, "Colorectal & GI")
        XCTAssertEqual(store.noddedIds, ["nod-a", "nod-b"])
        XCTAssertEqual(store.generalVisitNote, "Ask about scan timing")

        await store.loadEdition()
        XCTAssertEqual(store.phase, .live)
        XCTAssertTrue(store.isSavedLookup.contains(storyId))
        XCTAssertEqual(store.savedQuestionsById[storyId], "Does this apply to my cancer type and stage?")
        XCTAssertTrue(store.session.inactiveSavedIds.isEmpty)
        XCTAssertLessThanOrEqual(store.session.visibleStories.count, 6)

        store.setFilter(ReaderFilter.saved)
        XCTAssertTrue(store.session.isSavedView)
        XCTAssertEqual(store.session.visibleStories.map(\.id), [storyId])
        XCTAssertTrue(store.visitPrepExportText.contains("Does this apply to my cancer type and stage?"))
    }

    @MainActor
    func testClinicQuestionClampsToTwoHundredEightyGraphemesAndPersists() async throws {
        let (defaults, suiteName) = try makeDefaults()
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let fixture = try fixtureEditionString()
        let cacheDirectory = makeCacheDirectory()
        defer { try? FileManager.default.removeItem(at: cacheDirectory) }
        let configuration = AppConfiguration(
            supabaseURL: "",
            supabaseAnonKey: "",
            isReleaseBuild: false,
            launchOptions: LaunchOptions(useSampleEdition: true)
        )
        let store = ReaderStore(
            configuration: configuration,
            defaults: defaults,
            cache: EditionCacheStore(directory: cacheDirectory),
            sampleEditionLoader: { fixture }
        )
        await store.loadEdition()
        let story = try XCTUnwrap(store.session.visibleStories.first)

        let longQuestion = String(repeating: "\u{1F469}\u{200D}\u{2695}\u{FE0F}", count: 300)
        store.setQuestion(for: story, to: longQuestion)

        let saved = try XCTUnwrap(store.savedQuestionsById[story.id])
        XCTAssertEqual(clinicQuestionGraphemeCount(input: saved), UInt32(ClinicQuestionLimits.maxGraphemes))
        XCTAssertTrue(store.isSavedLookup.contains(story.id), "Adding a question bookmarks the story")

        let reloaded = LocalStatePersistence(defaults: defaults).hydrate()
        XCTAssertEqual(reloaded.savedSnapshots.first(where: { $0.story.id == story.id })?.question, saved)
    }

    // MARK: Offline edition cache

    func testLegacyV1CachePurgedAndV2CacheWrittenAtomicallyExcludedFromBackup() throws {
        let (defaults, suiteName) = try makeDefaults()
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let cacheDirectory = makeCacheDirectory()
        defer { try? FileManager.default.removeItem(at: cacheDirectory) }
        let fixture = try fixtureEditionString()
        let expectedCount = try fixtureStories().count

        defaults.set(fixture, forKey: "chairside_cached_edition_v1")
        defaults.set(fixture, forKey: "flutter.chairside_cached_edition_v1")

        let cache = EditionCacheStore(directory: cacheDirectory)
        XCTAssertEqual(cache.fileURL.lastPathComponent, "chairside_cached_edition_v2.json")
        cache.purgeLegacyUserDefaultsCache(in: defaults)

        XCTAssertNil(defaults.object(forKey: "chairside_cached_edition_v1"))
        XCTAssertNil(defaults.object(forKey: "flutter.chairside_cached_edition_v1"))
        XCTAssertTrue(FileManager.default.fileExists(atPath: cache.fileURL.path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: cache.temporaryURL.path))
        XCTAssertEqual(cache.read()?.stories.count, expectedCount)
        XCTAssertEqual(
            try cache.fileURL.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup,
            true
        )

        // Overwrite path: `.tmp` write followed by replaceItemAt keeps the backup exclusion.
        let edition = try XCTUnwrap(cache.read())
        try cache.write(edition)
        XCTAssertFalse(FileManager.default.fileExists(atPath: cache.temporaryURL.path))
        XCTAssertEqual(
            try cache.fileURL.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup,
            true
        )
        XCTAssertEqual(cache.read()?.stories.count, expectedCount)
    }

    @MainActor
    func testReaderStoreInitPurgesLegacyEditionCacheKeys() throws {
        let (defaults, suiteName) = try makeDefaults()
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let cacheDirectory = makeCacheDirectory()
        defer { try? FileManager.default.removeItem(at: cacheDirectory) }
        defaults.set(try fixtureEditionString(), forKey: "chairside_cached_edition_v1")

        let configuration = AppConfiguration(
            supabaseURL: "https://example.supabase.co",
            supabaseAnonKey: "anon-test-key",
            isReleaseBuild: false,
            launchOptions: .none
        )
        let store = ReaderStore(
            configuration: configuration,
            defaults: defaults,
            cache: EditionCacheStore(directory: cacheDirectory)
        )

        XCTAssertNil(defaults.object(forKey: "chairside_cached_edition_v1"))
        XCTAssertNotNil(store.edition, "Migrated legacy cache is shown immediately while the live fetch runs")
        XCTAssertFalse(store.showsOfflineBanner, "No offline banner before a live fetch has failed")
    }
}
