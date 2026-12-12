import ChairsideCoreKit
import Foundation

/// Exact `NSUserDefaults` `v1` persistence for the five local reader domains, with seamless
/// read-fallback migration from the legacy Flutter `shared_preferences` (`flutter.`-prefixed) keys.
///
/// Wire formats (unchanged from the Flutter app, so in-place upgrades keep every bookmark):
/// - `chairside_comfort_preferences_v1`: JSON string `{paperMode, textScale, thumbAlignment, cancerTag}`
///   (legacy pipe-delimited strings and `GI` / `Blood` aliases are decoded by `chairside-core`).
/// - `chairside_nodded_ids_v1`, `chairside_saved_ids_v1`: string arrays (a JSON string array is also accepted).
/// - `chairside_saved_snapshots_v1`: JSON object string keyed by story ID.
/// - `chairside_visit_note_v1`: plain string, removed when blank.
struct LocalStatePersistence {
    let defaults: UserDefaults
    let keys: PersistenceKeySpec

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        keys = persistenceKeys()
    }

    private var legacyFlutterKeys: [String] {
        [
            keys.legacyFlutterComfortPreferencesKey,
            keys.legacyFlutterNoddedIdsKey,
            keys.legacyFlutterSavedIdsKey,
            keys.legacyFlutterSavedSnapshotsKey,
            keys.legacyFlutterVisitNoteKey,
        ]
    }

    private var canonicalKeys: [String] {
        [
            keys.comfortPreferencesKey,
            keys.noddedIdsKey,
            keys.savedIdsKey,
            keys.savedSnapshotsKey,
            keys.visitNoteKey,
        ]
    }

    /// Synchronously hydrates all five domains (canonical `v1` keys first, `flutter.` keys merged in).
    func hydrate() -> HydratedLocalState {
        hydrateLocalReaderState(
            comfortV1Raw: string(for: keys.comfortPreferencesKey),
            legacyFlutterComfortRaw: string(for: keys.legacyFlutterComfortPreferencesKey),
            noddedIdsV1: idList(for: keys.noddedIdsKey),
            legacyFlutterNoddedIds: idList(for: keys.legacyFlutterNoddedIdsKey),
            savedIdsV1: idList(for: keys.savedIdsKey),
            legacyFlutterSavedIds: idList(for: keys.legacyFlutterSavedIdsKey),
            savedSnapshotsV1Raw: string(for: keys.savedSnapshotsKey),
            legacyFlutterSavedSnapshotsRaw: string(for: keys.legacyFlutterSavedSnapshotsKey),
            visitNoteV1Raw: string(for: keys.visitNoteKey),
            legacyFlutterVisitNoteRaw: string(for: keys.legacyFlutterVisitNoteKey)
        )
    }

    var hasLegacyFlutterState: Bool {
        legacyFlutterKeys.contains { defaults.object(forKey: $0) != nil }
    }

    /// Hydrates and, when legacy `flutter.` keys exist, rewrites the merged state under the canonical
    /// `v1` keys before removing the legacy keys (so an un-save or un-nod is never resurrected).
    func hydrateAndMigrate() -> HydratedLocalState {
        let state = hydrate()
        guard hasLegacyFlutterState else {
            return state
        }
        writeComfort(state.comfortPreferences)
        writeNoddedIds(state.noddedIds)
        writeSavedIds(state.savedIds)
        writeSavedSnapshots(state.savedSnapshots)
        writeVisitNote(state.generalVisitNote)
        for key in legacyFlutterKeys {
            defaults.removeObject(forKey: key)
        }
        return state
    }

    /// Removes every canonical and legacy reader key (DEBUG `-UITestResetState` only).
    func resetAll() {
        for key in canonicalKeys + legacyFlutterKeys {
            defaults.removeObject(forKey: key)
        }
    }

    // MARK: Writers

    func writeComfort(_ prefs: ComfortPreferences) {
        defaults.set(encodeComfortPreferences(prefs: prefs), forKey: keys.comfortPreferencesKey)
    }

    func writeNoddedIds(_ ids: [String]) {
        defaults.set(normalizeStoryIdList(ids: ids), forKey: keys.noddedIdsKey)
    }

    func writeSavedIds(_ ids: [String]) {
        defaults.set(normalizeStoryIdList(ids: ids), forKey: keys.savedIdsKey)
    }

    func writeSavedSnapshots(_ entries: [SavedStoryEntry]) {
        if entries.isEmpty {
            defaults.removeObject(forKey: keys.savedSnapshotsKey)
        } else {
            defaults.set(encodeSavedSnapshotsJson(entries: entries), forKey: keys.savedSnapshotsKey)
        }
    }

    func writeVisitNote(_ note: String) {
        if let encoded = encodeVisitNote(raw: note) {
            defaults.set(encoded, forKey: keys.visitNoteKey)
        } else {
            defaults.removeObject(forKey: keys.visitNoteKey)
        }
    }

    // MARK: Tolerant readers

    func string(for key: String) -> String? {
        switch defaults.object(forKey: key) {
        case let value as String:
            value
        case let data as Data:
            String(data: data, encoding: .utf8)
        default:
            nil
        }
    }

    func idList(for key: String) -> [String] {
        switch defaults.object(forKey: key) {
        case let list as [String]:
            normalizeStoryIdList(ids: list)
        case let list as [Any]:
            normalizeStoryIdList(ids: list.compactMap { $0 as? String })
        case let raw as String:
            decodeStoryIdList(rawJson: raw)
        default:
            []
        }
    }
}
