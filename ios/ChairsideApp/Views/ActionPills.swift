import SwiftUI

/// Lays out action pills horizontally while they fit, and as a full-width vertical stack whenever the
/// effective text scale exceeds `1.5x` or the width is too narrow, so no label ever truncates.
struct AdaptiveActionStack<Content: View>: View {
    @Environment(\.chairsideScale) private var scale
    @ViewBuilder let content: () -> Content

    var body: some View {
        if scale.prefersVerticalStacks {
            VStack(alignment: .leading, spacing: 10) {
                content()
            }
            .environment(\.pillFillsWidth, true)
        } else {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .center, spacing: 10) {
                    content()
                }
                .environment(\.pillFillsWidth, false)
                VStack(alignment: .leading, spacing: 10) {
                    content()
                }
                .environment(\.pillFillsWidth, true)
            }
        }
    }
}

private struct PillFillsWidthKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var pillFillsWidth: Bool {
        get { self[PillFillsWidthKey.self] }
        set { self[PillFillsWidthKey.self] = newValue }
    }
}

/// Local-only "Leave a quiet nod" acknowledgment (`chairside_nodded_ids_v1`). Never sent anywhere.
struct QuietNodButton: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.pillFillsWidth) private var fillWidth
    let storyId: String
    let nodded: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(nodded ? "Noted quietly" : "Leave a quiet nod")
                .chairsideFont(.nodLabel)
                .foregroundStyle(nodded ? palette.amber : palette.sage)
                .multilineTextAlignment(.center)
                .neverTruncate()
        }
        .buttonStyle(PillButtonStyle(isOn: nodded, accent: .amber, fillWidth: fillWidth))
        .sensoryFeedback(.selection, trigger: nodded)
        .accessibilityLabel(nodded ? "Noted quietly" : "Leave a quiet nod")
        .accessibilityValue(nodded ? "Nodded" : "Not nodded")
        .accessibilityHint("Stays private on this device.")
        .accessibilityAddTraits(nodded ? [.isSelected] : [])
        .accessibilityIdentifier("quiet-nod-\(storyId)")
    }
}

/// Local-only "Save for my oncologist" bookmark (`chairside_saved_ids_v1` + snapshot).
struct SaveForOncologistButton: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.pillFillsWidth) private var fillWidth
    let storyId: String
    let saved: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(saved ? "Saved for my oncologist" : "Save for my oncologist")
                .chairsideFont(.uiLabel)
                .foregroundStyle(saved ? palette.sage : palette.primaryText)
                .multilineTextAlignment(.center)
                .neverTruncate()
        }
        .buttonStyle(PillButtonStyle(isOn: saved, accent: .sage, fillWidth: fillWidth))
        .sensoryFeedback(.selection, trigger: saved)
        .accessibilityLabel(saved ? "Saved for my oncologist" : "Save for my oncologist")
        .accessibilityValue(saved ? "Saved" : "Not saved")
        .accessibilityHint("Keeps this summary in Clinic Visit Prep on this device.")
        .accessibilityAddTraits(saved ? [.isSelected] : [])
        .accessibilityIdentifier("save-oncologist-\(storyId)")
    }
}

/// On-device read-aloud toggle (`SpeechService`).
struct ListenQuietlyButton: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.pillFillsWidth) private var fillWidth
    let storyId: String
    let speaking: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(speaking ? "Stop listening" : "Listen")
                .chairsideFont(.uiLabel)
                .foregroundStyle(speaking ? palette.amber : palette.primaryText)
                .multilineTextAlignment(.center)
                .neverTruncate()
        }
        .buttonStyle(PillButtonStyle(isOn: speaking, accent: .amber, fillWidth: fillWidth))
        .accessibilityLabel(speaking ? "Stop listening" : "Listen quietly")
        .accessibilityValue(speaking ? "Playing" : "Not playing")
        .accessibilityAddTraits(speaking ? [.isSelected] : [])
        .accessibilityIdentifier("listen-\(storyId)")
    }
}
