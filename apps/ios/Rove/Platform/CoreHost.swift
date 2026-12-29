import Foundation
import Observation

/// Opens the core once and keeps it for the life of the process. Make only one for a directory, because there must be
/// only one core for a library.
@MainActor
@Observable
final class CoreHost {
    enum State {
        case opening
        case open(RoveCore, CoreVersion)
        /// The library was left as it is. Opening is tried again when the app starts the next time.
        case failed(StorageProblem?)
    }

    private(set) var state = State.opening

    @ObservationIgnored private var started = false
    @ObservationIgnored private let folders: CoreFolders
    @ObservationIgnored private let secrets: KeychainSecretStore

    init(folders: CoreFolders = .standard, secrets: KeychainSecretStore = KeychainSecretStore()) {
        self.folders = folders
        self.secrets = secrets
    }

    /// Safe to call again, for instance for a second window.
    func open() async {
        guard !started else { return }
        started = true
        do {
            state = .open(try await Self.open(folders, secrets), coreVersion())
        } catch CoreError.NewerSettings {
            state = .failed(.newerSchema)
        } catch CoreError.Storage(let problem, _) {
            state = .failed(problem)
        } catch {
            state = .failed(nil)
        }
    }

    /// Away from the main actor, because it reads from storage.
    private nonisolated static func open(
        _ folders: CoreFolders, _ secrets: KeychainSecretStore
    ) async throws -> RoveCore {
        if !folders.holdLibrary {
            // The Keychain outlives the app. Without a library, nothing refers to what an earlier installation left.
            try? secrets.deleteAll()
        }
        let core = try await RoveCore.open(paths: folders.paths, secrets: secrets, listener: nil)
        try? folders.excludeDownloadsFromBackup()
        return core
    }
}

/// Where the core keeps its files.
struct CoreFolders: Sendable {
    let data: URL
    let cache: URL
    let downloads: URL
    let logs: URL

    static var standard: CoreFolders {
        CoreFolders(
            support: URL.applicationSupportDirectory.appending(path: "Rove"),
            caches: URL.cachesDirectory.appending(path: "Rove")
        )
    }

    init(support: URL, caches: URL) {
        data = support.appending(path: "Library")
        downloads = support.appending(path: "Downloads")
        logs = support.appending(path: "Logs")
        cache = caches
    }

    var paths: AppPaths {
        AppPaths(data: data.path, cache: cache.path, downloads: downloads.path, logs: logs.path)
    }

    /// The name that the core gives its database.
    var holdLibrary: Bool {
        FileManager.default.fileExists(atPath: data.appending(path: "rove.db").path)
    }

    /// Downloaded music can be fetched again. The core has made the folder by now.
    func excludeDownloadsFromBackup() throws {
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var folder = downloads
        try folder.setResourceValues(values)
    }
}
