import ChairsideCoreKit
import SwiftUI

private let glossaryURLScheme = "chairside-glossary"

/// Renders prose with every clinical term found by `ChairsideCore.annotateClinicalTerms` as an
/// underlined, tappable span that opens a calm native definition sheet. Spans are real links, so
/// VoiceOver lists them in the Links rotor. Matching runs fully offline from the embedded glossary.
struct GlossaryAnnotatedText: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.chairsidePalette) private var palette
    let text: String
    let role: ChairsideTextRole

    var body: some View {
        let spans = annotateClinicalTerms(text: text)
        let currentStore = self.store
        Text(attributed(spans))
            .chairsideFont(role)
            .foregroundStyle(palette.primaryText)
            .tint(palette.sage)
            .neverTruncate()
            .environment(\.openURL, OpenURLAction { url in
                guard let entry = Self.glossaryEntry(for: url, spans: spans) else {
                    return .systemAction
                }
                MainActor.assumeIsolated {
                    currentStore.present(.glossary(term: entry.term, definition: entry.definition))
                }
                return .handled
            })
    }

    private func attributed(_ spans: [GlossaryTextSpan]) -> AttributedString {
        guard spans.contains(where: \.isClinicalTerm) else {
            return AttributedString(text)
        }
        var result = AttributedString()
        for (index, span) in spans.enumerated() {
            var piece = AttributedString(span.text)
            if span.isClinicalTerm, span.definition != nil,
               let url = URL(string: "\(glossaryURLScheme)://term/\(index)") {
                piece.link = url
                piece[AttributeScopes.SwiftUIAttributes.UnderlineStyleAttribute.self] = .single
                piece[AttributeScopes.SwiftUIAttributes.ForegroundColorAttribute.self] = palette.primaryText
            }
            result.append(piece)
        }
        return result
    }

    nonisolated static func glossaryEntry(
        for url: URL,
        spans: [GlossaryTextSpan]
    ) -> (term: String, definition: String)? {
        guard url.scheme == glossaryURLScheme,
              let index = Int(url.lastPathComponent),
              spans.indices.contains(index),
              let definition = spans[index].definition else {
            return nil
        }
        let span = spans[index]
        return (span.matchedTerm ?? span.text, definition)
    }
}

/// Calm native sheet with a single plain-English definition.
struct GlossaryDefinitionSheet: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.dismiss) private var dismiss
    let term: String
    let definition: String

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                SheetHeader(title: term) { dismiss() }
                Text(definition)
                    .chairsideFont(.bodyLayerTwo)
                    .foregroundStyle(palette.primaryText)
                    .neverTruncate()
                Text("Plain-English definition for reading support. Ask your care team what it means for you.")
                    .chairsideFont(.secondary.sized(14))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()
            }
            .padding(20)
        }
        .background(palette.card)
        .accessibilityIdentifier("glossary-definition-sheet")
    }
}

/// Offline Plain-English glossary well listing every matched term in Layer 2.
struct PlainEnglishGlossaryWell: View {
    @Environment(\.chairsidePalette) private var palette
    let summary: StoryGlossarySummary
    @State private var showAll = false

    var body: some View {
        let visible = showAll ? summary.terms : Array(summary.terms.prefix(Int(summary.defaultVisibleLimit)))
        VStack(alignment: .leading, spacing: 12) {
            Text(summary.headerLabel)
                .chairsideFont(.uiLabel)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
            ForEach(visible, id: \.term) { term in
                VStack(alignment: .leading, spacing: 4) {
                    Text(term.term)
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.sage)
                        .neverTruncate()
                    Text(term.definition)
                        .chairsideFont(.bodyLayerTwo.sized(16))
                        .foregroundStyle(palette.primaryText)
                        .neverTruncate()
                }
                .accessibilityElement(children: .combine)
            }
            if summary.hasOverflow {
                Button {
                    showAll.toggle()
                } label: {
                    Text(showAll ? summary.showFewerButtonLabel : (summary.showAllButtonLabel ?? "Show all terms"))
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.sage)
                        .multilineTextAlignment(.leading)
                        .neverTruncate()
                }
                .buttonStyle(QuietTextButtonStyle())
                .accessibilityAddTraits(showAll ? [.isSelected] : [])
                .accessibilityIdentifier("glossary-show-all-\(summary.storyId)")
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12).fill(palette.well))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("glossary-well-\(summary.storyId)")
    }
}

/// Sheet title row with a 52pt "Done" button.
struct SheetHeader: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.chairsideScale) private var scale
    let title: String
    let onDone: () -> Void

    var body: some View {
        let layout = scale.prefersVerticalStacks
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
            : AnyLayout(HStackLayout(alignment: .center, spacing: 12))
        layout {
            Text(title)
                .chairsideFont(.headline)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: onDone) {
                Text("Done")
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(palette.sage)
                    .neverTruncate()
            }
            .buttonStyle(QuietTextButtonStyle())
            .accessibilityIdentifier("sheet-done-button")
        }
    }
}
