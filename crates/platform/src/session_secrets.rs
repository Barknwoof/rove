use crate::{Persistence, SecretBytes, SecretRef, SecretStore, SecretStoreError};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps secrets in memory until the app closes.
///
/// This is the default when a device has no usable keystore (TD-015). The user signs in again after a restart, and the
/// app must say so. Nothing is written to disk by this type; secrets are wiped when replaced, deleted or dropped.
#[derive(Default)]
pub struct SessionOnlySecrets {
    secrets: Mutex<HashMap<SecretRef, SecretBytes>>,
}

impl SessionOnlySecrets {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<SecretRef, SecretBytes>> {
        // Each operation is a single map call, so a panic elsewhere cannot leave the map half changed.
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for SessionOnlySecrets {
    fn set(&self, reference: &SecretRef, secret: &SecretBytes) -> Result<(), SecretStoreError> {
        self.lock().insert(reference.clone(), secret.clone());
        Ok(())
    }

    fn get(&self, reference: &SecretRef) -> Result<Option<SecretBytes>, SecretStoreError> {
        Ok(self.lock().get(reference).cloned())
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretStoreError> {
        self.lock().remove(reference);
        Ok(())
    }

    fn persistence(&self) -> Persistence {
        Persistence::SessionOnly
    }
}

impl fmt::Debug for SessionOnlySecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionOnlySecrets").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn reference(text: &str) -> SecretRef {
        SecretRef::new(text).unwrap()
    }

    #[test]
    fn stores_replaces_and_deletes() {
        let store: Box<dyn SecretStore> = Box::new(SessionOnlySecrets::new());
        let (a, b) = (reference("a"), reference("b"));
        assert!(store.get(&a).unwrap().is_none());

        store.set(&a, &SecretBytes::new(vec![0, 255, 1])).unwrap();
        store.set(&b, &SecretBytes::new(Vec::new())).unwrap();
        assert_eq!(store.get(&a).unwrap().unwrap().expose(), [0, 255, 1]);
        assert!(store.get(&b).unwrap().unwrap().expose().is_empty());

        store.set(&a, &SecretBytes::new(vec![2])).unwrap();
        assert_eq!(store.get(&a).unwrap().unwrap().expose(), [2]);

        store.delete(&a).unwrap();
        store.delete(&a).unwrap();
        assert!(store.get(&a).unwrap().is_none());
        assert!(store.get(&b).unwrap().is_some());
        assert_eq!(store.persistence(), Persistence::SessionOnly);
    }

    #[test]
    fn a_new_session_starts_empty() {
        let a = reference("a");
        SessionOnlySecrets::new()
            .set(&a, &SecretBytes::new(vec![1]))
            .unwrap();
        assert!(SessionOnlySecrets::new().get(&a).unwrap().is_none());
    }

    #[test]
    fn debug_shows_neither_references_nor_secrets() {
        let store = SessionOnlySecrets::new();
        store
            .set(
                &reference("ref-canary"),
                &SecretBytes::from("canary".to_owned()),
            )
            .unwrap();
        assert!(!format!("{store:?}").contains("canary"));
    }

    #[test]
    fn works_from_many_threads_and_after_a_panic() {
        let store = Arc::new(SessionOnlySecrets::new());
        let poisoner = Arc::clone(&store);
        let result = std::thread::spawn(move || {
            let _guard = poisoner.secrets.lock().unwrap();
            panic!("poison the lock on purpose");
        })
        .join();
        assert!(result.is_err());

        std::thread::scope(|scope| {
            for n in 0..8u8 {
                let store = &store;
                scope.spawn(move || {
                    store.set(&reference(&format!("k{n}")), &SecretBytes::new(vec![n]))
                });
            }
        });
        for n in 0..8u8 {
            assert_eq!(
                store
                    .get(&reference(&format!("k{n}")))
                    .unwrap()
                    .unwrap()
                    .expose(),
                [n]
            );
        }
    }
}
