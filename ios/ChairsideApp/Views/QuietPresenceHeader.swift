import ChairsideCoreKit
import SwiftUI

/// Masthead: wordmark, truthful companion line, and concise educational disclaimer.
/// It reserves the top ~25% of the viewport as quiet breathing room and holds zero
/// interactive controls, so nothing tappable ever sits in the hard-to-reach upper zone.
struct QuietPresenceHeader: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.chairsidePalette) private var palette
    let minHeight: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(store.copy.appTitle)
                .chairsideFont(.masthead)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()

            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Circle()
                    .fill(palette.presence)
                    .frame(width: 9, height: 9)
                    .accessibilityHidden(true)
                Text(store.copy.quietCompanyLine)
                    .chairsideFont(.secondary)
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()
            }

            Text(store.copy.headerDisclaimerLine)
                .chairsideFont(.secondary.sized(13))
                .foregroundStyle(palette.secondaryText)
                .accessibilityLabel("Curated oncology research summaries, educational only, not medical advice")
                .neverTruncate()
        }
        .padding(.horizontal, 20)
        .padding(.top, 12)
        .padding(.bottom, 10)
        .frame(maxWidth: .infinity, minHeight: minHeight, alignment: .bottomLeading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("quiet-presence-header")
    }
}
