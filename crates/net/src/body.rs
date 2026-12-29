use std::fmt;
use std::time::Duration;

use bytes::{Buf, Bytes};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_ENCODING, CONTENT_RANGE, CONTENT_TYPE, ETAG, HeaderMap};
use rove_types::ErrorKind;
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::{Instant, timeout_at};

use crate::error::NetError;
use crate::request::Request;
use crate::retry::{instant_after, timed_out};

/// A whole answer. `Debug` shows neither headers nor body.
#[derive(Clone)]
pub struct Response {
    head: Head,
    body: Bytes,
}

impl Response {
    pub fn status(&self) -> u16 {
        self.head.status.as_u16()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.header(name)
    }

    pub fn content_type(&self) -> Option<&str> {
        self.head.header(CONTENT_TYPE.as_str())
    }

    /// See [`Body::left_origin`].
    pub fn left_origin(&self) -> bool {
        self.head.left_origin
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    pub fn into_body(self) -> Bytes {
        self.body
    }
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.head.status.as_u16())
            .field("bytes", &self.body.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct Head {
    status: StatusCode,
    headers: HeaderMap,
    left_origin: bool,
}

impl Head {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
}

/// An answer that is read piece by piece.
///
/// At most one network read is held in memory (hyper stops at about 400 KiB), and nothing more is
/// taken from the server until the caller has read it. Reading is not retried: after an error, open
/// a new request with [`Request::range`] from [`Self::position`] and [`Request::if_range`] with
/// [`Self::etag`].
pub struct Body {
    head: Head,
    /// Gone once the body ended or failed, which frees the connection.
    source: Option<(reqwest::Response, OwnedSemaphorePermit)>,
    failure: Option<NetError>,
    pending: Bytes,
    start: u64,
    /// Bytes handed to the caller.
    delivered: u64,
    /// Bytes taken from the network.
    received: u64,
    expected: Option<u64>,
    total: Option<u64>,
    limit: Option<u64>,
    idle: Duration,
    /// Set for `send`, where the time limit covers the body.
    deadline: Option<Instant>,
}

impl Body {
    /// Checks the headers of a successful answer.
    pub(crate) fn new(
        response: reqwest::Response,
        permit: OwnedSemaphorePermit,
        request: &Request,
        limits: Limits,
        left_origin: bool,
    ) -> Result<Self, NetError> {
        let bad = |why| {
            let mut error = NetError::new(ErrorKind::BadResponse, why);
            error.status = Some(response.status().as_u16());
            error
        };
        let head = Head {
            status: response.status(),
            headers: response.headers().clone(),
            left_origin,
        };
        // We never ask for compression, so the caller could not read this.
        if let Some(coding) = head.headers.get(CONTENT_ENCODING)
            && !coding.is_empty()
            && !coding.as_bytes().eq_ignore_ascii_case(b"identity")
        {
            return Err(bad("compressed answer that was not asked for"));
        }
        let length = response.content_length();
        let (start, expected, total) = if head.status == StatusCode::PARTIAL_CONTENT {
            let part = head
                .header(CONTENT_RANGE.as_str())
                .and_then(Part::parse)
                .ok_or_else(|| bad("partial answer without a valid range"))?;
            let fits = request.asked_range().is_some_and(|(start, last)| {
                part.start == start && last.is_none_or(|last| part.last <= last)
            });
            if !fits || length.is_some_and(|length| length != part.length) {
                return Err(bad("partial answer that does not match the request"));
            }
            (part.start, Some(part.length), part.total)
        } else {
            (0, length, length)
        };
        if let (Some(expected), Some(limit)) = (expected, limits.bytes)
            && expected > limit
        {
            return Err(bad("answer larger than allowed"));
        }
        Ok(Self {
            head,
            source: Some((response, permit)),
            failure: None,
            pending: Bytes::new(),
            start,
            delivered: 0,
            received: 0,
            expected,
            total,
            limit: limits.bytes,
            idle: limits.idle,
            deadline: limits.deadline,
        })
    }

    pub fn status(&self) -> u16 {
        self.head.status.as_u16()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.header(name)
    }

    pub fn content_type(&self) -> Option<&str> {
        self.head.header(CONTENT_TYPE.as_str())
    }

    pub fn etag(&self) -> Option<&str> {
        self.head.header(ETAG.as_str())
    }

    /// Where in the file this body begins. 0 if the server ignored the range.
    pub fn start(&self) -> u64 {
        self.start
    }

    /// Where in the file the next `read` continues.
    pub fn position(&self) -> u64 {
        self.start.saturating_add(self.delivered)
    }

    /// Size of the whole file, if the server told.
    pub fn total_bytes(&self) -> Option<u64> {
        self.total
    }

    /// Whether the server honoured the range.
    pub fn is_partial(&self) -> bool {
        self.head.status == StatusCode::PARTIAL_CONTENT
    }

    /// Whether a redirect led to another origin, so that credentials were left out. If the answer is
    /// a refused sign-in, the source address is probably outdated, for example http for https.
    pub fn left_origin(&self) -> bool {
        self.head.left_origin
    }

    /// Fills the front of `buf` and returns how much. 0 means the end, or an empty `buf`.
    ///
    /// Dropping the future loses no data. Every read after an error returns that error again.
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize, NetError> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.pending.is_empty() {
            match self.next_chunk().await? {
                Some(chunk) => self.pending = chunk,
                None => return Ok(0),
            }
        }
        let count = buf.len().min(self.pending.len());
        self.pending.copy_to_slice(&mut buf[..count]);
        self.delivered += count as u64;
        Ok(count)
    }

    pub(crate) async fn collect(mut self) -> Result<Response, NetError> {
        // The length is only a claim, so it does not get much memory in advance.
        let hint = self.expected.unwrap_or(0).min(1024 * 1024) as usize;
        let mut body = Vec::with_capacity(hint);
        while let Some(chunk) = self.next_chunk().await? {
            body.extend_from_slice(&chunk);
        }
        Ok(Response {
            head: self.head,
            body: body.into(),
        })
    }

    async fn next_chunk(&mut self) -> Result<Option<Bytes>, NetError> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        let Some((response, _permit)) = &mut self.source else {
            return Ok(None);
        };
        let mut end = instant_after(self.idle);
        if let Some(deadline) = self.deadline {
            end = end.min(deadline);
        }
        let result = match timeout_at(end, response.chunk()).await {
            Err(elapsed) => Err(timed_out(elapsed)),
            Ok(Err(error)) => Err(NetError::from_reqwest(&error)),
            Ok(Ok(chunk)) => self.check(chunk),
        };
        match &result {
            Ok(Some(_)) => {}
            Ok(None) => self.source = None,
            Err(error) => {
                self.source = None;
                self.failure = Some(error.clone());
            }
        }
        result
    }

    fn check(&mut self, chunk: Option<Bytes>) -> Result<Option<Bytes>, NetError> {
        let Some(chunk) = chunk else {
            return match self.expected {
                Some(expected) if self.received < expected => {
                    Err(NetError::new(ErrorKind::Offline, "answer cut short"))
                }
                _ => Ok(None),
            };
        };
        self.received = self.received.saturating_add(chunk.len() as u64);
        if self
            .expected
            .is_some_and(|expected| self.received > expected)
        {
            return Err(NetError::new(
                ErrorKind::BadResponse,
                "answer longer than announced",
            ));
        }
        if self.limit.is_some_and(|limit| self.received > limit) {
            return Err(NetError::new(
                ErrorKind::BadResponse,
                "answer larger than allowed",
            ));
        }
        Ok(Some(chunk))
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Body")
            .field("status", &self.head.status.as_u16())
            .field("position", &self.position())
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}

pub(crate) struct Limits {
    pub(crate) bytes: Option<u64>,
    pub(crate) idle: Duration,
    pub(crate) deadline: Option<Instant>,
}

/// `Content-Range: bytes start-last/total`.
#[derive(Debug, PartialEq, Eq)]
struct Part {
    start: u64,
    last: u64,
    length: u64,
    total: Option<u64>,
}

impl Part {
    fn parse(value: &str) -> Option<Self> {
        let (range, total) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
        let (start, last) = range.split_once('-')?;
        let (start, last): (u64, u64) = (start.trim().parse().ok()?, last.trim().parse().ok()?);
        let total = match total.trim() {
            "*" => None,
            total => Some(total.parse().ok()?),
        };
        if total.is_some_and(|total| last >= total) {
            return None;
        }
        let length = last.checked_sub(start)?.checked_add(1)?;
        Some(Self {
            start,
            last,
            length,
            total,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_ranges_are_checked() {
        let part = |start, last, length, total| {
            Some(Part {
                start,
                last,
                length,
                total,
            })
        };
        assert_eq!(Part::parse("bytes 5-9/10"), part(5, 9, 5, Some(10)));
        assert_eq!(Part::parse("bytes 0-0/*"), part(0, 0, 1, None));
        for bad in [
            "bytes 5-9/9",
            "bytes 9-5/10",
            "bytes */10",
            "bytes 0-18446744073709551615/*",
            "5-9/10",
            "",
        ] {
            assert_eq!(Part::parse(bad), None, "{bad}");
        }
    }
}
