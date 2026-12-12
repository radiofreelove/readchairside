import ChairsideCoreKit
import SwiftUI

/// Segmented-style choice row built from large pills: horizontal while it fits, stacked vertically
/// above `1.5x` effective text scale. Each option exposes `.isSelected` to VoiceOver.
struct ChoiceRow<Value: Hashable>: View {
    @Environment(\.chairsidePalette) private var palette
    let options: [(value: Value, label: String, spokenLabel: String)]
    let selection: Value
    let identifierPrefix: String
    let onSelect: (Value) -> Void

    var body: some View {
        AdaptiveActionStack {
            ForEach(Array(options.enumerated()), id: \.offset) { index, option in
                let isSelected = option.value == selection
                Button {
                    onSelect(option.value)
                } label: {
                    Text(option.label)
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(isSelected ? palette.sage : palette.primaryText)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(isOn: isSelected, accent: .sage, cornerRadius: 12))
                .accessibilityLabel(option.spokenLabel)
                .accessibilityAddTraits(isSelected ? [.isSelected] : [])
                .accessibilityIdentifier("\(identifierPrefix)-\(index)")
            }
        }
    }
}

/// Comfort settings: palette, in-app text size multiplier, and thumb-bar side.
struct ComfortSettingsSheet: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                SheetHeader(title: "Comfort settings") { dismiss() }

                sectionTitle("Palette")
                ChoiceRow(
                    options: [(false, "Dark", "Dark"), (true, "Paper", "Paper")],
                    selection: store.comfort.paperMode,
                    identifierPrefix: "comfort-palette",
                    onSelect: { store.setPaperMode($0) }
                )

                sectionTitle("Text size")
                ChoiceRow(
                    options: [
                        (1.0, "1.0x", "100 percent"),
                        (1.2, "1.2x", "120 percent"),
                        (1.4, "1.4x", "140 percent"),
                    ],
                    selection: store.comfort.textScale,
                    identifierPrefix: "comfort-text-size",
                    onSelect: { store.setTextScale($0) }
                )

                sectionTitle("Thumb bar side")
                ChoiceRow(
                    options: [(ThumbAlignment.left, "Left", "Left"), (ThumbAlignment.right, "Right", "Right")],
                    selection: store.comfort.thumbAlignment,
                    identifierPrefix: "comfort-thumb-side",
                    onSelect: { store.setThumbAlignment($0) }
                )

                Text("Increase Contrast in iOS Settings switches Chairside to its high-contrast warm palette.")
                    .chairsideFont(.secondary.sized(14))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()

                Rectangle().fill(palette.border).frame(height: 1).accessibilityHidden(true)

                Button {
                    store.refresh()
                    dismiss()
                } label: {
                    Text(store.isRefreshing ? "Checking for updates..." : "Check for updated edition")
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(store.isRefreshing ? palette.secondaryText : palette.sage)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(cornerRadius: 12, fillWidth: true))
                .disabled(store.isRefreshing)
                .accessibilityIdentifier("comfort-refresh-edition-button")

                Button {
                    store.present(.about)
                } label: {
                    Text("About, safety & editorial standards")
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.primaryText)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(cornerRadius: 12, fillWidth: true))
                .accessibilityIdentifier("comfort-about-button")
            }
            .padding(20)
        }
        .background(palette.card.ignoresSafeArea())
        .accessibilityIdentifier("comfort-settings-sheet")
    }

    private func sectionTitle(_ title: String) -> some View {
        Text(title)
            .chairsideFont(.uiLabel)
            .foregroundStyle(palette.primaryText)
            .accessibilityAddTraits(.isHeader)
            .neverTruncate()
    }
}

/// Diagnosis filter: all advances, Saved, and the 13 canonical cancer topics. Filtering runs
/// entirely in memory on this device; the selection is never sent anywhere.
struct DiagnosisFilterSheet: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let selected = store.session.activeFilterLabel
        let savedCount = Int(store.session.savedCount)
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                SheetHeader(title: "Diagnosis filter") { dismiss() }

                Text("Filtering happens privately on this device.")
                    .chairsideFont(.secondary.sized(14))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()

                sectionTitle("Edition & saved")
                option(
                    value: ReaderFilter.allCancerAdvances,
                    label: ReaderFilter.allCancerAdvances,
                    spoken: ReaderFilter.allCancerAdvances,
                    selected: selected,
                    identifier: "filter-all"
                )
                option(
                    value: ReaderFilter.saved,
                    label: "Saved (\(savedCount))",
                    spoken: savedCount == 1 ? "Saved, 1 story" : "Saved, \(savedCount) stories",
                    selected: selected,
                    identifier: "filter-saved"
                )

                sectionTitle("By cancer topic")
                    .padding(.top, 8)
                ForEach(Array(allDiagnosisTags().enumerated()), id: \.offset) { index, tag in
                    option(value: tag, label: tag, spoken: tag, selected: selected, identifier: "filter-topic-\(index)")
                }
            }
            .padding(20)
        }
        .background(palette.card.ignoresSafeArea())
        .accessibilityIdentifier("diagnosis-filter-sheet")
    }

    private func sectionTitle(_ title: String) -> some View {
        Text(title)
            .chairsideFont(.uiLabel)
            .foregroundStyle(palette.primaryText)
            .accessibilityAddTraits(.isHeader)
            .neverTruncate()
    }

    private func option(value: String, label: String, spoken: String, selected: String, identifier: String) -> some View {
        let isSelected = value == selected
        return Button {
            store.setFilter(value)
            dismiss()
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text(label)
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(isSelected ? palette.sage : palette.primaryText)
                    .multilineTextAlignment(.leading)
                    .neverTruncate()
                    .frame(maxWidth: .infinity, alignment: .leading)
                if isSelected {
                    Image(systemName: "checkmark")
                        .font(.body.weight(.semibold))
                        .foregroundStyle(palette.sage)
                        .accessibilityHidden(true)
                }
            }
        }
        .buttonStyle(PillButtonStyle(isOn: isSelected, accent: .sage, cornerRadius: 12, fillWidth: true))
        .accessibilityLabel(spoken)
        .accessibilityAddTraits(isSelected ? [.isSelected] : [])
        .accessibilityIdentifier(identifier)
    }
}

/// About, safety & editorial standards, with the bundled OFL font license readable offline.
struct AboutSafetySheet: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var showsLicenses = false
    @State private var showMailFallback = false

    private var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "1.1.0"
    }

    private var fontLicenseText: String {
        guard let url = Bundle.main.url(forResource: "OFL", withExtension: "txt"),
              let text = try? String(contentsOf: url, encoding: .utf8) else {
            return "SIL Open Font License 1.1"
        }
        return text
    }

    var body: some View {
        let copy = store.copy
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                SheetHeader(title: "About, safety & editorial standards") { dismiss() }

                sectionTitle("Medical safety")
                Text(copy.medicalDisclaimerVerbatim)
                    .chairsideFont(.bodyLayerTwo)
                    .foregroundStyle(palette.primaryText)
                    .neverTruncate()
                    .padding(14)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 12).fill(palette.well))
                    .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(palette.controlBorder))
                Text(copy.clinicianGuidance)
                    .chairsideFont(.bodyLayerTwo)
                    .foregroundStyle(palette.primaryText)
                    .neverTruncate()

                sectionTitle("Editorial & AI methodology")
                    .padding(.top, 6)
                Text("Every summary is grounded in primary peer-reviewed journals or U.S. FDA oncology notices and reviewed by a human science editor before publication. Automated drafting tools are used strictly on public scientific sources during editorial preparation. Chairside collects zero personal or diagnosis data and sends zero user data to AI.")
                    .chairsideFont(.bodyLayerTwo)
                    .foregroundStyle(palette.primaryText)
                    .neverTruncate()

                sectionTitle("Masthead & contact")
                    .padding(.top, 6)
                Text("\(copy.editorialMasthead) \u{00B7} Version \(appVersion)")
                    .chairsideFont(.badge.weighted(400))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()

                linkPill("Privacy policy", urlString: copy.privacyPolicyUrl, identifier: "about-privacy-link")
                linkPill("Editorial standards", urlString: copy.editorialStandardsUrl, identifier: "about-standards-link")
                Button {
                    contactEditorialDesk(email: copy.editorialEmail)
                } label: {
                    Text("Contact \(copy.editorialEmail)")
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.sage)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(isOn: false, accent: .sage, cornerRadius: 12, fillWidth: true))
                .accessibilityAddTraits(.isLink)
                .accessibilityIdentifier("about-contact-link")

                if showMailFallback {
                    // iPad and Simulator builds may have no mail app to accept `mailto:`; keep the
                    // address readable and selectable instead of failing silently.
                    Text("No mail app is set up on this device. Write to \(copy.editorialEmail).")
                        .chairsideFont(.secondary.sized(14))
                        .foregroundStyle(palette.secondaryText)
                        .neverTruncate()
                        .textSelection(.enabled)
                        .accessibilityIdentifier("about-contact-fallback")
                }

                Button {
                    showsLicenses.toggle()
                } label: {
                    Text(showsLicenses ? "Hide open-source & font licenses" : "Open-source & font licenses")
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.primaryText)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(isOn: showsLicenses, accent: .sage, cornerRadius: 12, fillWidth: true))
                .accessibilityValue(showsLicenses ? "Expanded" : "Collapsed")
                .accessibilityIdentifier("about-licenses-button")

                if showsLicenses {
                    Text("Source Serif 4, Atkinson Hyperlegible Next, and Atkinson Hyperlegible Mono are bundled offline under the SIL Open Font License 1.1.")
                        .chairsideFont(.secondary.sized(15))
                        .foregroundStyle(palette.secondaryText)
                        .neverTruncate()
                    Text(fontLicenseText)
                        .chairsideFont(.badge.weighted(400).sized(12.5))
                        .foregroundStyle(palette.primaryText)
                        .neverTruncate()
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(RoundedRectangle(cornerRadius: 10).fill(palette.well))
                }
            }
            .padding(20)
        }
        .background(palette.card.ignoresSafeArea())
        .accessibilityIdentifier("about-safety-sheet")
    }

    private func sectionTitle(_ title: String) -> some View {
        Text(title)
            .chairsideFont(.uiLabel)
            .foregroundStyle(palette.primaryText)
            .accessibilityAddTraits(.isHeader)
            .neverTruncate()
    }

    /// Opens the editorial desk `mailto:` through `openURL`, matching `StoryCardView.reportIssue()`,
    /// and reveals the inline fallback note when no mail app accepts the URL.
    private func contactEditorialDesk(email: String) {
        let raw = "mailto:\(email)"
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

    @ViewBuilder
    private func linkPill(_ title: String, urlString: String, identifier: String) -> some View {
        if isAllowedExternalUrl(rawUrl: urlString), let url = URL(string: urlString) {
            Link(destination: url) {
                Text(title)
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(palette.sage)
                    .multilineTextAlignment(.center)
                    .neverTruncate()
            }
            .buttonStyle(PillButtonStyle(isOn: false, accent: .sage, cornerRadius: 12, fillWidth: true))
            .accessibilityIdentifier(identifier)
        }
    }
}
