use std::sync::Arc;
use std::time::Duration;

use crate::limiter::RateLimiter;
use crate::tls::Fingerprint;

/// How a client talks to its source. Start from [`ClientConfig::new`] and change fields.
#[derive(Clone, Debug)]
pub struct ClientConfig {
    /// Stands for the host in logs. Use the source id, never the host name.
    pub alias: String,
    pub user_agent: String,
    pub timeouts: Timeouts,
    pub retry: RetryPolicy,
    /// Requests in progress at one host, including bodies that are still being read. At least 1.
    pub max_connections_per_host: usize,
    /// Largest answer that `send` accepts, unless the request sets its own limit.
    pub max_body_bytes: u64,
    pub max_redirects: usize,
    /// When set, only the server certificate with this fingerprint is trusted, and nothing else.
    pub pin: Option<Fingerprint>,
    /// Share one limiter between all clients of a service.
    pub limiter: Option<Arc<RateLimiter>>,
    /// Follow `HTTP_PROXY`, `HTTPS_PROXY` and `NO_PROXY`.
    pub use_env_proxy: bool,
}

impl ClientConfig {
    pub fn new(alias: impl Into<String>) -> Self {
        Self {
            alias: alias.into(),
            user_agent: concat!("Rove/", env!("CARGO_PKG_VERSION")).to_owned(),
            timeouts: Timeouts::default(),
            retry: RetryPolicy::default(),
            max_connections_per_host: 4,
            max_body_bytes: 16 * 1024 * 1024,
            max_redirects: 5,
            pin: None,
            limiter: None,
            use_env_proxy: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeouts {
    /// Name lookup, TCP and TLS together.
    pub connect: Duration,
    /// Longest silence while waiting for the answer or for its next piece.
    pub read_idle: Duration,
    /// For `send`, everything up to the last byte, with retries and the wait for a free connection.
    /// For `open`, the same up to the headers, because a song may be read for hours.
    /// The wait for the rate limiter does not count.
    pub total: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            read_idle: Duration::from_secs(30),
            total: Duration::from_secs(60),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Retries after the first attempt. 0 turns them off.
    pub max_retries: u32,
    /// Wait before the first retry. It doubles each time; half of each wait is random.
    pub base_delay: Duration,
    pub max_delay: Duration,
    /// If the server asks for a longer pause than this, the error is returned at once with
    /// `retry_after` set, so that the caller can plan the next try.
    pub max_retry_after: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(10),
            max_retry_after: Duration::from_secs(20),
        }
    }
}
