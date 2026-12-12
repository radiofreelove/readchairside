import ChairsideCoreKit
import SwiftUI

/// Clinic Visit Prep: the private general visit note, every saved story (with a clear care-team
/// banner when `chairside-core` flags it retracted or no longer live), per-story questions, and a
/// plain-text export through the native share sheet. Nothing here leaves the device unless the
/// reader explicitly shares it.
struct ClinicVisitPrepView: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let entries = store.session.savedEntries
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                SheetHeader(title: "Clinic Visit Prep") { dismiss() }

                Text("Saved summaries and your private questions stay locally on this device so you can review or print them before an appointment.")
                    .chairsideFont(.secondary.sized(15))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()

                InlineClinicQuestionEditor(
                    editorId: "general-visit-note",
                    question: store.generalVisitNote,
                    title: "Question for my oncologist",
                    addButtonLabel: "Add question for my oncologist",
                    editButtonLabel: "Edit visit question",
                    placeholder: "Add a general question for your next appointment",
                    onSave: { store.setGeneralVisitNote($0) }
                )

                ShareLink(
                    item: store.visitPrepExportText,
                    subject: Text("Chairside Clinic Visit Prep"),
                    message: Text("Chairside Clinic Visit Prep")
                ) {
                    Text("Share / Print visit list")
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.sage)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(isOn: false, accent: .sage, cornerRadius: 12, fillWidth: true))
                .accessibilityHint("Opens the share sheet with a plain-text list of your saved stories and questions.")
                .accessibilityIdentifier("share-visit-list-button")

                Text(entries.isEmpty ? "No saved stories yet" : "Saved stories (\(entries.count))")
                    .chairsideFont(.headline)
                    .foregroundStyle(palette.primaryText)
                    .accessibilityAddTraits(.isHeader)
                    .neverTruncate()
                    .padding(.top, 6)

                if entries.isEmpty {
                    Text("Tap \"Save for my oncologist\" on any card to keep it handy for your next clinic visit.")
                        .chairsideFont(.bodyLayerTwo)
                        .foregroundStyle(palette.secondaryText)
                        .neverTruncate()
                } else {
                    ForEach(entries, id: \.story.id) { entry in
                        VisitPrepEntryCard(entry: entry)
                    }
                }

                Text(store.copy.medicalDisclaimerVerbatim)
                    .chairsideFont(.secondary.sized(14))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()
                    .padding(.top, 8)
            }
            .padding(20)
            .frame(maxWidth: designLayoutTokens().maxFeedContentWidthPt, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(palette.card.ignoresSafeArea())
        .accessibilityIdentifier("clinic-visit-prep")
    }
}

private struct VisitPrepEntryCard: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.chairsidePalette) private var palette
    let entry: SavedStoryEntry

    var body: some View {
        let story = entry.story
        VStack(alignment: .leading, spacing: 10) {
            if entry.isInactive {
                Text(entry.inactiveBannerText ?? store.copy.inactiveSavedStoryBannerText)
                    .chairsideFont(.uiLabel.sized(14.5))
                    .foregroundStyle(palette.primaryText)
                    .neverTruncate()
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 10).fill(palette.well))
                    .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(palette.amber, lineWidth: 1.5))
                    .accessibilityIdentifier("visit-prep-inactive-banner-\(story.id)")
            }

            Text(story.formattedBadge)
                .chairsideFont(.badge)
                .foregroundStyle(palette.sage)
                .neverTruncate()
                .accessibilityLabel(story.spokenBadge)

            Text(story.headline)
                .chairsideFont(.headline)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()

            Text(story.whyItMatters)
                .chairsideFont(.bodyLayerTwo)
                .foregroundStyle(palette.primaryText)
                .neverTruncate()

            Text(sourceLine(for: story))
                .chairsideFont(.badge.weighted(400))
                .foregroundStyle(palette.secondaryText)
                .neverTruncate()

            InlineClinicQuestionEditor(
                editorId: "visit-\(story.id)",
                question: entry.question,
                title: "Question for my oncologist",
                addButtonLabel: "Add question for my oncologist",
                editButtonLabel: "Edit question",
                placeholder: "Write a question for your care team",
                onSave: { store.setQuestion(for: story, to: $0) }
            )

            Button {
                store.toggleSaved(story.id)
            } label: {
                Text("Remove from saved")
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(palette.secondaryText)
                    .multilineTextAlignment(.center)
                    .neverTruncate()
            }
            .buttonStyle(PillButtonStyle(cornerRadius: 12))
            .accessibilityIdentifier("visit-prep-remove-\(story.id)")
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 16, style: .continuous).fill(palette.canvas))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(palette.border))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("visit-prep-entry-\(story.id)")
    }

    private func sourceLine(for story: ReaderStory) -> String {
        if let date = story.formattedDate {
            return "Source: \(story.resolvedSourceName) \u{00B7} \(date)"
        }
        return "Source: \(story.resolvedSourceName)"
    }
}
