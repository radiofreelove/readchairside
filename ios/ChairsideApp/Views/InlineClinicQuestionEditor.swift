import ChairsideCoreKit
import SwiftUI

/// Maximum private clinic question length in Unicode extended grapheme clusters (`chairside-core`
/// `MAX_CLINIC_QUESTION_GRAPHEMES`). The core's `clampClinicQuestion` is the single source of truth.
enum ClinicQuestionLimits {
    static let maxGraphemes = 280
}

/// Private "Question for my oncologist" editor. Text stays on this device (`chairside_saved_snapshots_v1`
/// or `chairside_visit_note_v1`), is clamped to 280 graphemes by `ChairsideCore.clampClinicQuestion`,
/// and shows an accessible live counter.
struct InlineClinicQuestionEditor: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.chairsideScale) private var scale

    let editorId: String
    let question: String
    let title: String
    let addButtonLabel: String
    let editButtonLabel: String
    let placeholder: String
    let onSave: (String) -> Void

    @State private var isEditing = false
    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if isEditing {
                editor
            } else if question.isEmpty {
                Button(action: startEditing) {
                    Text(addButtonLabel)
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.sage)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(cornerRadius: 12, fillWidth: true))
                .accessibilityIdentifier("add-question-\(editorId)")
            } else {
                savedQuestionView
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("question-editor-\(editorId)")
    }

    private var savedQuestionView: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .chairsideFont(.uiLabel)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
            Text(question)
                .chairsideFont(.bodyLayerTwo)
                .foregroundStyle(palette.primaryText)
                .neverTruncate()
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
                .background(RoundedRectangle(cornerRadius: 10).fill(palette.well))
                .accessibilityLabel("\(title): \(question)")
                .accessibilityValue(question)
                .accessibilityIdentifier("saved-question-\(editorId)")
            Button(action: startEditing) {
                Text(editButtonLabel)
                    .chairsideFont(.uiLabel)
                    .foregroundStyle(palette.sage)
                    .multilineTextAlignment(.center)
                    .neverTruncate()
            }
            .buttonStyle(PillButtonStyle(cornerRadius: 12))
            .accessibilityIdentifier("edit-question-\(editorId)")
        }
    }

    private var editor: some View {
        let count = Int(clinicQuestionGraphemeCount(input: draft))
        return VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .chairsideFont(.uiLabel)
                .foregroundStyle(palette.primaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()

            ZStack(alignment: .topLeading) {
                if draft.isEmpty {
                    Text(placeholder)
                        .chairsideFont(.bodyLayerTwo)
                        .foregroundStyle(palette.secondaryText)
                        .neverTruncate()
                        .padding(.horizontal, 5)
                        .padding(.vertical, 8)
                        .accessibilityHidden(true)
                }
                TextEditor(text: $draft)
                    .chairsideFont(.bodyLayerTwo)
                    .foregroundStyle(palette.primaryText)
                    .scrollContentBackground(.hidden)
                    .focused($focused)
                    .frame(minHeight: 120)
                    .accessibilityLabel(title)
                    .accessibilityHint(placeholder)
                    .accessibilityIdentifier("question-input-\(editorId)")
            }
            .padding(8)
            .background(RoundedRectangle(cornerRadius: 10).fill(palette.well))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(focused ? palette.amber : palette.controlBorder, lineWidth: 1.5))
            .onChange(of: draft) { _, newValue in
                if clinicQuestionGraphemeCount(input: newValue) > UInt32(ClinicQuestionLimits.maxGraphemes) {
                    draft = clampClinicQuestion(input: newValue)
                }
            }

            let counterLayout = scale.prefersVerticalStacks
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
                : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 12))
            counterLayout {
                Text("Stays privately on this device")
                    .chairsideFont(.secondary.sized(14))
                    .foregroundStyle(palette.secondaryText)
                    .neverTruncate()
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text("\(min(count, ClinicQuestionLimits.maxGraphemes))/\(ClinicQuestionLimits.maxGraphemes)")
                    .chairsideFont(.badge.weighted(400))
                    .foregroundStyle(count >= ClinicQuestionLimits.maxGraphemes ? palette.amber : palette.secondaryText)
                    .neverTruncate()
                    .accessibilityLabel("\(min(count, ClinicQuestionLimits.maxGraphemes)) of \(ClinicQuestionLimits.maxGraphemes) characters used")
                    .accessibilityIdentifier("question-counter-\(editorId)")
            }

            Text("Quick starter questions")
                .chairsideFont(.uiLabel.sized(14))
                .foregroundStyle(palette.secondaryText)
                .accessibilityAddTraits(.isHeader)
                .neverTruncate()
            ForEach(Array(clinicStarterQuestions().enumerated()), id: \.offset) { index, starter in
                Button {
                    draft = appendStarterClinicQuestion(currentDraft: draft, starterQuestion: starter)
                } label: {
                    Text(starter)
                        .chairsideFont(.secondary.sized(14))
                        .foregroundStyle(palette.primaryText)
                        .multilineTextAlignment(.leading)
                        .neverTruncate()
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(PillButtonStyle(cornerRadius: 10, fillWidth: true))
                .accessibilityHint("Adds this question to your note")
                .accessibilityIdentifier("starter-question-\(editorId)-\(index)")
            }

            AdaptiveActionStack {
                Button(action: save) {
                    Text("Save note")
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.sage)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(isOn: true, accent: .sage, cornerRadius: 12))
                .accessibilityIdentifier("save-question-\(editorId)")

                Button(action: cancel) {
                    Text("Cancel")
                        .chairsideFont(.uiLabel)
                        .foregroundStyle(palette.primaryText)
                        .multilineTextAlignment(.center)
                        .neverTruncate()
                }
                .buttonStyle(PillButtonStyle(cornerRadius: 12))
                .accessibilityIdentifier("cancel-question-\(editorId)")

                if !question.isEmpty {
                    Button(action: remove) {
                        Text("Remove note")
                            .chairsideFont(.uiLabel)
                            .foregroundStyle(palette.amber)
                            .multilineTextAlignment(.center)
                            .neverTruncate()
                    }
                    .buttonStyle(PillButtonStyle(cornerRadius: 12))
                    .accessibilityIdentifier("remove-question-\(editorId)")
                }
            }
        }
    }

    private func startEditing() {
        draft = question
        isEditing = true
        focused = true
    }

    private func save() {
        onSave(clampClinicQuestion(input: draft))
        focused = false
        isEditing = false
    }

    private func cancel() {
        draft = question
        focused = false
        isEditing = false
    }

    private func remove() {
        onSave("")
        draft = ""
        focused = false
        isEditing = false
    }
}
