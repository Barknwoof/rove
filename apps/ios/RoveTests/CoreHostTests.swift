import XCTest

@testable import Rove

/// The real core in the app: that it opens, and that it works with the Keychain.
final class CoreHostTests: XCTestCase {
    private let secrets = KeychainSecretStore(service: "app.rove.tests.core")
    private var root = URL.temporaryDirectory
    private var folders: CoreFolders { CoreFolders(support: root, caches: root.appending(path: "Caches")) }

    override func setUpWithError() throws {
        root = URL.temporaryDirectory.appending(path: UUID().uuidString)
        try secrets.deleteAll()
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
        try secrets.deleteAll()
    }

    @MainActor
    func testItOpensAndKnowsTheVersion() async throws {
        let host = CoreHost(folders: folders, secrets: secrets)
        await host.open()
        guard case .open(let core, let version) = host.state else { return XCTFail("\(host.state)") }
        let expected = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        XCTAssertEqual(version.version, expected, "MARKETING_VERSION must follow Cargo.toml")
        XCTAssertEqual(core.secretState().persistence, .persistent)
        let values = try folders.downloads.resourceValues(forKeys: [.isExcludedFromBackupKey])
        XCTAssertEqual(values.isExcludedFromBackup, true)
        try await core.shutdown()
    }

    @MainActor
    func testALibraryThatCannotBeOpenedIsReportedAndLeftAlone() async throws {
        let database = folders.data.appending(path: "rove.db")
        try FileManager.default.createDirectory(at: folders.data, withIntermediateDirectories: true)
        let damaged = Data(repeating: 0x5A, count: 8_192)
        try damaged.write(to: database)
        let host = CoreHost(folders: folders, secrets: secrets)
        await host.open()
        guard case .failed(let problem) = host.state else { return XCTFail("\(host.state)") }
        XCTAssertEqual(problem, .corrupt)
        XCTAssertEqual(try Data(contentsOf: database), damaged)
    }

    func testALoginGoesThroughTheCoreIntoTheKeychain() async throws {
        let first = try await RoveCore.open(paths: folders.paths, secrets: secrets, listener: nil)
        let source = NewSource(kind: "test", name: "Home", configJson: "{}", credential: "canary-password")
        let id = try await first.addSource(source: source)
        try await first.shutdown()
        let files = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil)
        while let file = files?.nextObject() as? URL {
            guard let content = try? Data(contentsOf: file) else { continue }
            XCTAssertNil(content.range(of: Data("canary-password".utf8)), file.lastPathComponent)
        }

        let second = try await RoveCore.open(paths: folders.paths, secrets: secrets, listener: nil)
        let sources = try await second.sources()
        XCTAssertEqual(sources.map(\.hasCredential), [true])
        let cleanup = try await second.removeSource(sourceId: id)
        XCTAssertEqual(cleanup, .deleted)
        try await second.shutdown()
    }

    @MainActor
    func testLoginsOfAnEarlierInstallationAreDeleted() async throws {
        try secrets.set(reference: "left-over", secret: Data("old".utf8))
        let host = CoreHost(folders: folders, secrets: secrets)
        await host.open()
        XCTAssertNil(try secrets.get(reference: "left-over"))
        guard case .open(let core, _) = host.state else { return XCTFail("\(host.state)") }
        try await core.shutdown()
    }
}
