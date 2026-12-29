//! Long operations and how a client stops them (TD-024).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rove_types::RoveError;
use tokio::sync::watch;

use crate::events::{Event, Events, OperationOutcome};
use crate::gate::Pass;
use crate::lock;

/// Names one operation of this session. The client asks for it first, so that it can cancel before
/// the operation has answered, or even begun.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpId(pub u64);

/// Tells the work whether it was cancelled. Async work is simply dropped and needs this only to
/// stop a blocking part.
#[derive(Clone)]
pub struct Cancellation(watch::Receiver<bool>);

impl Cancellation {
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    pub async fn cancelled(&mut self) {
        if self.0.wait_for(|cancelled| *cancelled).await.is_err() {
            // The operation is over, so nobody can cancel it any more.
            std::future::pending::<()>().await;
        }
    }
}

struct Entry {
    cancel: watch::Sender<bool>,
    started: bool,
}

#[derive(Default)]
pub(crate) struct Operations {
    last: AtomicU64,
    known: Mutex<HashMap<OpId, Entry>>,
}

impl Operations {
    pub(crate) fn create(&self) -> OpId {
        let op = OpId(self.last.fetch_add(1, Ordering::Relaxed) + 1);
        let entry = Entry {
            cancel: watch::Sender::new(false),
            started: false,
        };
        lock(&self.known).insert(op, entry);
        op
    }

    /// Each id is good for one operation.
    pub(crate) fn begin(&self, op: OpId) -> Result<Cancellation, RoveError> {
        match lock(&self.known).get_mut(&op) {
            Some(entry) if !entry.started => {
                entry.started = true;
                Ok(Cancellation(entry.cancel.subscribe()))
            }
            _ => Err(RoveError::InvalidInput {
                what: "operation id",
            }),
        }
    }

    pub(crate) fn cancel(&self, op: OpId) -> bool {
        lock(&self.known)
            .get(&op)
            .map(|entry| entry.cancel.send_replace(true))
            .is_some()
    }

    pub(crate) fn cancel_all(&self) {
        for entry in lock(&self.known).values() {
            entry.cancel.send_replace(true);
        }
    }
}

/// Ends an operation however its task ends, also by a panic.
pub(crate) struct Running {
    pub(crate) op: OpId,
    pub(crate) outcome: OperationOutcome,
    pub(crate) operations: Arc<Operations>,
    pub(crate) events: Arc<Events>,
    pub(crate) _pass: Pass,
}

impl Drop for Running {
    fn drop(&mut self) {
        lock(&self.operations.known).remove(&self.op);
        self.events.send(Event::OperationFinished {
            op: self.op,
            outcome: self.outcome,
        });
    }
}
