use std::error::Error;
use std::io;
use std::time::Duration;

use reqwest::StatusCode;
use rove_types::{ErrorKind, Redacted};

/// Why a request failed. Holds no host, query, header or body text, so it is safe to log.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{kind} ({detail})")]
pub struct NetError {
    pub kind: ErrorKind,
    /// The pause the server asked for, at most one day.
    pub retry_after: Option<Duration>,
    /// The HTTP status, if the server answered.
    pub status: Option<u16>,
    pub detail: Redacted,
    /// True if there was no connection, so that the server cannot have got the request.
    pub unsent: bool,
}

impl NetError {
    /// `detail` is always text from this crate, never from the server or a library.
    pub(crate) fn new(kind: ErrorKind, detail: &'static str) -> Self {
        Self {
            kind,
            retry_after: None,
            status: None,
            detail: Redacted::text(detail),
            unsent: false,
        }
    }

    pub(crate) fn from_status(status: StatusCode, retry_after: Option<Duration>) -> Self {
        Self {
            kind: kind_of_status(status),
            retry_after,
            status: Some(status.as_u16()),
            detail: Redacted::text(&format!("status {}", status.as_u16())),
            unsent: false,
        }
    }

    /// Drops the library's own message, because it names the host.
    pub(crate) fn from_reqwest(error: &reqwest::Error) -> Self {
        let unsent = error.is_connect();
        let mut found = Cause::Unknown;
        let mut next: Option<&(dyn Error + 'static)> = error.source();
        while let Some(cause) = next {
            found = found.or(cause_of(cause));
            next = cause.source();
        }
        let error = match found {
            Cause::Tls => Self::new(ErrorKind::Tls, "TLS handshake or certificate"),
            Cause::Malformed => Self::new(ErrorKind::BadResponse, "malformed HTTP answer"),
            Cause::Timeout => Self::new(ErrorKind::Timeout, "network timeout"),
            _ if error.is_timeout() && error.is_connect() => {
                Self::new(ErrorKind::Timeout, "connect timeout")
            }
            _ if error.is_timeout() => Self::new(ErrorKind::Timeout, "network timeout"),
            _ if error.is_builder() => Self::new(ErrorKind::Unsupported, "invalid request"),
            _ if error.is_connect() => Self::new(ErrorKind::Offline, "connect failed"),
            _ => Self::new(ErrorKind::Offline, "connection lost"),
        };
        Self { unsent, ..error }
    }
}

fn kind_of_status(status: StatusCode) -> ErrorKind {
    match status.as_u16() {
        401 => ErrorKind::AuthRejected,
        403 => ErrorKind::NotPermitted,
        404 | 410 => ErrorKind::NotFound,
        408 | 504 => ErrorKind::Timeout,
        405 | 501 | 505 => ErrorKind::Unsupported,
        429 => ErrorKind::RateLimited,
        500..=599 => ErrorKind::ServerFault,
        _ => ErrorKind::BadResponse,
    }
}

#[derive(Clone, Copy)]
enum Cause {
    Unknown,
    Tls,
    Malformed,
    Timeout,
}

impl Cause {
    fn or(self, other: Self) -> Self {
        match self {
            Self::Unknown => other,
            known => known,
        }
    }
}

fn cause_of(error: &(dyn Error + 'static)) -> Cause {
    if error.is::<rustls::Error>() {
        return Cause::Tls;
    }
    if let Some(error) = error.downcast_ref::<hyper::Error>() {
        return if error.is_parse() {
            Cause::Malformed
        } else {
            Cause::Unknown
        };
    }
    let Some(error) = error.downcast_ref::<io::Error>() else {
        return Cause::Unknown;
    };
    // `source` of an I/O error skips the error it wraps, so look inside.
    if let Some(inner) = error.get_ref() {
        let cause = cause_of(inner);
        if !matches!(cause, Cause::Unknown) {
            return cause;
        }
    }
    match error.kind() {
        io::ErrorKind::TimedOut => Cause::Timeout,
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => Cause::Malformed,
        _ => Cause::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_status_has_a_kind() {
        let kind = |code| kind_of_status(StatusCode::from_u16(code).unwrap());
        assert_eq!(kind(401), ErrorKind::AuthRejected);
        assert_eq!(kind(403), ErrorKind::NotPermitted);
        assert_eq!(kind(404), ErrorKind::NotFound);
        assert_eq!(kind(408), ErrorKind::Timeout);
        assert_eq!(kind(405), ErrorKind::Unsupported);
        assert_eq!(kind(416), ErrorKind::BadResponse);
        assert_eq!(kind(429), ErrorKind::RateLimited);
        assert_eq!(kind(500), ErrorKind::ServerFault);
        assert_eq!(kind(503), ErrorKind::ServerFault);
        assert_eq!(kind(504), ErrorKind::Timeout);
    }
}
