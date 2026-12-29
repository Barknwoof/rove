import Security
import XCTest

@testable import Rove

/// Runs against the Keychain of the simulator or device.
final class KeychainSecretStoreTests: XCTestCase {
    private let service = "app.rove.tests"

    /// Each one is like the store after a restart, because nothing is kept in memory.
    private var store: KeychainSecretStore { KeychainSecretStore(service: service) }

    override func setUpWithError() throws {
        try store.deleteAll()
    }

    override func tearDownWithError() throws {
        try store.deleteAll()
    }

    func testASecretIsKeptReplacedAndDeleted() throws {
        XCTAssertNil(try store.get(reference: "a"))
        try store.set(reference: "a", secret: Data("first".utf8))
        XCTAssertEqual(try store.get(reference: "a"), Data("first".utf8))
        try store.set(reference: "a", secret: Data("second".utf8))
        XCTAssertEqual(try store.get(reference: "a"), Data("second".utf8))
        try store.delete(reference: "a")
        XCTAssertNil(try store.get(reference: "a"))
        try store.delete(reference: "a")
        XCTAssertEqual(try store.persistence(), .persistent)
    }

    func testAnySecretAndReferenceComesBackUnchanged() throws {
        let secrets = [Data([0]), Data((0..<4_096).map { UInt8($0 % 256) })]
        for reference in [".", "A-b_c.9", String(repeating: "x", count: 128)] {
            for secret in secrets {
                try store.set(reference: reference, secret: secret)
                XCTAssertEqual(try store.get(reference: reference), secret)
            }
        }
    }

    func testReferencesAndServicesAreApart() throws {
        let other = KeychainSecretStore(service: service + ".other")
        defer { try? other.deleteAll() }
        try store.set(reference: "a", secret: Data("a".utf8))
        try store.set(reference: "b", secret: Data("b".utf8))
        try other.set(reference: "a", secret: Data("other".utf8))
        try store.delete(reference: "a")
        XCTAssertEqual(try store.get(reference: "b"), Data("b".utf8))
        try store.deleteAll()
        XCTAssertNil(try store.get(reference: "b"))
        XCTAssertEqual(try other.get(reference: "a"), Data("other".utf8))
    }

    func testItemsStayOnThisDeviceAndCanBeReadAfterTheFirstUnlock() throws {
        try store.set(reference: "a", secret: Data("secret".utf8))
        // Also after a change, which must not loosen it.
        try store.set(reference: "a", secret: Data("changed".utf8))
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrSynchronizable: kSecAttrSynchronizableAny,
            kSecReturnAttributes: true,
        ]
        var found: CFTypeRef?
        XCTAssertEqual(SecItemCopyMatching(query as CFDictionary, &found), errSecSuccess)
        let attributes = try XCTUnwrap(found as? [String: Any])
        XCTAssertEqual(
            attributes[kSecAttrAccessible as String] as? String,
            kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String
        )
        XCTAssertNotEqual(attributes[kSecAttrSynchronizable as String] as? Bool, true)
    }
}
