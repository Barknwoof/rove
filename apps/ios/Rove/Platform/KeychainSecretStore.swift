import Foundation
import Security

/// Keeps logins in the Keychain of this device.
///
/// They can be read from the first unlock after a restart, because music goes on while the device is locked. They are
/// never synchronised, and a backup restored on another device does not bring them back.
final class KeychainSecretStore: PlatformSecretStore {
    private let service: String

    init(service: String = "app.rove.credentials") {
        self.service = service
    }

    func set(reference: String, secret: Data) throws {
        let content: [CFString: Any] = [
            kSecValueData: secret,
            kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        var status = SecItemUpdate(item(reference) as CFDictionary, content as CFDictionary)
        if status == errSecItemNotFound {
            let new = item(reference).merging(content) { $1 }
            status = SecItemAdd(new as CFDictionary, nil)
            if status == errSecDuplicateItem {
                // Another thread was faster.
                status = SecItemUpdate(item(reference) as CFDictionary, content as CFDictionary)
            }
        }
        try check(status)
    }

    func get(reference: String) throws -> Data? {
        var query = item(reference)
        query[kSecReturnData] = true
        query[kSecMatchLimit] = kSecMatchLimitOne
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        if status == errSecItemNotFound { return nil }
        try check(status)
        guard let secret = found as? Data else { throw SecretStoreFailure.Corrupt }
        return secret
    }

    func delete(reference: String) throws {
        try deleteItems(item(reference))
    }

    func persistence() throws -> SecretPersistence {
        .persistent
    }

    /// Deletes every login of this app.
    func deleteAll() throws {
        try deleteItems(allItems)
    }

    private func deleteItems(_ query: [CFString: Any]) throws {
        let status = SecItemDelete(query as CFDictionary)
        if status != errSecItemNotFound { try check(status) }
    }

    private var allItems: [CFString: Any] {
        [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrSynchronizable: false,
        ]
    }

    private func item(_ reference: String) -> [CFString: Any] {
        var query = allItems
        query[kSecAttrAccount] = reference
        return query
    }

    private func check(_ status: OSStatus) throws {
        switch status {
        case errSecSuccess:
            return
        case errSecInteractionNotAllowed, errSecAuthFailed, errSecUserCanceled:
            // Most likely the device was not unlocked since it started.
            throw SecretStoreFailure.Denied
        case errSecDecode:
            throw SecretStoreFailure.Corrupt
        case errSecNotAvailable, errSecMissingEntitlement:
            // The second one happens when a tool signed the app without a Keychain group.
            throw SecretStoreFailure.Unavailable
        default:
            throw SecretStoreFailure.Other
        }
    }
}
