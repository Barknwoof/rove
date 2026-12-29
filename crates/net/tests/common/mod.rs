//! A small HTTP/1.1 server that answers as told and remembers what it was asked.
#![allow(dead_code, clippy::unwrap_used)]

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rove_net::{ClientConfig, HttpClient, RetryPolicy, Timeouts};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    /// Path and query.
    pub target: String,
    /// The head as received, in lower case.
    pub head: String,
    pub body: String,
    pub at: Instant,
}

pub enum Step {
    Send(Vec<u8>),
    Wait(Duration),
}

/// Written in order. The connection then stays open for the next request, unless `close` is set.
pub struct Reply {
    pub steps: Vec<Step>,
    pub close: bool,
}

pub fn reply(status: &str, headers: &[&str], body: &str) -> Reply {
    let mut text = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\n", body.len());
    for header in headers {
        text += header;
        text += "\r\n";
    }
    text += "\r\n";
    text += body;
    Reply {
        steps: vec![Step::Send(text.into_bytes())],
        close: false,
    }
}

pub fn ok(body: &str) -> Reply {
    reply("200 OK", &[], body)
}

pub fn raw(text: &str) -> Reply {
    Reply {
        steps: vec![Step::Send(text.as_bytes().to_vec())],
        close: true,
    }
}

impl Reply {
    pub fn after(mut self, wait: Duration) -> Self {
        self.steps.insert(0, Step::Wait(wait));
        self
    }
}

type Handler = dyn Fn(usize, &Seen) -> Reply + Send + Sync;

pub struct Server {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    busiest: Arc<AtomicUsize>,
}

impl Server {
    /// `handler` gets the number of earlier requests and the request.
    pub async fn start(handler: impl Fn(usize, &Seen) -> Reply + Send + Sync + 'static) -> Self {
        Self::listen(None, Arc::new(handler)).await
    }

    pub async fn start_tls(
        acceptor: TlsAcceptor,
        handler: impl Fn(usize, &Seen) -> Reply + Send + Sync + 'static,
    ) -> Self {
        Self::listen(Some(acceptor), Arc::new(handler)).await
    }

    async fn listen(tls: Option<TlsAcceptor>, handler: Arc<Handler>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let scheme = if tls.is_some() { "https" } else { "http" };
        let server = Self {
            url: format!("{scheme}://{}", listener.local_addr().unwrap()),
            seen: Arc::default(),
            busiest: Arc::default(),
        };
        let shared = Arc::new(Shared {
            handler,
            seen: server.seen.clone(),
            busy: AtomicUsize::new(0),
            busiest: server.busiest.clone(),
        });
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (shared, tls) = (shared.clone(), tls.clone());
                tokio::spawn(async move {
                    match tls {
                        None => shared.serve(stream).await,
                        Some(tls) => {
                            if let Ok(stream) = tls.accept(stream).await {
                                shared.serve(stream).await;
                            }
                        }
                    }
                });
            }
        });
        server
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// Most requests that were being answered at the same time.
    pub fn busiest(&self) -> usize {
        self.busiest.load(Ordering::SeqCst)
    }
}

struct Shared {
    handler: Arc<Handler>,
    seen: Arc<Mutex<Vec<Seen>>>,
    busy: AtomicUsize,
    busiest: Arc<AtomicUsize>,
}

impl Shared {
    fn serve<'a, S>(&'a self, mut stream: S) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'a,
    {
        Box::pin(async move {
            while let Some(request) = read_request(&mut stream).await {
                let reply = {
                    let mut seen = self.seen.lock().unwrap();
                    seen.push(request.clone());
                    (self.handler)(seen.len() - 1, &request)
                };
                let busy = self.busy.fetch_add(1, Ordering::SeqCst) + 1;
                self.busiest.fetch_max(busy, Ordering::SeqCst);
                let mut open = true;
                for step in reply.steps {
                    match step {
                        Step::Wait(wait) => tokio::time::sleep(wait).await,
                        Step::Send(bytes) => open &= stream.write_all(&bytes).await.is_ok(),
                    }
                }
                self.busy.fetch_sub(1, Ordering::SeqCst);
                if reply.close || !open {
                    let _ = stream.shutdown().await;
                    return;
                }
            }
        })
    }
}

async fn read_request(stream: &mut (impl AsyncRead + Unpin)) -> Option<Seen> {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        bytes.push(stream.read_u8().await.ok()?);
    }
    let text = String::from_utf8(bytes).unwrap();
    let mut first = text.split(' ');
    let (method, target) = (first.next()?.to_owned(), first.next()?.to_owned());
    let head = text.to_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.ok()?;
    Some(Seen {
        method,
        target,
        head,
        body: String::from_utf8(body).unwrap(),
        at: Instant::now(),
    })
}

/// Fast settings for tests, without the proxy of the test machine.
pub fn config() -> ClientConfig {
    let mut config = ClientConfig::new("source-1");
    config.use_env_proxy = false;
    config.timeouts = Timeouts {
        // Windows takes about 2 s to report a refused connection, so allow more.
        connect: Duration::from_secs(4),
        read_idle: Duration::from_secs(2),
        total: Duration::from_secs(5),
    };
    config.retry = RetryPolicy {
        max_retries: 2,
        base_delay: Duration::from_millis(10),
        max_delay: Duration::from_millis(40),
        max_retry_after: Duration::from_secs(2),
    };
    config
}

pub fn client() -> HttpClient {
    HttpClient::new(config()).unwrap()
}
