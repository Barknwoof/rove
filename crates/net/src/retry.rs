use std::time::{Duration, SystemTime};

use ring::rand::{SecureRandom, SystemRandom};
use rove_types::ErrorKind;
use tokio::time::Instant;

use crate::config::RetryPolicy;
use crate::error::NetError;

/// Longer waits are cut to this, so that adding them to a clock cannot overflow.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The end of the time allowed for one call.
pub(crate) struct Deadline(Instant);

impl Deadline {
    pub(crate) fn after(allowed: Duration) -> Self {
        Self(instant_after(allowed))
    }

    pub(crate) fn at(&self) -> Instant {
        self.0
    }

    /// Gives back time that was spent waiting for the rate limiter.
    pub(crate) fn extend(&mut self, waited: Duration) {
        self.0 += waited;
    }
}

pub(crate) fn instant_after(duration: Duration) -> Instant {
    Instant::now() + duration.min(DAY * 365)
}

/// Counts the attempts of one call.
pub(crate) struct Retry {
    policy: RetryPolicy,
    allowed: bool,
    done: u32,
}

impl Retry {
    pub(crate) fn new(policy: RetryPolicy, idempotent: bool) -> Self {
        Self {
            policy,
            allowed: idempotent,
            done: 0,
        }
    }

    /// Waits until the next attempt is due, or hands the error back if there is none.
    pub(crate) async fn pause(
        &mut self,
        error: NetError,
        deadline: &Deadline,
    ) -> Result<(), NetError> {
        if !self.allowed || !error.kind.is_retryable() || self.done >= self.policy.max_retries {
            return Err(error);
        }
        let mut wait = jittered(self.policy, self.done, random_fraction());
        if let Some(asked) = error.retry_after {
            if asked > self.policy.max_retry_after {
                return Err(error);
            }
            wait = wait.max(asked);
        }
        let due = instant_after(wait);
        // The real cause says more than a timeout that is certain to follow.
        if due >= deadline.at() {
            return Err(error);
        }
        self.done += 1;
        tokio::time::sleep_until(due).await;
        Ok(())
    }
}

/// Doubles the wait each time. Half of it is random, so that clients do not return in step.
fn jittered(policy: RetryPolicy, done: u32, fraction: f64) -> Duration {
    let factor = 1u32.checked_shl(done).unwrap_or(u32::MAX);
    let full = policy
        .base_delay
        .saturating_mul(factor)
        .min(policy.max_delay)
        .min(DAY);
    full / 2 + (full / 2).mul_f64(fraction)
}

fn random_fraction() -> f64 {
    let mut bytes = [0u8; 4];
    match SystemRandom::new().fill(&mut bytes) {
        Ok(()) => f64::from(u32::from_le_bytes(bytes)) / f64::from(u32::MAX),
        // Without randomness, wait the full time.
        Err(_) => 1.0,
    }
}

/// Reads `Retry-After`, which holds seconds or a date.
pub(crate) fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    let wait = if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse().map_or(DAY, Duration::from_secs)
    } else {
        let date = httpdate::parse_http_date(value).ok()?;
        date.duration_since(now).unwrap_or_default()
    };
    Some(wait.min(DAY))
}

/// Turns a wait that ran out into an error.
pub(crate) fn timed_out(_: tokio::time::error::Elapsed) -> NetError {
    NetError::new(ErrorKind::Timeout, "time limit reached")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_up_to_the_limit() {
        let policy = RetryPolicy::default();
        let millis = |done, fraction| jittered(policy, done, fraction).as_millis();
        assert_eq!((millis(0, 0.0), millis(0, 1.0)), (250, 500));
        assert_eq!((millis(1, 0.0), millis(1, 1.0)), (500, 1000));
        assert_eq!((millis(9, 0.0), millis(9, 1.0)), (5000, 10_000));
        assert_eq!(millis(200, 1.0), 10_000);
        assert!((0.0..=1.0).contains(&random_fraction()));
    }

    #[test]
    fn retry_after_takes_seconds_or_a_date() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(784_111_777);
        let parse = |text| parse_retry_after(text, now);
        assert_eq!(parse("120"), Some(Duration::from_secs(120)));
        assert_eq!(
            parse("Sun, 06 Nov 1994 08:49:47 GMT"),
            Some(Duration::from_secs(10))
        );
        assert_eq!(parse("Sun, 06 Nov 1994 08:00:00 GMT"), Some(Duration::ZERO));
        assert_eq!(parse("99999999999999999999999"), Some(DAY));
        assert_eq!(parse("soon"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("-5"), None);
    }
}
