import ChairsideCoreKit
import Foundation

/// Temporary offline edition cache (`chairside_cached_edition_v2.json`) stored in the app's
/// Caches directory and flagged `isExcludedFromBackup`, written atomically via `.tmp` + replace.
struct EditionCacheStore: Sendable {
    let directory: URL
    let filename: String

    init(directory: URL, filename: String = persistenceKeys().offlineEditionCacheFilename) {
        self.directory = directory
        self.filename = filename
    }

    static func appCaches() -> EditionCacheStore {
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return EditionCacheStore(directory: caches)
    }

    var fileURL: URL {
        directory.appendingPathComponent(filename, isDirectory: false)
    }

    var temporaryURL: URL {
        directory.appendingPathComponent(filename + ".tmp", isDirectory: false)
    }

    /// Reads and validates the cached edition (rows without an `https://` source are quarantined by the core).
    func read() -> ParsedEdition? {
        guard let data = try? Data(contentsOf: fileURL),
              let json = String(data: data, encoding: .utf8) else {
            return nil
        }
        return try? parseEditionCacheJson(rawJson: json)
    }

    var hasValidNonEmptyCache: Bool {
        guard let cached = read() else {
            return false
        }
        return !cached.stories.isEmpty
    }

    /// Writes `.tmp` then atomically replaces the live file, and marks it excluded from iCloud Backup.
    func write(_ edition: ParsedEdition) throws {
        let json = try encodeEditionCacheJson(edition: edition)
        let fileManager = FileManager.default
        try fileManager.createDirectory(at: directory, withIntermediateDirectories: true)
        if fileManager.fileExists(atPath: temporaryURL.path) {
            try fileManager.removeItem(at: temporaryURL)
        }
        try Data(json.utf8).write(to: temporaryURL, options: [.withoutOverwriting])
        if fileManager.fileExists(atPath: fileURL.path) {
            _ = try fileManager.replaceItemAt(fileURL, withItemAt: temporaryURL)
        } else {
            try fileManager.moveItem(at: temporaryURL, to: fileURL)
        }
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var target = fileURL
        try target.setResourceValues(values)
    }

    func remove() {
        try? FileManager.default.removeItem(at: fileURL)
        try? FileManager.default.removeItem(at: temporaryURL)
    }

    /// Migrates any oversized legacy `chairside_cached_edition_v1` `NSUserDefaults` entry into the
    /// `v2` file (only when no `v2` file exists yet) and then purges every legacy cache key.
    func purgeLegacyUserDefaultsCache(in defaults: UserDefaults) {
        let legacyKeys = persistenceKeys().legacyEditionCacheKeysToPurge
        if read() == nil {
            for key in legacyKeys {
                guard let raw = defaults.string(forKey: key),
                      let legacy = try? parseEditionCacheJson(rawJson: raw),
                      !legacy.stories.isEmpty else {
                    continue
                }
                try? write(legacy)
                break
            }
        }
        for key in legacyKeys {
            defaults.removeObject(forKey: key)
        }
    }
}
