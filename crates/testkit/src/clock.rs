//! Time that moves only when a test says so.

use std::future::{Future, poll_fn};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rove_platform::Clock;

/// 2024-01-01 00:00 UTC, where every virtual clock starts.
const START: Duration = Duration::from_secs(1_704_067_200);

#[derive(Default)]
struct State {
    elapsed: Duration,
    /// How far the wall clock was set forward or back, in milliseconds.
    shift_ms: i64,
    sleepers: Vec<(Duration, Waker)>,
}

/// A clock and a timer. Clones share the same time.
#[derive(Clone, Default)]
pub struct VirtualClock(Arc<Mutex<State>>);

impl VirtualClock {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves both clocks on and wakes every sleeper whose time has come.
    pub fn advance(&self, by: Duration) {
        let due = {
            let mut state = self.state();
            state.elapsed += by;
            let now = state.elapsed;
            let (due, waiting) = std::mem::take(&mut state.sleepers)
                .into_iter()
                .partition(|(at, _)| *at <= now);
            state.sleepers = waiting;
            due
        };
        // Outside the lock, because a waker may run code that asks the clock.
        let due: Vec<(Duration, Waker)> = due;
        for (_, waker) in due {
            waker.wake();
        }
    }

    /// Changes the wall clock only, as when the user or the network corrects it.
    pub fn shift_wall_clock(&self, by_ms: i64) {
        self.state().shift_ms += by_ms;
    }

    /// Ends when `time` has passed on this clock. It starts to count at the call.
    pub fn sleep(&self, time: Duration) -> impl Future<Output = ()> + Send + use<> {
        let clock = self.clone();
        let until = self.state().elapsed.saturating_add(time);
        poll_fn(move |context| {
            let mut state = clock.state();
            if state.elapsed >= until {
                return Poll::Ready(());
            }
            state.sleepers.push((until, context.waker().clone()));
            Poll::Pending
        })
    }

    /// Wall clock time as Unix milliseconds, the form used in records.
    pub fn now_ms(&self) -> i64 {
        let state = self.state();
        i64::try_from((START + state.elapsed).as_millis())
            .unwrap_or(i64::MAX)
            .saturating_add(state.shift_ms)
    }
}

impl Clock for VirtualClock {
    fn now(&self) -> SystemTime {
        let ms = u64::try_from(self.now_ms()).unwrap_or(0);
        UNIX_EPOCH + Duration::from_millis(ms)
    }

    fn monotonic(&self) -> Duration {
        self.state().elapsed
    }
}
