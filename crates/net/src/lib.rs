//! HTTP for every remote source: limits, retries, redirects and TLS trust in one place.
//!
//! Build one [`HttpClient`] per source. [`HttpClient::send`] returns a whole answer of limited size,
//! [`HttpClient::open`] returns a [`Body`] to read piece by piece. Dropping either future, or the
//! body, cancels the request.
//!
//! This crate is the only place that logs requests. It logs the method, the alias of the client,
//! the path and the status. See docs/ARCHITECTURE.md section 11.

mod body;
mod client;
mod config;
mod dedupe;
mod error;
mod limiter;
mod redirect;
mod request;
mod retry;
mod tls;

pub use body::{Body, Response};
pub use client::HttpClient;
pub use config::{ClientConfig, RetryPolicy, Timeouts};
pub use error::NetError;
pub use limiter::{Clock, RateLimiter, SystemClock};
pub use request::Request;
pub use tls::{Fingerprint, InvalidFingerprint, presented_fingerprint};

/// The start-up call that Android needs before the first HTTPS request, because certificates are
/// checked by the system through JNI. Without it, that first request panics.
#[cfg(target_os = "android")]
pub use rustls_platform_verifier::android as android_verifier;
