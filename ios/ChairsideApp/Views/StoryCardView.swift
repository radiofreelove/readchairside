import ChairsideCoreKit
import SwiftUI

/// Two-layer story card with unmerged accessibility elements: Layer 1 (badge, headline, takeaway,
/// notices, source) expands Layer 2 (plain-English breakdown, study context, glossary, source link),
/// followed by the private question editor and distinct Nod / Save / Listen / Study notes controls.
struct StoryCardView: View {
    @Environment(ReaderStore.self) private var store
    @Environment(SpeechService.self) private var speech
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.chairsideScale) private var scale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    let story: ReaderStory
    let index: Int
    let total: Int
    let isExpanded: Bool
    let isNodded: Bool
    let isSaved: Bool
    let isInactiveSaved: Bool
    let savedQuestion: String

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            StoryLayerOne(
                story: story,
                index: index,
                total: total,
                isInactiveSaved: isInactiveSaved,
                inactiveBannerText: store.copy.inactiveSavedStoryBannerText
            )
            .contentShape(Rectangle())
            .onTapGesture { toggleExpanded() }

            if isExpanded {
                StoryLayerTwo(story: story)
                    .transition(reduceMotion ? .identity : .opacity.combined(with: .move(edge: .top)))
            }

            if isExpanded || isSaved {
                InlineClinicQuestionEditor(
                    editorId: story.id,
                    question: savedQuestion,
                    title: "Question for my oncologist",
                    addButtonLabel: "Add question for my oncologist",
                    editButtonLabel: "Edit question",
                    placeholder: "Write a question for your care team",
                    onSave: { store.setQuestion(for: story, to: $0) }
                )
                .padding(.top, 14)
            }

            if speech.unavailableStoryId == story.id {
                Text(SpeechService.unavailableMessage)
                    .chairsideFont(.secondary.sized(14))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()
                    .padding(.top, 10)
            }

            actionRow
                .padding(.top, 16)
        }
        .padding(18)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 16, style: .continuous).fill(palette.card))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(palette.border))
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.22), value: isExpanded)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("story-card-\(story.id)")
    }

    private var actionRow: some View {
        AdaptiveActionStack {
            QuietNodButton(storyId: story.id, nodded: isNodded) {
                store.toggleNod(story.id)
            }
            SaveForOncologistButton(storyId: story.id, saved: isSaved) {
                store.toggleSaved(story.id)
            }
            ListenQuietlyButton(storyId: story.id, speaking: speech.isSpeaking(story.id)) {
                speech.toggle(story: story, includeStudyNotes: isExpanded)
            }
            studyNotesToggle
        }
    }

    private var studyNotesToggle: some View {
        Button(action: toggleExpanded) {
            HStack(spacing: 6) {
                Text(isExpanded ? "Close" : "Study notes")
                    .chairsideFont(.uiLabel.sized(14))
                    .foregroundStyle(palette.secondaryText)
                    .multilineTextAlignment(.center)
                    .neverTruncate()
                Image(systemName: isExpanded ? "chevron.up" : "chevron.down")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(palette.secondaryText)
                    .accessibilityHidden(true)
            }
        }
        .buttonStyle(QuietTextButtonStyle())
        .accessibilityLabel(isExpanded ? "Close study notes" : "Study notes")
        .accessibilityValue(isExpanded ? "Expanded" : "Collapsed")
        .accessibilityIdentifier("study-notes-\(story.id)")
    }

    private func toggleExpanded() {
        if reduceMotion {
            store.toggleExpanded(story.id)
        } else {
            withAnimation(.easeOut(duration: 0.22)) {
                store.toggleExpanded(story.id)
            }
        }
    }
}

/// Layer 1: inactive-saved care-team banner, evidence badge row, serif headline, takeaway,
/// accelerated-approval / correction notices, and source attribution with date.
private struct StoryLayerOne: View {
    @Environment(\.chairsidePalette) private var palette
    let story: ReaderStory
    let index: Int
    let total: Int
    let isInactiveSaved: Bool
    let inactiveBannerText: String

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if isInactiveSaved {
                Text(inactiveBannerText)
                    .chairsideFont(.uiLabel.sized(14.5))
                    .foregroundStyle(palette.primaryText)
                    .neverTruncate()
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 10).fill(palette.well))
                    .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(palette.amber, lineWidth: 1.5))
                    .accessibilityIdentifier("inactive-saved-banner-\(story.id)")
            }

            FlowLayout(spacing: 10, lineSpacing: 6) {
                Text(story.formattedBadge)
                    .chairsideFont(.badge)
                    .foregroundStyle(palette.sage)
                    .neverTruncate()
                    .accessibilityLabel(story.spokenBadge)
                if let jurisdiction = story.jurisdictionBadge {
                    Text(jurisdiction)
                        .chairsideFont(.badge.sized(12))
                        .foregroundStyle(palette.primaryText)
                        .neverTruncate()
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(RoundedRectangle(cornerRadius: 6).fill(palette.well))
                        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(palette.controlBorder))
                }
                if total > 0 {
                    Text("\(index + 1) of \(total)")
                        .chairsideFont(.badge.weighted(400))
                        .foregroundStyle(palette.secondaryText)
                        .neverTruncate()
                }
            }
            .accessibilityElement(children: .contain)

            Text(story.headline)
                .chairsideFont(.headline)
                .foregroundStyle(palette.primaryText)
                .neverTruncate()
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("story-headline-\(story.id)")

            Text(story.whyItMatters)
                .chairsideFont(.bodyLayerOne)
                .foregroundStyle(palette.primaryText)
                .neverTruncate()

            if story.isAcceleratedApproval {
                Text("Accelerated approval - confirmatory trial ongoing")
                    .chairsideFont(.badge.sized(13))
                    .foregroundStyle(palette.amber)
                    .neverTruncate()
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 8).fill(palette.well))
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(palette.amber))
                    .accessibilityLabel("Accelerated approval, confirmatory trial ongoing")
            }

            if story.hasCorrectionNote, let note = story.correctionNote {
                Text("Correction: \(note.trimmingCharacters(in: .whitespacesAndNewlines))")
                    .chairsideFont(.bodyLayerTwo.sized(15))
                    .foregroundStyle(palette.primaryText)
                    .neverTruncate()
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 8).fill(palette.well))
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(palette.controlBorder))
            }

            FlowLayout(spacing: 8, lineSpacing: 4) {
                Text("Source: \(story.resolvedSourceName)")
                    .chairsideFont(.badge.weighted(400))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()
                if let date = story.formattedDate {
                    Text("\u{00B7} \(date)")
                        .chairsideFont(.badge.weighted(400))
                        .foregroundStyle(palette.secondaryText)
                        .neverTruncate()
                        .accessibilityLabel(date)
                }
            }
            .accessibilityElement(children: .contain)
        }
    }
}

/// Layer 2: hairline divider, plain-English breakdown and study context with tappable glossary
/// spans, the offline glossary well, the primary `https://` source link, and an issue-report link.
private struct StoryLayerTwo: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.openURL) private var openURL
    let story: ReaderStory
    @State private var showMailFallback = false

    var body: some View {
        let glossary = summarizeStoryClinicalGlossary(story: story)
        VStack(alignment: .leading, spacing: 14) {
            Rectangle()
                .fill(palette.border)
                .frame(height: 1)
                .padding(.vertical, 2)
                .accessibilityHidden(true)

            GlossaryAnnotatedText(text: story.layerTwoBody, role: .bodyLayerTwo)

            GlossaryAnnotatedText(text: story.studyContext, role: .bodyLayerTwo)
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 12).fill(palette.well))

            if glossary.totalMatched > 0 {
                PlainEnglishGlossaryWell(summary: glossary)
            }

            if isAllowedExternalUrl(rawUrl: story.primarySourceUrl),
               let sourceURL = URL(string: story.primarySourceUrl) {
                Link(destination: sourceURL) {
                    Text(story.primarySourceLabel)
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.sage)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(isOn: false, accent: .sage, cornerRadius: 12, fillWidth: true))
                .accessibilityIdentifier("primary-source-\(story.id)")
            }

            Button(action: reportIssue) {
                Text("Report an issue with this summary")
                    .chairsideFont(.uiLabel.weighted(500))
                    .foregroundStyle(palette.secondaryText)
                    .underline()
                    .multilineTextAlignment(.leading)
                    .neverTruncate()
            }
            .buttonStyle(QuietTextButtonStyle())
            .accessibilityIdentifier("report-issue-\(story.id)")

            if showMailFallback {
                Text("No mail app found. You can write to \(readerCopyConstants().editorialEmail).")
                    .chairsideFont(.secondary.sized(14))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()
            }
        }
        .padding(.top, 14)
    }

    private func reportIssue() {
        let raw = buildIssueReportMailtoUrl(story: story)
        guard isAllowedExternalUrl(rawUrl: raw), let url = URL(string: raw) else {
            showMailFallback = true
            return
        }
        openURL(url) { accepted in
            guard !accepted else {
                return
            }
            Task { @MainActor in
                showMailFallback = true
            }
        }
    }
}

/// Minimal wrapping flow layout for badge and source rows (never clips at large text sizes).
struct FlowLayout: Layout {
    var spacing: CGFloat = 8
    var lineSpacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        var widest: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(ProposedViewSize(width: maxWidth, height: nil))
            let itemWidth = min(size.width, maxWidth)
            if x > 0, x + itemWidth > maxWidth {
                y += lineHeight + lineSpacing
                x = 0
                lineHeight = 0
            }
            x += itemWidth + spacing
            lineHeight = max(lineHeight, size.height)
            widest = max(widest, x - spacing)
        }
        return CGSize(width: proposal.width ?? widest, height: y + lineHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let maxWidth = bounds.width
        var x: CGFloat = 0
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(ProposedViewSize(width: maxWidth, height: nil))
            let itemWidth = min(size.width, maxWidth)
            if x > 0, x + itemWidth > maxWidth {
                y += lineHeight + lineSpacing
                x = 0
                lineHeight = 0
            }
            subview.place(
                at: CGPoint(x: bounds.minX + x, y: bounds.minY + y),
                proposal: ProposedViewSize(width: itemWidth, height: size.height)
            )
            x += itemWidth + spacing
            lineHeight = max(lineHeight, size.height)
        }
    }
}
