//! Lets callers that want the same thing at the same time share one request.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared, WeakShared};

use crate::body::Response;
use crate::error::NetError;

type Answer = Result<Response, NetError>;
type Flight = BoxFuture<'static, Answer>;

/// Requests in progress. Only weak links, so a request ends when its last caller gives up.
#[derive(Clone, Default)]
pub(crate) struct InFlight(Arc<Mutex<HashMap<[u8; 32], WeakShared<Flight>>>>);

impl InFlight {
    /// Joins the running request with this identity, or starts `fetch`.
    pub(crate) fn join(
        &self,
        identity: [u8; 32],
        fetch: impl Future<Output = Answer> + Send + 'static,
    ) -> Shared<Flight> {
        let mut flights = self.lock();
        if let Some(running) = flights.get(&identity).and_then(WeakShared::upgrade) {
            return running;
        }
        // Left behind by callers that gave up.
        flights.retain(|_, flight| flight.upgrade().is_some());
        let this = self.clone();
        let flight = async move {
            let answer = fetch.await;
            // A finished request is not a cache: the next caller must ask again. No other flight
            // can hold this identity while this one is running.
            this.lock().remove(&identity);
            answer
        }
        .boxed()
        .shared();
        if let Some(weak) = flight.downgrade() {
            flights.insert(identity, weak);
        }
        flight
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<[u8; 32], WeakShared<Flight>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
