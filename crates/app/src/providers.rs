//! The providers of the configured sources. Only this crate constructs providers.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use rove_provider::Provider;
use rove_types::{RoveError, SourceId};

use crate::lock;

#[derive(Default)]
pub struct ProviderRegistry {
    providers: Mutex<HashMap<SourceId, Arc<dyn Provider>>>,
}

impl ProviderRegistry {
    /// Fails if the source already has a provider. Remove that one first to replace it.
    pub fn add(&self, provider: Arc<dyn Provider>) -> Result<(), RoveError> {
        let source = provider.descriptor().source.clone();
        let mut providers = lock(&self.providers);
        if providers.contains_key(&source) {
            return Err(RoveError::InvalidInput {
                what: "provider, because the source already has one",
            });
        }
        providers.insert(source, provider);
        Ok(())
    }

    /// Work that already holds the provider goes on.
    pub fn remove(&self, source: &SourceId) -> Option<Arc<dyn Provider>> {
        lock(&self.providers).remove(source)
    }

    pub fn get(&self, source: &SourceId) -> Option<Arc<dyn Provider>> {
        lock(&self.providers).get(source).cloned()
    }

    pub(crate) fn clear(&self) {
        // Taken out first: dropping a provider may run code that asks the registry.
        let old = std::mem::take(&mut *lock(&self.providers));
        drop(old);
    }
}
