import ChairsideCoreKit
import SwiftUI

private enum FeedAnchor {
    static let top = "feed-top"
    static let end = "end-of-feed"
}

private struct EndCardMinYKey: PreferenceKey {
    static let defaultValue: CGFloat = .infinity

    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = min(value, nextValue())
    }
}

/// The finite edition: calm masthead, freshness and status notes, at most six story cards
/// (`SESSION_CAP = 6`), and the resting `EndOfFeedCard`, with the one-handed thumb bar pinned below.
struct FeedScreen: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.chairsideScale) private var scale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var scrolledID: String?
    @State private var endCardMinY: CGFloat = .infinity
    @State private var viewportHeight: CGFloat = 0

    private static let scrollSpace = "feed-scroll"

    var body: some View {
        @Bindable var store = store
        GeometryReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    QuietPresenceHeader(minHeight: proxy.size.height * designLayoutTokens().headerSafeTopFraction)
                        .id(FeedAnchor.top)
                    feedBody
                }
                .scrollTargetLayout()
                .frame(maxWidth: designLayoutTokens().maxFeedContentWidthPt)
                .frame(maxWidth: .infinity)
                .padding(.bottom, 12)
            }
            .coordinateSpace(name: Self.scrollSpace)
            .scrollPosition(id: $scrolledID, anchor: .top)
            .scrollDismissesKeyboard(.interactively)
            .onPreferenceChange(EndCardMinYKey.self) { value in
                // The preference callback may be delivered through a Sendable closure; it always
                // runs on the main thread, so hop explicitly onto the main actor.
                MainActor.assumeIsolated {
                    endCardMinY = value
                }
            }
            .onAppear { viewportHeight = proxy.size.height }
            .onChange(of: proxy.size.height) { _, newHeight in
                viewportHeight = newHeight
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                BottomThumbBar(
                    thumbAlignment: store.comfort.thumbAlignment,
                    filterAccessibilityLabel: store.session.filterButtonAccessibilityLabel,
                    hasActiveFilter: store.session.hasActiveFilter,
                    savedCount: Int(store.session.savedCount),
                    showsAbout: !(scale.prefersVerticalStacks && proxy.size.width < 480),
                    showsScrollButton: store.session.visibleStories.count > 1,
                    atEnd: isAtEnd,
                    screenHeight: proxy.size.height,
                    onFilter: { store.present(.filter) },
                    onComfort: { store.present(.comfort) },
                    onVisitPrep: { store.present(.visitPrep) },
                    onAbout: { store.present(.about) },
                    onNext: advance
                )
            }
        }
        .background(palette.canvas.ignoresSafeArea())
        .sheet(item: $store.presentedSheet) { sheet in
            sheetContent(sheet)
                .environment(store)
                .environment(store.speech)
                .chairsideEnvironment(palette: palette, scale: scale)
                .presentationBackground(palette.card)
                .presentationDragIndicator(.visible)
        }
    }

    // MARK: Body sections

    @ViewBuilder
    private var feedBody: some View {
        switch store.phase {
        case let .misconfigured(detail):
            ConfigurationErrorCard(detail: detail)
                .id("configuration-error")
        case let .failed(message) where store.edition == nil:
            FeedErrorCard(message: message, retrying: store.isRefreshing) {
                store.refresh()
            }
            .id("feed-error")
        case .loading where store.edition == nil:
            LoadingEditionCard()
                .id("loading")
        default:
            editionContent
        }
    }

    @ViewBuilder
    private var editionContent: some View {
        if let stamp = store.freshnessStamp {
            EditionFreshnessBar(stamp: stamp)
                .id("freshness")
        }
        if store.showsOfflineBanner {
            OfflineCacheBanner(
                text: store.copy.offlineCacheBannerText,
                staleNotice: store.isStaleOfflineCache ? store.copy.staleCacheNoticeText : nil,
                checking: store.isRefreshing,
                onRetry: { store.refresh() }
            )
            .id("offline-banner")
        }
        if let strip = store.session.activeFilterStripText {
            ActiveFilterStrip(text: strip) {
                store.setFilter(ReaderFilter.allCancerAdvances)
            }
            .id("active-filter")
        }
        if store.session.isSavedView, !store.session.visibleStories.isEmpty {
            VisitPrepPromptCard {
                store.present(.visitPrep)
            }
            .id("visit-prep-prompt")
        }

        let stories = store.session.visibleStories
        let questions = store.savedQuestionsById
        let saved = store.isSavedLookup
        let inactive = store.inactiveSavedIds
        ForEach(Array(stories.enumerated()), id: \.element.id) { index, story in
            StoryCardView(
                story: story,
                index: index,
                total: stories.count,
                isExpanded: store.expandedStoryId == story.id,
                isNodded: store.noddedIds.contains(story.id),
                isSaved: saved.contains(story.id),
                isInactiveSaved: inactive.contains(story.id),
                savedQuestion: questions[story.id] ?? ""
            )
            .id(story.id)
        }

        if let empty = store.session.emptyState {
            EmptyFeedCard(meta: empty) {
                switch empty.kind {
                case .serverEmpty:
                    store.refresh()
                case .savedEmpty, .diagnosisEmpty:
                    store.setFilter(ReaderFilter.allCancerAdvances)
                }
            }
            .id("empty-state")
        }

        if let end = store.session.endOfFeedCard {
            EndOfFeedCard(meta: end, refreshing: store.isRefreshing) {
                store.refresh()
            }
            .background(
                GeometryReader { geometry in
                    Color.clear.preference(
                        key: EndCardMinYKey.self,
                        value: geometry.frame(in: .named(Self.scrollSpace)).minY
                    )
                }
            )
            .id(FeedAnchor.end)
        }
    }

    @ViewBuilder
    private func sheetContent(_ sheet: ReaderSheet) -> some View {
        switch sheet {
        case .filter:
            DiagnosisFilterSheet()
        case .comfort:
            ComfortSettingsSheet()
        case .about:
            AboutSafetySheet()
        case .visitPrep:
            ClinicVisitPrepView()
        case let .glossary(term, definition):
            GlossaryDefinitionSheet(term: term, definition: definition)
                .presentationDetents([.medium, .large])
        }
    }

    // MARK: Thumb-bar scrolling

    private var anchorIDs: [String] {
        var ids = [FeedAnchor.top]
        ids.append(contentsOf: store.session.visibleStories.map(\.id))
        if store.session.endOfFeedCard != nil {
            ids.append(FeedAnchor.end)
        }
        return ids
    }

    private var isAtEnd: Bool {
        guard store.session.endOfFeedCard != nil, viewportHeight > 0 else {
            return false
        }
        return scrolledID == FeedAnchor.end || endCardMinY < viewportHeight - 24
    }

    private func advance() {
        let animation: Animation? = reduceMotion ? nil : .easeInOut(duration: 0.35)
        if isAtEnd {
            withAnimation(animation) { scrolledID = FeedAnchor.top }
            return
        }
        let ids = anchorIDs
        let currentIndex = scrolledID.flatMap { ids.firstIndex(of: $0) } ?? 0
        let nextIndex = min(currentIndex + 1, ids.count - 1)
        withAnimation(animation) { scrolledID = ids[nextIndex] }
    }
}
