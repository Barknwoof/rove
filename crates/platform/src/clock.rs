use std::time::{Duration, SystemTime};

/// Source of time, so that tests can control it.
pub trait Clock: Send + Sync {
    /// Wall clock time. It can jump in either direction when the user or the network corrects it, so use it for
    /// timestamps and never to measure a duration.
    fn now(&self) -> SystemTime;

    /// Time since a fixed but unspecified moment. It never goes backwards. Only the difference between two values from
    /// the same clock has a meaning, and whether time asleep counts depends on the platform.
    fn monotonic(&self) -> Duration;
}
