import AVFoundation
import ChairsideCoreKit
import Foundation
import Observation

/// On-device read-aloud, ported from `chairside/app/ios/Runner/AppDelegate.swift`:
/// `AVSpeechSynthesizer` with an `AVAudioSession` `.playback` / `.spokenAudio` category that ducks
/// other audio, a calm `0.46` rate, and a clean stop on second tap, card change, or backgrounding.
/// Speech is synthesized locally; no text is sent anywhere.
@MainActor
@Observable
final class SpeechService: NSObject, AVSpeechSynthesizerDelegate {
    static let unavailableMessage = "Read-aloud is unavailable on this device."

    private(set) var speakingStoryId: String?
    private(set) var unavailableStoryId: String?

    @ObservationIgnored private let synthesizer = AVSpeechSynthesizer()
    @ObservationIgnored private var currentUtteranceID: ObjectIdentifier?

    override init() {
        super.init()
        synthesizer.delegate = self
    }

    func isSpeaking(_ storyId: String) -> Bool {
        speakingStoryId == storyId
    }

    /// Second tap on the same story stops; a tap on another story switches cleanly.
    func toggle(story: ReaderStory, includeStudyNotes: Bool) {
        if speakingStoryId == story.id {
            stop()
            return
        }
        speak(story: story, includeStudyNotes: includeStudyNotes)
    }

    func speak(story: ReaderStory, includeStudyNotes: Bool) {
        let text = buildStorySpeechScript(story: story, includeStudyNotes: includeStudyNotes)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else {
            unavailableStoryId = story.id
            return
        }

        let audioSession = AVAudioSession.sharedInstance()
        do {
            try audioSession.setCategory(.playback, mode: .spokenAudio, options: [.duckOthers])
            try audioSession.setActive(true)
        } catch {
            unavailableStoryId = story.id
            return
        }

        let utterance = AVSpeechUtterance(string: text)
        utterance.rate = 0.46
        utterance.pitchMultiplier = 1.0
        let languageTag = Locale.current.identifier.replacingOccurrences(of: "_", with: "-")
        utterance.voice = AVSpeechSynthesisVoice(language: languageTag)
            ?? AVSpeechSynthesisVoice(language: "en-US")

        if synthesizer.isSpeaking {
            synthesizer.stopSpeaking(at: .immediate)
        }
        unavailableStoryId = nil
        currentUtteranceID = ObjectIdentifier(utterance)
        speakingStoryId = story.id
        synthesizer.speak(utterance)
    }

    func stop() {
        let wasActive = currentUtteranceID != nil || synthesizer.isSpeaking
        currentUtteranceID = nil
        speakingStoryId = nil
        if synthesizer.isSpeaking {
            synthesizer.stopSpeaking(at: .immediate)
        }
        if wasActive {
            deactivateAudioSession()
        }
    }

    private func finish(utteranceID: ObjectIdentifier) {
        guard utteranceID == currentUtteranceID else {
            return
        }
        currentUtteranceID = nil
        speakingStoryId = nil
        deactivateAudioSession()
    }

    private func deactivateAudioSession() {
        try? AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
    }

    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        let utteranceID = ObjectIdentifier(utterance)
        Task { @MainActor [weak self] in
            self?.finish(utteranceID: utteranceID)
        }
    }

    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) {
        let utteranceID = ObjectIdentifier(utterance)
        Task { @MainActor [weak self] in
            self?.finish(utteranceID: utteranceID)
        }
    }
}
