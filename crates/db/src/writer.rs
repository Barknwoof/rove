//! The only thread that changes the database.
//!
//! Jobs that wait in the queue together share one transaction, because a commit costs far more than
//! a statement. Each job has its own savepoint, so one failure does not undo its neighbours. A
//! caller hears back only after the commit.

use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use rusqlite::{Connection, ffi};

use crate::error::DbError;

/// A batch ends at whichever limit comes first, so that callers do not wait too long.
const BATCH_JOBS: usize = 256;
const BATCH_TIME: Duration = Duration::from_millis(100);

/// Proof of running on the writer thread inside a transaction. Functions that change data ask for
/// it, so they cannot be handed a reader by mistake.
pub struct WriteTx<'a>(&'a Connection);

impl Deref for WriteTx<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.0
    }
}

/// The result of a queued write.
#[must_use = "a failed write is only reported here"]
pub struct Pending<T> {
    reply: Receiver<Result<T, DbError>>,
    writer: ThreadId,
}

impl<T> Pending<T> {
    /// Blocks until the write is committed or has failed.
    pub fn wait(self) -> Result<T, DbError> {
        if thread::current().id() == self.writer {
            return Err(DbError::NestedWrite);
        }
        self.reply.recv().unwrap_or(Err(DbError::Closed))
    }
}

/// A job whose types are hidden from the writer thread.
trait Job: Send {
    /// Runs the closure and keeps its result. Returns whether its changes should stay.
    fn run(&mut self, conn: &Connection) -> bool;
    /// Answers the caller. `lost` says why the shared transaction did not commit.
    fn finish(self: Box<Self>, lost: Option<ffi::Error>);
}

struct Task<T, F> {
    work: Option<F>,
    /// `None` until the job has run.
    result: Option<Result<T, DbError>>,
    reply: Sender<Result<T, DbError>>,
}

impl<T, F> Job for Task<T, F>
where
    T: Send,
    F: FnOnce(&WriteTx<'_>) -> Result<T, DbError> + Send,
{
    fn run(&mut self, conn: &Connection) -> bool {
        if let Some(work) = self.work.take() {
            // The savepoint is rolled back after a panic, so no half-done change is seen.
            let result = catch_unwind(AssertUnwindSafe(|| work(&WriteTx(conn))));
            self.result = Some(result.unwrap_or(Err(DbError::JobPanicked)));
        }
        matches!(self.result, Some(Ok(_)))
    }

    fn finish(self: Box<Self>, lost: Option<ffi::Error>) {
        let result = match (self.result, lost) {
            (Some(Ok(_)) | None, Some(reason)) => Err(DbError::BatchLost(reason)),
            (Some(result), _) => result,
            (None, None) => Err(DbError::Closed),
        };
        // The caller may have stopped waiting.
        let _ = self.reply.send(result);
    }
}

pub(crate) struct Writer {
    /// `None` after closing. Dropping the sender is the stop signal.
    jobs: Mutex<Option<Sender<Box<dyn Job>>>>,
    thread: Mutex<Option<JoinHandle<Result<(), DbError>>>>,
    id: ThreadId,
}

impl Writer {
    pub(crate) fn start(conn: Connection) -> Result<Self, DbError> {
        let (jobs, queue) = channel();
        let thread = thread::Builder::new()
            .name("rove-db-writer".to_owned())
            .spawn(move || run_queue(conn, &queue))?;
        let id = thread.thread().id();
        Ok(Self {
            jobs: Mutex::new(Some(jobs)),
            thread: Mutex::new(Some(thread)),
            id,
        })
    }

    pub(crate) fn submit<T, F>(&self, work: F) -> Result<Pending<T>, DbError>
    where
        T: Send + 'static,
        F: FnOnce(&WriteTx<'_>) -> Result<T, DbError> + Send + 'static,
    {
        let (reply, answer) = channel();
        let task = Task {
            work: Some(work),
            result: None,
            reply,
        };
        self.jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .ok_or(DbError::Closed)?
            .send(Box::new(task))
            .map_err(|_| DbError::Closed)?;
        Ok(Pending {
            reply: answer,
            writer: self.id,
        })
    }

    /// Lets the queue run empty, then waits for the thread. Closing twice is fine.
    pub(crate) fn close(&self) -> Result<(), DbError> {
        drop(
            self.jobs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        if thread::current().id() == self.id {
            // A job dropped the last handle. The thread ends by itself after this batch.
            return Ok(());
        }
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match thread {
            Some(thread) => thread.join().unwrap_or(Err(DbError::JobPanicked)),
            None => Ok(()),
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Nobody is left to hear about a failed clean-up. Every job already answered its caller.
        let _ = self.close();
    }
}

fn run_queue(conn: Connection, queue: &Receiver<Box<dyn Job>>) -> Result<(), DbError> {
    // `recv` still hands out queued jobs after the sender is gone.
    while let Ok(first) = queue.recv() {
        run_batch(&conn, first, queue);
    }
    conn.execute_batch("PRAGMA optimize; PRAGMA wal_checkpoint(TRUNCATE);")?;
    conn.close().map_err(|(_, error)| error.into())
}

fn run_batch(conn: &Connection, first: Box<dyn Job>, queue: &Receiver<Box<dyn Job>>) {
    if let Err(error) = conn.execute_batch("BEGIN IMMEDIATE") {
        // Give the job the reason. The next one tries again.
        return first.finish(Some(reason(&error)));
    }
    let started = Instant::now();
    let mut done = Vec::new();
    let mut next = Some(first);
    let mut lost = None;
    while let Some(mut job) = next.take() {
        let result = run_in_savepoint(conn, job.as_mut());
        done.push(job);
        // Some faults, such as a full disk, make SQLite drop the whole transaction.
        if let Err(error) = result {
            lost = Some(reason(&error));
            break;
        }
        if conn.is_autocommit() {
            lost = Some(ffi::Error::new(ffi::SQLITE_ABORT_ROLLBACK));
            break;
        }
        if done.len() < BATCH_JOBS && started.elapsed() < BATCH_TIME {
            next = queue.try_recv().ok();
        }
    }
    if lost.is_none() {
        lost = conn
            .execute_batch("COMMIT")
            .err()
            .map(|error| reason(&error));
    }
    if lost.is_some() && !conn.is_autocommit() {
        // If even this fails, the next BEGIN fails too and reports it.
        let _ = conn.execute_batch("ROLLBACK");
    }
    for job in done {
        job.finish(lost);
    }
}

fn run_in_savepoint(conn: &Connection, job: &mut dyn Job) -> Result<(), rusqlite::Error> {
    conn.execute_batch("SAVEPOINT job")?;
    let keep = job.run(conn);
    if conn.is_autocommit() {
        return Ok(());
    }
    conn.execute_batch(if keep {
        "RELEASE job"
    } else {
        "ROLLBACK TO job; RELEASE job"
    })
}

fn reason(error: &rusqlite::Error) -> ffi::Error {
    error
        .sqlite_error()
        .copied()
        .unwrap_or_else(|| ffi::Error::new(ffi::SQLITE_ERROR))
}
