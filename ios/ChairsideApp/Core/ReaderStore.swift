import ChairsideCoreKit
import Foundation
import Observation

/// Filter labels shared with `chairside-core` (`normalize_filter_tag`).
enum ReaderFilter {
    static let allCancerAdvances = normalizeFilterTag(rawTag: nil)
    static let saved = "Saved"
}

/// Sheets presented from the bottom thumb bar and story cards.
enum ReaderSheet: Identifiable, Equatable {
    case filter
    case comfort
    case about
    case visitPrep
    case glossary(term: String, definition: String)

    var id: String {
        switch self {
        case .filter: "filter"
        case .comfort: "comfort"
        case .about: "about"
        case .visitPrep: "visit-prep"
        case let .glossary(term, _): "glossary-\(term)"
        }
    }
}

/// Where the edition currently on screen came from.
enum EditionPhase: Equatable {
    /// First fetch in flight with nothing to show yet.
    case loading
    /// Live `published_stories` fetch succeeded.
    case live
    /// Network failed; showing `chairside_cached_edition_v2.json`.
    case offline
    /// Network failed and no cached edition exists.
    case failed(message: String)
    /// Release fail-fast: `SUPABASE_URL` / `SUPABASE_ANON_KEY` missing or invalid.
    case misconfigured(detail: String)
}

/// Single source of reader state. Hydrates synchronously in `init()` (before frame 1) so the
/// saved palette, comfort scale, and thumb side apply with zero flash; everything stays on-device.
@MainActor
@Observable
final class ReaderStore {
    static let loadFailureMessage = "Unable to load the latest edition right now. Check your connection and try again."

    // Local reader state (`NSUserDefaults` v1).
    private(set) var comfort: ComfortPreferences
    private(set) var noddedIds: Set<String>
    private(set) var savedIds: [String]
    private(set) var savedSnapshots: [SavedStoryEntry]
    private(set) var generalVisitNote: String

    // Edition state.
    private(set) var edition: ParsedEdition?
    private(set) var phase: EditionPhase
    private(set) var isRefreshing = false
    private(set) var hasCompletedFirstFetch = false
    private(set) var liveFetchSucceeded = false
    private(set) var session: FeedSessionView

    // Transient UI state.
    var expandedStoryId: String?
    var presentedSheet: ReaderSheet?

    let speech: SpeechService
    let copy: ReaderCopyConstants

    @ObservationIgnored private let persistence: LocalStatePersistence
    @ObservationIgnored private let cache: EditionCacheStore
    @ObservationIgnored private let configuration: AppConfiguration
    @ObservationIgnored private let client: EditionClient
    @ObservationIgnored private let sampleEditionLoader: @MainActor () -> String?

    init(
        configuration: AppConfiguration,
        defaults: UserDefaults = .standard,
        cache: EditionCacheStore = .appCaches(),
        client: EditionClient = EditionClient(),
        speech: SpeechService = SpeechService(),
        sampleEditionLoader: @escaping @MainActor () -> String? = ReaderStore.bundledSampleEdition
    ) {
        let persistence = LocalStatePersistence(defaults: defaults)
        if configuration.launchOptions.resetLocalState {
            persistence.resetAll()
            cache.remove()
        }
        let hydrated = persistence.hydrateAndMigrate()
        cache.purgeLegacyUserDefaultsCache(in: defaults)

        var comfort = hydrated.comfortPreferences
        if let scale = configuration.launchOptions.comfortScaleOverride {
            comfort = ComfortPreferences(
                paperMode: comfort.paperMode,
                textScale: scale,
                thumbAlignment: comfort.thumbAlignment,
                cancerTag: comfort.cancerTag
            )
            persistence.writeComfort(comfort)
        }

        self.persistence = persistence
        self.cache = cache
        self.configuration = configuration
        self.client = client
        self.speech = speech
        self.sampleEditionLoader = sampleEditionLoader
        self.copy = readerCopyConstants()
        self.comfort = comfort
        noddedIds = Set(hydrated.noddedIds)
        savedIds = hydrated.savedIds
        savedSnapshots = hydrated.savedSnapshots
        generalVisitNote = hydrated.generalVisitNote

        // Show the last cached edition immediately while the live fetch runs.
        let cached = configuration.launchOptions.useSampleEdition ? nil : cache.read()
        edition = cached
        phase = cached == nil ? .loading : .offline
        if case let .failure(issue) = configuration.feedRequest,
           !configuration.launchOptions.useSampleEdition {
            phase = .misconfigured(detail: issue.detail)
        }
        session = filterFeedSession(
            liveStories: cached?.stories ?? [],
            selectedFilter: comfort.cancerTag,
            savedIds: hydrated.savedIds,
            savedSnapshots: hydrated.savedSnapshots,
            liveNetworkFetchSucceeded: false
        )
    }

    static func bundledSampleEdition() -> String? {
        #if DEBUG
        guard let url = Bundle.main.url(forResource: "sample_edition", withExtension: "json"),
              let data = try? Data(contentsOf: url) else {
            return nil
        }
        return String(data: data, encoding: .utf8)
        #else
        return nil
        #endif
    }

    // MARK: Derived state

    var palette: ChairsidePalette {
        ChairsidePalette.resolve(paperMode: comfort.paperMode, highContrast: false)
    }

    var isSavedFilter: Bool { session.isSavedView }

    var savedQuestionsById: [String: String] {
        Dictionary(session.savedEntries.map { ($0.story.id, $0.question) }, uniquingKeysWith: { first, _ in first })
    }

    var inactiveSavedIds: Set<String> { Set(session.inactiveSavedIds) }

    var isSavedLookup: Set<String> { Set(savedIds) }

    var freshnessStamp: EditionFreshnessStamp? {
        guard let edition else {
            return nil
        }
        return formatEditionFreshnessStamp(
            editionDate: edition.editionDate,
            stories: edition.stories,
            cachedAtIso: edition.cachedAt,
            nowUtcIso: Self.nowIso(),
            isOfflineCache: showsOfflineBanner,
            refreshing: isRefreshing || !hasCompletedFirstFetch,
            selectedFilter: comfort.cancerTag,
            savedCount: session.savedCount
        )
    }

    /// The offline banner appears only after a live fetch has actually failed.
    var showsOfflineBanner: Bool {
        phase == .offline && hasCompletedFirstFetch && !isRefreshing
    }

    var isStaleOfflineCache: Bool {
        guard showsOfflineBanner, let cachedAt = edition?.cachedAt else {
            return false
        }
        return isEditionCacheStale(cachedAtIso: cachedAt, nowUtcIso: Self.nowIso())
    }

    var visitPrepExportText: String {
        formatVisitPrepExport(savedEntries: session.savedEntries, generalVisitNote: generalVisitNote)
    }

    static func nowIso() -> String {
        Date.now.ISO8601Format()
    }

    // MARK: Edition loading

    func loadEdition() async {
        if case .misconfigured = phase, !configuration.launchOptions.useSampleEdition {
            return
        }
        #if DEBUG
        if configuration.launchOptions.useSampleEdition {
            loadSampleEdition()
            return
        }
        #endif
        guard case let .success(spec) = configuration.feedRequest else {
            return
        }
        guard !isRefreshing else {
            return
        }
        if phase != .live && edition == nil {
            phase = .loading
        }
        isRefreshing = true
        defer { isRefreshing = false }

        do {
            let body = try await client.fetchPublishedStories(spec)
            let fresh = try parsePostgrestStoriesJson(rawJson: body, fetchedAtIso: Self.nowIso())
            if shouldOverwriteEditionCache(freshEdition: fresh, hasExistingValidCache: cache.hasValidNonEmptyCache) {
                try? cache.write(fresh)
            }
            edition = fresh
            liveFetchSucceeded = true
            phase = .live
        } catch {
            liveFetchSucceeded = false
            phase = edition == nil ? .failed(message: Self.loadFailureMessage) : .offline
        }
        hasCompletedFirstFetch = true
        reconcileSaved()
    }

    #if DEBUG
    private func loadSampleEdition() {
        guard let raw = sampleEditionLoader(),
              let parsed = try? parseEditionCacheJson(rawJson: raw) else {
            phase = .failed(message: Self.loadFailureMessage)
            hasCompletedFirstFetch = true
            recomputeSession()
            return
        }
        edition = parsed
        liveFetchSucceeded = true
        phase = .live
        hasCompletedFirstFetch = true
        reconcileSaved()
    }
    #endif

    func refresh() {
        Task { await loadEdition() }
    }

    private func reconcileSaved() {
        let result = reconcileSavedStories(
            liveStories: edition?.stories ?? [],
            liveNetworkFetchSucceeded: liveFetchSucceeded,
            savedIds: savedIds,
            currentSnapshots: savedSnapshots
        )
        apply(result, persist: result.changedSnapshots)
    }

    private func apply(_ result: SavedReconciliationResult, persist: Bool) {
        savedIds = result.savedIds
        savedSnapshots = result.savedEntries
        if persist {
            persistence.writeSavedIds(result.savedIds)
            persistence.writeSavedSnapshots(result.savedEntries)
        }
        recomputeSession()
    }

    private func recomputeSession() {
        session = filterFeedSession(
            liveStories: edition?.stories ?? [],
            selectedFilter: comfort.cancerTag,
            savedIds: savedIds,
            savedSnapshots: savedSnapshots,
            liveNetworkFetchSucceeded: liveFetchSucceeded
        )
    }

    // MARK: Story actions (100% local)

    func toggleExpanded(_ storyId: String) {
        if expandedStoryId == storyId {
            expandedStoryId = nil
        } else {
            if let speaking = speech.speakingStoryId, speaking != storyId {
                speech.stop()
            }
            expandedStoryId = storyId
        }
    }

    func toggleNod(_ storyId: String) {
        let next = toggleStoryIdInList(ids: Array(noddedIds), storyId: storyId)
        noddedIds = Set(next)
        persistence.writeNoddedIds(next)
    }

    func toggleSaved(_ storyId: String) {
        let result = toggleSavedStory(
            storyId: storyId,
            liveStories: edition?.stories ?? [],
            liveNetworkFetchSucceeded: liveFetchSucceeded,
            savedIds: savedIds,
            currentSnapshots: savedSnapshots,
            savedAtIso: Self.nowIso()
        )
        apply(result, persist: true)
    }

    func setQuestion(for story: ReaderStory, to rawQuestion: String) {
        let result = setSavedStoryQuestion(
            story: story,
            rawQuestion: rawQuestion,
            liveStories: edition?.stories ?? [],
            liveNetworkFetchSucceeded: liveFetchSucceeded,
            savedIds: savedIds,
            currentSnapshots: savedSnapshots,
            savedAtIso: Self.nowIso()
        )
        apply(result, persist: true)
    }

    func setGeneralVisitNote(_ raw: String) {
        generalVisitNote = clampClinicQuestion(input: raw)
        persistence.writeVisitNote(generalVisitNote)
    }

    // MARK: Comfort preferences

    func setPaperMode(_ paperMode: Bool) {
        updateComfort(paperMode: paperMode)
    }

    func setTextScale(_ scale: Double) {
        updateComfort(textScale: normalizeTextScale(rawScale: scale))
    }

    func setThumbAlignment(_ alignment: ThumbAlignment) {
        updateComfort(thumbAlignment: alignment)
    }

    func setFilter(_ tag: String) {
        speech.stop()
        expandedStoryId = nil
        updateComfort(cancerTag: normalizeFilterTag(rawTag: tag))
        recomputeSession()
    }

    private func updateComfort(
        paperMode: Bool? = nil,
        textScale: Double? = nil,
        thumbAlignment: ThumbAlignment? = nil,
        cancerTag: String? = nil
    ) {
        let next = ComfortPreferences(
            paperMode: paperMode ?? comfort.paperMode,
            textScale: textScale ?? comfort.textScale,
            thumbAlignment: thumbAlignment ?? comfort.thumbAlignment,
            cancerTag: cancerTag ?? comfort.cancerTag
        )
        guard next != comfort else {
            return
        }
        comfort = next
        persistence.writeComfort(next)
    }

    func present(_ sheet: ReaderSheet) {
        presentedSheet = sheet
    }

    func stopSpeech() {
        speech.stop()
    }
}
