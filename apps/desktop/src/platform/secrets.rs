//! The desktop secret store: Windows Credential Manager, macOS Keychain or the Linux Secret Service.

use keyring::{Entry, Error};
use rove_platform::{
    Persistence, SecretBytes, SecretRef, SecretStore, SecretStoreError, SessionOnlySecrets,
};
use std::error::Error as StdError;
use std::sync::{Arc, Mutex, PoisonError};

/// The name the user sees in the system's password manager. Changing it loses every stored login.
const SERVICE: &str = "Rove";

/// The store the app will use, and why it is not the system's if that is the case.
#[must_use = "the user must be told when secrets last for this session only"]
pub struct SecretStoreChoice {
    pub store: Arc<dyn SecretStore>,
    /// Set when the system store could not be used and `store` forgets everything on exit. Show it to the user.
    pub fallback_reason: Option<SecretStoreError>,
}

/// Opens the system store, or a [`SessionOnlySecrets`] when there is none (TD-015).
///
/// This can block while D-Bus starts a service, so do not call it on the UI thread or directly in an async task.
/// The system store is looked up once per process: a Secret Service that starts later is found after a restart.
pub fn open_secret_store() -> SecretStoreChoice {
    choose(KeyringStore::open())
}

fn choose(opened: Result<KeyringStore, SecretStoreError>) -> SecretStoreChoice {
    match opened {
        Ok(store) => SecretStoreChoice {
            store: Arc::new(store),
            fallback_reason: None,
        },
        Err(reason) => SecretStoreChoice {
            store: Arc::new(SessionOnlySecrets::new()),
            fallback_reason: Some(reason),
        },
    }
}

/// [`SecretStore`] on the system's own credential store, through the `keyring` crate.
///
/// Windows limits one secret to 2560 bytes. A longer one is refused with `Other`.
#[derive(Debug)]
pub struct KeyringStore {
    service: &'static str,
    /// `set` on Linux looks for an item and then creates it. Two at once could create duplicates, which then cannot
    /// be read.
    access: Mutex<()>,
}

impl KeyringStore {
    /// Connects to the system store. Any failure here means that it cannot be used at all, so it is `Unavailable`.
    pub fn open() -> Result<Self, SecretStoreError> {
        Self::open_as(SERVICE)
    }

    fn open_as(service: &'static str) -> Result<Self, SecretStoreError> {
        match Entry::store_status() {
            Ok(()) => Ok(Self {
                service,
                access: Mutex::new(()),
            }),
            Err(error) => Err(SecretStoreError::Unavailable(error.to_string())),
        }
    }

    fn with_entry<T>(
        &self,
        reference: &SecretRef,
        action: impl FnOnce(&Entry) -> keyring::Result<T>,
    ) -> Result<Option<T>, SecretStoreError> {
        let _access = self.access.lock().unwrap_or_else(PoisonError::into_inner);
        match Entry::new(self.service, reference.as_str()).and_then(|entry| action(&entry)) {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(convert(error)),
        }
    }
}

impl SecretStore for KeyringStore {
    fn set(&self, reference: &SecretRef, secret: &SecretBytes) -> Result<(), SecretStoreError> {
        self.with_entry(reference, |entry| entry.set_secret(secret.expose()))?
            .ok_or_else(|| SecretStoreError::Other("the item vanished while it was written".into()))
    }

    fn get(&self, reference: &SecretRef) -> Result<Option<SecretBytes>, SecretStoreError> {
        self.with_entry(reference, |entry| entry.get_secret().map(SecretBytes::new))
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretStoreError> {
        self.with_entry(reference, Entry::delete_credential)
            .map(|_| ())
    }

    fn persistence(&self) -> Persistence {
        Persistence::Persistent
    }
}

/// Sorts a keyring error into the four kinds the app acts on.
///
/// Some keyring errors carry the raw secret. Only their descriptions are used here, and the bytes are wiped.
fn convert(error: Error) -> SecretStoreError {
    match error {
        Error::NoDefaultStore => {
            SecretStoreError::Unavailable("the system store is not open".into())
        }
        Error::BadEncoding(bytes) => {
            drop(SecretBytes::new(bytes));
            SecretStoreError::Corrupt("unexpected text encoding".into())
        }
        Error::BadDataFormat(bytes, reason) => {
            drop(SecretBytes::new(bytes));
            SecretStoreError::Corrupt(reason.to_string())
        }
        Error::BadStoreFormat(reason) => SecretStoreError::Corrupt(reason),
        Error::Ambiguous(entries) => SecretStoreError::Other(format!(
            "{} items share one reference; remove the extra ones in the system's password manager",
            entries.len()
        )),
        Error::PlatformFailure(cause) => {
            system_error(cause.as_ref()).unwrap_or(SecretStoreError::Other)(cause.to_string())
        }
        Error::NoStorageAccess(cause) => {
            system_error(cause.as_ref()).unwrap_or(SecretStoreError::Denied)(cause.to_string())
        }
        other => SecretStoreError::Other(other.to_string()),
    }
}

type Kind = fn(String) -> SecretStoreError;

/// Reads the system's own error where keyring's categories are too coarse. `None` keeps keyring's category.
#[cfg(target_os = "linux")]
fn system_error(cause: &(dyn StdError + Send + Sync + 'static)) -> Option<Kind> {
    use secret_service::Error as Service;
    match cause.downcast_ref::<Service>()? {
        // The bus or the service went away, or there is no default keyring to store in.
        Service::Unavailable | Service::Zbus(_) | Service::ZbusFdo(_) | Service::NoResult => {
            Some(SecretStoreError::Unavailable)
        }
        Service::Locked | Service::Prompt | Service::PromptDisconnected => {
            Some(SecretStoreError::Denied)
        }
        Service::Crypto(_) => Some(SecretStoreError::Corrupt),
        _ => None,
    }
}

/// Reads the system's own error where keyring's categories are too coarse. `None` keeps keyring's category.
#[cfg(target_os = "macos")]
fn system_error(cause: &(dyn StdError + Send + Sync + 'static)) -> Option<Kind> {
    match cause
        .downcast_ref::<security_framework::base::Error>()?
        .code()
    {
        // errSecNotAvailable, errSecNoSuchKeychain, errSecNoDefaultKeychain
        -25291 | -25294 | -25307 => Some(SecretStoreError::Unavailable),
        // errSecUserCanceled, errSecAuthFailed, errSecInteractionNotAllowed
        -128 | -25293 | -25308 => Some(SecretStoreError::Denied),
        // errSecInvalidKeychain, errSecDecode
        -25295 | -26275 => Some(SecretStoreError::Corrupt),
        _ => None,
    }
}

/// On Windows, keyring reports "no access" only for a logon session without a credential set, so there is no store.
#[cfg(target_os = "windows")]
fn system_error(cause: &(dyn StdError + Send + Sync + 'static)) -> Option<Kind> {
    cause
        .to_string()
        .contains("ERROR_NO_SUCH_LOGON_SESSION")
        .then_some(SecretStoreError::Unavailable as Kind)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn system_error(_cause: &(dyn StdError + Send + Sync + 'static)) -> Option<Kind> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(text: &str) -> SecretRef {
        SecretRef::new(text).unwrap()
    }

    #[test]
    fn falls_back_to_the_session_and_says_why() {
        let reason = SecretStoreError::Unavailable("no bus".into());
        let choice = choose(Err(reason.clone()));
        assert_eq!(choice.fallback_reason, Some(reason));
        assert_eq!(choice.store.persistence(), Persistence::SessionOnly);

        let a = reference("a");
        choice.store.set(&a, &SecretBytes::new(vec![7])).unwrap();
        assert_eq!(choice.store.get(&a).unwrap().unwrap().expose(), [7]);
    }

    #[test]
    fn errors_are_sorted_and_never_carry_the_secret() {
        let canary = || b"canary".to_vec();
        let cases = [
            (Error::NoDefaultStore, "Unavailable"),
            (Error::NoStorageAccess("locked".into()), "Denied"),
            (Error::PlatformFailure("odd".into()), "Other"),
            (Error::BadEncoding(canary()), "Corrupt"),
            (Error::BadDataFormat(canary(), "bad".into()), "Corrupt"),
            (Error::BadStoreFormat("bad".into()), "Corrupt"),
            (Error::TooLong("secret".into(), 2560), "Other"),
        ];
        for (error, kind) in cases {
            let shown = format!("{:?}", convert(error));
            assert!(shown.starts_with(kind), "{shown}");
            // 99, 97, 110 are the first bytes of the canary as Debug would print them.
            assert!(!shown.contains("canary") && !shown.contains("99, 97, 110"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_service_errors_are_sorted() {
        use secret_service::Error as Service;
        let cases = [
            (Service::Unavailable, "Unavailable"),
            (Service::NoResult, "Unavailable"),
            (Service::Locked, "Denied"),
            (Service::Prompt, "Denied"),
            (Service::Crypto("bad padding"), "Corrupt"),
        ];
        for (cause, kind) in cases {
            let shown = format!("{:?}", convert(Error::PlatformFailure(Box::new(cause))));
            assert!(shown.starts_with(kind), "{shown}");
        }
    }

    /// The store is opened once per process, so the check runs in a child process that has no session bus.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_missing_secret_service_is_reported_as_unavailable() {
        const CHILD: &str = "ROVE_TEST_WITHOUT_SESSION_BUS";
        if std::env::var_os(CHILD).is_some() {
            let choice = open_secret_store();
            assert!(
                matches!(
                    choice.fallback_reason,
                    Some(SecretStoreError::Unavailable(_))
                ),
                "{:?}",
                choice.fallback_reason
            );
            assert_eq!(choice.store.persistence(), Persistence::SessionOnly);
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "platform::secrets::tests::a_missing_secret_service_is_reported_as_unavailable",
            ])
            .env(CHILD, "1")
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                "unix:path=/nonexistent/rove-test-bus",
            )
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("1 passed"),
            "{text}"
        );
    }

    #[test]
    #[ignore = "writes to the real system keystore; CI runs it where one exists"]
    fn round_trip_in_the_system_keystore() {
        let store = KeyringStore::open_as("Rove automated test").unwrap();
        assert_eq!(store.persistence(), Persistence::Persistent);
        let item = reference(&format!("round-trip-{}", std::process::id()));

        store.delete(&item).unwrap();
        assert!(store.get(&item).unwrap().is_none());

        // Not valid UTF-8, so this also proves that bytes are kept as they are.
        store
            .set(&item, &SecretBytes::new(vec![0, 159, 146, 150]))
            .unwrap();
        let second = KeyringStore::open_as("Rove automated test").unwrap();
        assert_eq!(
            second.get(&item).unwrap().unwrap().expose(),
            [0, 159, 146, 150]
        );

        store
            .set(&item, &SecretBytes::from("replaced".to_owned()))
            .unwrap();
        assert_eq!(second.get(&item).unwrap().unwrap().expose(), b"replaced");

        store.delete(&item).unwrap();
        store.delete(&item).unwrap();
        assert!(second.get(&item).unwrap().is_none());
    }
}
