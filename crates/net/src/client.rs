use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use reqwest::header::{LOCATION, RETRY_AFTER};
use rove_types::ErrorKind;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, timeout_at};

use crate::body::{Body, Limits, Response};
use crate::config::ClientConfig;
use crate::dedupe::InFlight;
use crate::error::NetError;
use crate::redirect::{follow, is_redirect, leaks};
use crate::request::{Hop, Request};
use crate::retry::{Deadline, Retry, instant_after, parse_retry_after, timed_out};
use crate::tls::client_for;

/// The HTTP client of one source. Clones share connections and limits.
///
/// Needs a Tokio runtime with time and I/O enabled.
#[derive(Clone)]
pub struct HttpClient {
    inner: Arc<Inner>,
    in_flight: InFlight,
}

struct Inner {
    config: ClientConfig,
    http: reqwest::Client,
    slots: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl HttpClient {
    pub fn new(config: ClientConfig) -> Result<Self, NetError> {
        let http = client_for(&config)?;
        Ok(Self {
            inner: Arc::new(Inner {
                config,
                http,
                slots: Mutex::default(),
            }),
            in_flight: InFlight::default(),
        })
    }

    /// Gets the whole answer. Any status other than success is an error.
    ///
    /// Identical GETs that overlap share one request and one answer, or one error, unless the request says otherwise.
    pub async fn send(&self, request: Request) -> Result<Response, NetError> {
        if !request.is_shared() {
            return self.inner.fetch(&request).await;
        }
        let inner = Arc::clone(&self.inner);
        let identity = request.identity();
        let fetch = async move { inner.fetch(&request).await };
        self.in_flight.join(identity, fetch).await
    }

    /// Gets the headers and leaves the body to be read piece by piece. Never shared.
    pub async fn open(&self, request: Request) -> Result<Body, NetError> {
        self.inner.open(&request).await
    }
}

impl fmt::Debug for HttpClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpClient")
            .field("alias", &self.inner.config.alias)
            .finish_non_exhaustive()
    }
}

impl Inner {
    async fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let mut deadline = Deadline::after(self.config.timeouts.total);
        let mut retry = Retry::new(self.config.retry, request.is_idempotent());
        let limit = request.body_limit().unwrap_or(self.config.max_body_bytes);
        loop {
            // A body that breaks off is retried as well.
            let result = match self
                .attempt(request, Some(limit), true, &mut deadline)
                .await
            {
                Ok(body) => body.collect().await,
                Err(error) => Err(error),
            };
            match result {
                Ok(response) => return Ok(response),
                Err(error) => retry.pause(error, &deadline).await?,
            }
        }
    }

    async fn open(&self, request: &Request) -> Result<Body, NetError> {
        let mut deadline = Deadline::after(self.config.timeouts.total);
        let mut retry = Retry::new(self.config.retry, request.is_idempotent());
        let limit = request.body_limit();
        loop {
            match self.attempt(request, limit, false, &mut deadline).await {
                Ok(body) => return Ok(body),
                Err(error) => retry.pause(error, &deadline).await?,
            }
        }
    }

    /// Sends the request once and follows redirects.
    async fn attempt(
        &self,
        request: &Request,
        limit: Option<u64>,
        time_body: bool,
        deadline: &mut Deadline,
    ) -> Result<Body, NetError> {
        let mut hop = request.prepare()?;
        for _ in 0..=self.config.max_redirects {
            let (response, permit) = self.exchange(&hop, request, deadline).await?;
            let status = response.status();
            if is_redirect(status) {
                let location = response.headers().get(LOCATION);
                let location = location.and_then(|value| value.to_str().ok());
                follow(&mut hop, status, location, request)?;
                continue;
            }
            if status.is_success() {
                let limits = Limits {
                    bytes: limit,
                    idle: self.config.timeouts.read_idle,
                    deadline: time_body.then(|| deadline.at()),
                };
                return Body::new(response, permit, request, limits, hop.crossed);
            }
            let retry_after = response.headers().get(RETRY_AFTER);
            let retry_after = retry_after
                .and_then(|value| value.to_str().ok())
                .and_then(|value| parse_retry_after(value, SystemTime::now()));
            let error = NetError::from_status(status, retry_after);
            if let (Some(limiter), Some(pause)) = (&self.config.limiter, retry_after)
                && error.kind.is_retryable()
            {
                limiter.pause_for(pause);
            }
            return Err(error);
        }
        Err(NetError::new(ErrorKind::BadResponse, "too many redirects"))
    }

    /// One request and the headers of its answer.
    async fn exchange(
        &self,
        hop: &Hop,
        request: &Request,
        deadline: &mut Deadline,
    ) -> Result<(reqwest::Response, OwnedSemaphorePermit), NetError> {
        let permit = timeout_at(deadline.at(), self.slot(hop))
            .await
            .map_err(timed_out)??;
        self.wait_for_turn(deadline).await?;

        let mut builder = self
            .http
            .request(hop.method.clone(), hop.url.clone())
            .headers(hop.headers.clone());
        if let Some(body) = &hop.body {
            builder = builder.body(body.clone());
        }
        let timeouts = &self.config.timeouts;
        let quiet = instant_after(timeouts.connect.saturating_add(timeouts.read_idle));
        let result = match timeout_at(quiet.min(deadline.at()), builder.send()).await {
            Ok(result) => result.map_err(|error| NetError::from_reqwest(&error)),
            Err(elapsed) => Err(timed_out(elapsed)),
        };
        self.log(hop, request, &result);
        Ok((result?, permit))
    }

    /// Waits for the rate limiter without using up the time limit.
    async fn wait_for_turn(&self, deadline: &mut Deadline) -> Result<(), NetError> {
        let Some(limiter) = &self.config.limiter else {
            return Ok(());
        };
        let before = Instant::now();
        let turn = limiter
            .acquire_within(self.config.retry.max_retry_after)
            .await;
        deadline.extend(before.elapsed());
        turn.map_err(|pause: Duration| {
            let mut error = NetError::new(ErrorKind::RateLimited, "the service asked for a pause");
            error.retry_after = Some(pause);
            error
        })
    }

    /// Waits until fewer than the allowed number of requests are running at this host.
    async fn slot(&self, hop: &Hop) -> Result<OwnedSemaphorePermit, NetError> {
        let host = hop.url.origin().ascii_serialization();
        let slots = {
            let mut all = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            // Redirects can name any number of hosts. A count of 1 means nobody uses the entry.
            all.retain(|name, slots| *name == host || Arc::strong_count(slots) > 1);
            let limit = self.config.max_connections_per_host;
            let limit = limit.clamp(1, Semaphore::MAX_PERMITS);
            let new = || Arc::new(Semaphore::new(limit));
            Arc::clone(all.entry(host).or_insert_with(new))
        };
        let closed = |_| NetError::new(ErrorKind::Cancelled, "the client is closed");
        slots.acquire_owned().await.map_err(closed)
    }

    /// The only place that logs requests. No host, query, header or library message.
    fn log(&self, hop: &Hop, request: &Request, result: &Result<reqwest::Response, NetError>) {
        // The other origin chose this path, so it may hold a key of its own.
        let (host, path) = if hop.crossed {
            ("[other origin]", "[redacted]")
        } else if leaks(hop.url.path(), request) {
            (self.config.alias.as_str(), "[redacted]")
        } else {
            (self.config.alias.as_str(), hop.url.path())
        };
        let method = hop.method.as_str();
        match result {
            Ok(response) => {
                tracing::debug!(method, host, path, status = response.status().as_u16());
            }
            Err(error) => tracing::debug!(method, host, path, status = ?error.kind),
        }
    }
}
