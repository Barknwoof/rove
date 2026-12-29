//! Spaces requests to a service that allows only so many per second.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Time as the limiter sees it, so that tests need not wait.
pub trait Clock: Send + Sync {
    /// Time since any fixed point. Never goes back.
    fn now(&self) -> Duration;
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

#[derive(Clone, Copy, Debug)]
pub struct SystemClock(Instant);

impl Default for SystemClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(duration))
    }
}

/// Lets one request start per interval, in the order they asked. No bursts.
///
/// Make one per service and share it between clients: MusicBrainz allows one request per second.
pub struct RateLimiter {
    interval: Duration,
    clock: Arc<dyn Clock>,
    /// Held while waiting, so that callers queue up and a dropped caller uses no turn.
    turn: tokio::sync::Mutex<()>,
    times: Mutex<Times>,
}

#[derive(Default)]
struct Times {
    next: Duration,
    paused_until: Duration,
}

impl RateLimiter {
    pub fn new(interval: Duration) -> Self {
        Self::with_clock(interval, Arc::new(SystemClock::default()))
    }

    pub fn with_clock(interval: Duration, clock: Arc<dyn Clock>) -> Self {
        Self {
            interval,
            clock,
            turn: tokio::sync::Mutex::default(),
            times: Mutex::default(),
        }
    }

    /// Waits for this caller's turn.
    pub async fn acquire(&self) {
        // Cannot fail: no pause is longer than the longest duration.
        let _ = self.acquire_within(Duration::MAX).await;
    }

    /// Like `acquire`, but gives up with the time left when the service asked for a pause longer
    /// than `max_pause`.
    pub(crate) async fn acquire_within(&self, max_pause: Duration) -> Result<(), Duration> {
        let _turn = self.turn.lock().await;
        loop {
            let now = self.clock.now();
            let wait = {
                let mut times = self.times();
                let pause = times.paused_until.saturating_sub(now);
                if pause > max_pause {
                    return Err(pause);
                }
                let wait = times.next.max(times.paused_until).saturating_sub(now);
                if wait.is_zero() {
                    times.next = now.saturating_add(self.interval);
                    return Ok(());
                }
                wait
            };
            self.clock.sleep(wait).await;
        }
    }

    /// Stops all requests for a while, because the service asked for it.
    pub fn pause_for(&self, duration: Duration) {
        let until = self.clock.now().saturating_add(duration);
        let mut times = self.times();
        times.paused_until = times.paused_until.max(until);
    }

    fn times(&self) -> MutexGuard<'_, Times> {
        self.times.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for RateLimiter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RateLimiter")
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;

    /// Sleeping moves the time forward at once.
    #[derive(Default)]
    struct FakeClock(Mutex<Duration>);

    impl Clock for FakeClock {
        fn now(&self) -> Duration {
            *self.0.lock().unwrap()
        }

        fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(async move {
                tokio::task::yield_now().await;
                *self.0.lock().unwrap() += duration;
            })
        }
    }

    const SECOND: Duration = Duration::from_secs(1);

    fn limiter() -> (Arc<FakeClock>, Arc<RateLimiter>) {
        let clock = Arc::new(FakeClock::default());
        let limiter = Arc::new(RateLimiter::with_clock(SECOND, clock.clone()));
        (clock, limiter)
    }

    #[tokio::test]
    async fn starts_are_one_interval_apart() {
        let (clock, limiter) = limiter();
        let tasks: Vec<_> = (0..5)
            .map(|_| {
                let (clock, limiter) = (clock.clone(), limiter.clone());
                tokio::spawn(async move {
                    limiter.acquire().await;
                    clock.now().as_secs()
                })
            })
            .collect();
        let mut starts = Vec::new();
        for task in tasks {
            starts.push(task.await.unwrap());
        }
        starts.sort_unstable();
        assert_eq!(starts, [0, 1, 2, 3, 4]);
    }

    #[tokio::test]
    async fn idle_time_is_not_saved_up() {
        let (clock, limiter) = limiter();
        limiter.acquire().await;
        *clock.0.lock().unwrap() += SECOND * 10;
        limiter.acquire().await;
        assert_eq!(clock.now(), SECOND * 10);
        limiter.acquire().await;
        assert_eq!(clock.now(), SECOND * 11);
    }

    #[tokio::test]
    async fn a_dropped_caller_uses_no_turn() {
        let (clock, limiter) = limiter();
        limiter.acquire().await;
        for _ in 0..3 {
            let waiting = limiter.acquire();
            assert!(waiting.now_or_never().is_none());
        }
        limiter.acquire().await;
        assert_eq!(clock.now(), SECOND);
    }

    #[tokio::test]
    async fn a_pause_holds_everyone() {
        let (clock, limiter) = limiter();
        limiter.pause_for(SECOND * 7);
        assert_eq!(limiter.acquire_within(SECOND * 3).await, Err(SECOND * 7));
        limiter.acquire().await;
        assert_eq!(clock.now(), SECOND * 7);
    }
}
