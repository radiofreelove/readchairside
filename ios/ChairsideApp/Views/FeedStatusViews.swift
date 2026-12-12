import ChairsideCoreKit
import SwiftUI

/// Edition date and freshness line (`_EditionFreshnessBar`), formatted by `chairside-core`.
struct EditionFreshnessBar: View {
    @Environment(\.chairsidePalette) private var palette
    let stamp: EditionFreshnessStamp

    var body: some View {
        Text(stamp.visibleText)
            .chairsideFont(.badge.weighted(400))
            .foregroundStyle(palette.secondaryText)
            .neverTruncate()
            .padding(.horizontal, 20)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityLabel(stamp.accessibilityLabel)
            .accessibilityIdentifier("edition-freshness-bar")
    }
}

/// Calm notice shown when the live fetch failed and the cached edition is on screen.
struct OfflineCacheBanner: View {
    @Environment(\.chairsidePalette) private var palette
    let text: String
    let staleNotice: String?
    let checking: Bool
    let onRetry: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(text)
                .chairsideFont(.uiLabel)
                .foregroundStyle(palette.primaryText)
                .neverTruncate()
            if let staleNotice {
                Text(staleNotice)
                    .chairsideFont(.secondary.sized(15))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()
            }
            Button(action: onRetry) {
                Text(checking ? "Checking..." : "Retry")
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(checking ? palette.secondaryText : palette.sage)
                    .multilineTextAlignment(.center)
                    .neverTruncate()
            }
            .buttonStyle(PillButtonStyle(cornerRadius: 12))
            .disabled(checking)
            .accessibilityIdentifier("offline-retry-button")
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12).fill(palette.well))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(palette.amber, lineWidth: 1.5))
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("offline-cache-banner")
    }
}

/// "Showing: <filter>" strip with a one-tap reset to all cancer advances.
struct ActiveFilterStrip: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.chairsideScale) private var scale
    let text: String
    let onShowAll: () -> Void

    var body: some View {
        let layout = scale.prefersVerticalStacks
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
            : AnyLayout(HStackLayout(alignment: .center, spacing: 10))
        layout {
            Text(text)
                .chairsideFont(.uiLabel)
                .foregroundStyle(palette.primaryText)
                .neverTruncate()
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: onShowAll) {
                Text("Show all")
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(palette.sage)
                    .neverTruncate()
            }
            .buttonStyle(QuietTextButtonStyle())
            .accessibilityLabel("Show all cancer advances")
            .accessibilityIdentifier("clear-filter-button")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 4)
        .background(RoundedRectangle(cornerRadius: 12).fill(palette.well))
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("active-filter-strip")
    }
}

/// Entry point into the Clinic Visit Prep sheet while the Saved filter is active.
struct VisitPrepPromptCard: View {
    @Environment(\.chairsidePalette) private var palette
    let onOpen: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Clinic Visit Prep")
                .chairsideFont(.headline)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
            Text("Saved summaries and your private questions stay locally on this device so you can review or print them before an appointment.")
                .chairsideFont(.secondary.sized(15))
                .foregroundStyle(palette.secondaryText)
                .neverTruncate()
            Button(action: onOpen) {
                Text("Open visit prep")
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(palette.sage)
                    .multilineTextAlignment(.center)
                    .neverTruncate()
            }
            .buttonStyle(PillButtonStyle(cornerRadius: 12, fillWidth: true))
            .accessibilityIdentifier("open-visit-prep-button")
        }
        .padding(18)
        .background(RoundedRectangle(cornerRadius: 16).fill(palette.card))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(palette.border))
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .accessibilityElement(children: .contain)
    }
}

/// Calm empty-state card (`_EmptyFilterCard`), copy supplied by `chairside-core`.
struct EmptyFeedCard: View {
    @Environment(\.chairsidePalette) private var palette
    let meta: EmptyFeedCardMeta
    let onAction: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(meta.headline)
                .chairsideFont(.headline)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
            Text(meta.detail)
                .chairsideFont(.bodyLayerTwo)
                .foregroundStyle(palette.secondaryText)
                .neverTruncate()
            Button(action: onAction) {
                Text(meta.actionLabel)
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(palette.sage)
                    .multilineTextAlignment(.center)
                    .neverTruncate()
            }
            .buttonStyle(PillButtonStyle(cornerRadius: 12, fillWidth: true))
            .accessibilityIdentifier("empty-state-action")
        }
        .padding(22)
        .background(RoundedRectangle(cornerRadius: 16).fill(palette.card))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(palette.border))
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("empty-filter-card")
    }
}

/// Honest network failure state shown only when no cached edition exists.
struct FeedErrorCard: View {
    @Environment(\.chairsidePalette) private var palette
    let message: String
    let retrying: Bool
    let onRetry: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Unable to reach the edition")
                .chairsideFont(.headline)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
            Text(message)
                .chairsideFont(.bodyLayerTwo)
                .foregroundStyle(palette.secondaryText)
                .neverTruncate()
            Button(action: onRetry) {
                Text(retrying ? "Checking..." : "Try again")
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(retrying ? palette.secondaryText : palette.sage)
                    .multilineTextAlignment(.center)
                    .neverTruncate()
            }
            .buttonStyle(PillButtonStyle(cornerRadius: 12, fillWidth: true))
            .disabled(retrying)
            .accessibilityIdentifier("feed-error-retry")
        }
        .padding(22)
        .background(RoundedRectangle(cornerRadius: 16).fill(palette.card))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(palette.controlBorder))
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("feed-error-card")
    }
}

/// Release fail-fast state: the build is missing a valid `https://` SUPABASE_URL or anon key.
/// It never falls back to bundled sample stories.
struct ConfigurationErrorCard: View {
    @Environment(\.chairsidePalette) private var palette
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("This copy of Chairside cannot reach its edition")
                .chairsideFont(.headline)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
            Text("The app was built without a valid edition address, so no stories can be shown. Please update Chairside from the App Store. Your saved stories and questions remain on this device.")
                .chairsideFont(.bodyLayerTwo)
                .foregroundStyle(palette.secondaryText)
                .neverTruncate()
            Text(detail)
                .chairsideFont(.badge.weighted(400))
                .foregroundStyle(palette.secondaryText)
                .neverTruncate()
        }
        .padding(22)
        .background(RoundedRectangle(cornerRadius: 16).fill(palette.card))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(palette.amber, lineWidth: 1.5))
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("configuration-error-card")
    }
}

struct LoadingEditionCard: View {
    @Environment(\.chairsidePalette) private var palette

    var body: some View {
        VStack(spacing: 14) {
            ProgressView()
                .tint(palette.sage)
            Text("Loading your edition")
                .chairsideFont(.secondary)
                .foregroundStyle(palette.secondaryText)
                .neverTruncate()
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 40)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("loading-edition")
    }
}

/// Terminal resting state of the finite feed (`EndOfFeedCard`).
struct EndOfFeedCard: View {
    @Environment(\.chairsidePalette) private var palette
    let meta: EndOfFeedCardMeta
    let refreshing: Bool
    let onRefresh: () -> Void

    var body: some View {
        VStack(spacing: 16) {
            Rectangle()
                .fill(palette.border)
                .frame(width: 48, height: 1)
                .accessibilityHidden(true)
                .padding(.bottom, 8)
            Text(meta.heading)
                .chairsideFont(.headline)
                .foregroundStyle(palette.primaryText)
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
                .accessibilityIdentifier("end-of-feed-heading")
            Text(meta.disclaimer)
                .chairsideFont(.secondary.sized(14))
                .foregroundStyle(palette.secondaryText)
                .multilineTextAlignment(.center)
                .neverTruncate()
            if meta.showRefreshButton {
                Button(action: onRefresh) {
                    Text(refreshing ? "Refreshing..." : "Refresh")
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(refreshing ? palette.secondaryText : palette.sage)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(cornerRadius: 12))
                .disabled(refreshing)
                .accessibilityIdentifier("end-of-feed-refresh-button")
                .padding(.top, 4)
            }
        }
        .padding(.horizontal, 28)
        .padding(.top, 36)
        .padding(.bottom, 48)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("end-of-feed-card")
    }
}
