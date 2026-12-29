//! Sends canary secrets through every path and looks for them in everything that can be read later.
//! Alone in this file, because it installs the loggers of the whole process.
#![allow(clippy::unwrap_used)]

mod common;

use std::fmt::{self, Write};
use std::sync::Mutex;

use common::{Server, client, config, ok, raw, reply};
use rove_net::{HttpClient, NetError, Request, RetryPolicy};
use rove_types::Secret;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

static LOG: Mutex<String> = Mutex::new(String::new());
/// What reqwest, hyper and rustls write, through `tracing` or the `log` crate.
static LIBRARY_LOG: Mutex<String> = Mutex::new(String::new());

struct Capture;

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        write!(self.0, "{}={value:?} ", field.name()).unwrap();
    }
}

impl Subscriber for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let mut line = Line(String::new());
        span.record(&mut line);
        LOG.lock().unwrap().push_str(&line.0);
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, values: &Record<'_>) {
        let mut line = Line(String::new());
        values.record(&mut line);
        LOG.lock().unwrap().push_str(&line.0);
    }
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut line = Line(String::new());
        event.record(&mut line);
        let ours = event.metadata().target().starts_with("rove_net");
        let log = if ours { &LOG } else { &LIBRARY_LOG };
        writeln!(log.lock().unwrap(), "{}", line.0).unwrap();
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        writeln!(LIBRARY_LOG.lock().unwrap(), "{}", record.args()).unwrap();
    }
    fn flush(&self) {}
}

fn canary(place: &str) -> Secret {
    Secret::new(format!("canary-{place}"))
}

fn dress(request: Request) -> Request {
    request
        .query("u", "me")
        .secret_query("p", canary("query"))
        .volatile_query("s", canary("salt"))
        .secret_header("x-token", canary("header"))
        .secret_header("authorization", Secret::new("Bearer canary-bearer".into()))
}

fn shown(error: &NetError) -> String {
    let source = std::error::Error::source(error);
    format!("{error} {error:?} {error:#?} {source:?}")
}

#[tokio::test]
async fn secrets_and_hosts_never_reach_logs_or_errors() {
    tracing::subscriber::set_global_default(Capture).unwrap();
    log::set_boxed_logger(Box::new(Capture)).unwrap();
    log::set_max_level(log::LevelFilter::Trace);

    let other = Server::start(|_, _| ok("")).await;
    let away = format!("location: {}/key-canary-other?p=canary-query", other.url);
    let server = Server::start(move |_, seen| match seen.target.split('?').next() {
        Some("/ok") => ok("canary-body"),
        Some("/401") => reply("401 canary-reason", &["x: canary-reply"], "canary-body"),
        Some("/500") => reply("500 No", &[], "canary-body"),
        Some("/away") => reply("302 Go", &[&away], ""),
        Some("/echo") => reply("302 Go", &["location: /in/canary%2dquery/path"], ""),
        Some("/bad") => raw("canary-garbage\r\n\r\n"),
        Some("/cut") => raw("HTTP/1.1 200 OK\r\ncontent-length: 99\r\n\r\ncanary-body"),
        _ => reply("404 No", &[], ""),
    })
    .await;

    let mut texts = Vec::new();
    let paths = ["/ok", "/401", "/500", "/away", "/echo", "/bad", "/cut"];
    for path in paths {
        let url = format!("{}{path}", server.url);
        let get = dress(Request::get(&url).unwrap());
        let post = dress(Request::post_form(&url).unwrap()).secret_form("f", canary("form"));
        for request in [get, post] {
            texts.push(format!("{request:?} {request:#?}"));
            match client().send(request.clone()).await {
                Ok(response) => texts.push(format!("{response:?}")),
                Err(error) => texts.push(shown(&error)),
            }
            match client().open(request).await {
                Ok(mut body) => {
                    while let Ok(1..) = body.read(&mut [0; 64]).await {}
                    texts.push(format!("{body:?}"));
                }
                Err(error) => texts.push(shown(&error)),
            }
        }
    }
    assert!(server.seen().iter().any(|s| s.body == "f=canary-form"));

    // Nobody listens, wrong protocol, and a password inside a URL.
    let mut quick = config();
    quick.retry = RetryPolicy {
        max_retries: 0,
        ..quick.retry
    };
    let quick = HttpClient::new(quick).unwrap();
    let plain = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tls = format!("https://{}/tls", plain.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut stream, _) = plain.accept().await.unwrap();
        stream.write_all(b"HTTP/1.1 400 No\r\n\r\n").await.unwrap();
        // Closing at once could reset the connection before the text is read.
        let _ = stream.read(&mut [0; 4096]).await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    });
    for url in ["http://127.0.0.1:1/down", &tls] {
        let request = dress(Request::get(url).unwrap());
        texts.push(shown(&quick.send(request).await.unwrap_err()));
    }
    let error = Request::get("http://me:canary-userinfo@h/").unwrap_err();
    texts.push(shown(&error));
    texts.push(format!("{quick:?} {:?}", config()));

    let logged = LOG.lock().unwrap().clone();
    for text in texts.iter().chain([&logged]) {
        assert!(!text.contains("canary"), "{text}");
        assert!(!text.contains("127.0.0.1"), "{text}");
    }
    // Libraries name the host at debug level, but must not write credentials.
    let library = LIBRARY_LOG.lock().unwrap().clone();
    assert!(library.contains("connect"), "nothing was captured");
    assert!(!library.contains("canary"), "{library}");

    let expected = "method=\"GET\" host=\"source-1\" path=\"/ok\" status=200 ";
    assert!(logged.lines().any(|line| line == expected), "{logged}");
    assert!(logged.contains("path=\"/down\" status=Offline"), "{logged}");
    assert!(logged.contains("path=\"/tls\" status=Tls"), "{logged}");
    assert!(logged.contains("host=\"[other origin]\" path=\"[redacted]\" status=200"));
    assert!(logged.contains("host=\"source-1\" path=\"[redacted]\" status=404"));
}
