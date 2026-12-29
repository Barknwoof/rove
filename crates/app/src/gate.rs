//! Counts the calls in progress, so that closing can let them finish.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use rove_types::RoveError;

use crate::{closed, lock};

#[derive(Default)]
struct State {
    closed: bool,
    running: usize,
}

#[derive(Default)]
pub(crate) struct Gate {
    state: Mutex<State>,
    left: Condvar,
}

impl Gate {
    /// Lets one call in, unless the session is closing.
    pub(crate) fn enter(self: &Arc<Self>) -> Result<Pass, RoveError> {
        let mut state = lock(&self.state);
        if state.closed {
            return Err(closed());
        }
        state.running += 1;
        Ok(Pass(Arc::clone(self)))
    }

    /// Refuses new calls from now on.
    pub(crate) fn close(&self) {
        lock(&self.state).closed = true;
    }

    /// Waits until every call has left, and says how many are still running after `limit`.
    pub(crate) fn wait_empty(&self, limit: Duration) -> usize {
        let (state, _) = self
            .left
            .wait_timeout_while(lock(&self.state), limit, |state| state.running > 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.running
    }
}

/// One call in progress. Dropping it means the call is over.
pub(crate) struct Pass(Arc<Gate>);

impl Drop for Pass {
    fn drop(&mut self) {
        lock(&self.0.state).running -= 1;
        self.0.left.notify_all();
    }
}
