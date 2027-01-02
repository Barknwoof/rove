#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Reply, Seen, Server, Step, client, config, ok, raw, reply};
use futures_util::future::join_all;
use rove_net::{Body, HttpClient, NetError, RateLimiter, Request};
use rove_types::{ErrorKind, Secret};

const MILLI: Duration = Duration::from_millis(1);

fn get(server: &Server, path: &str) -> Request {
    Request::get(&format!("{}{path}", server.url)).unwrap()
}

fn post(server: &Server, path: &str) -> Request {
    Request::post_form(&format!("{}{path}", server.url)).unwrap()
}

async fn read_all(body: &mut Body) -> Result<String, NetError> {
    let mut all = Vec::new();
    let mut buf = [0; 7];
    loop {
        match body.read(&mut buf).await? {
            0 => return Ok(String::from_utf8(all).unwrap()),
            count => all.extend_from_slice(&buf[..count]),
        }
    }
}

#[tokio::test]
async fn get_and_form_post_carry_their_fields() {
    let server = Server::start(|_, _| reply("200 OK", &["content-type: text/x"], "hi")).await;
    let request = get(&server, "/rest/ping")
        .query("u", "me")
        .header("accept", "text/x");
    let response = client().send(request).await.unwrap();
    assert_eq!((response.status(), response.body()), (200, &b"hi"[..]));
    assert_eq!(response.content_type(), Some("text/x"));
    let request = post(&server, "/rest/search")
        .form("q", "a b&c")
        .secret_form("p", Secret::new("pw".to_owned()));
    client().send(request).await.unwrap();
    let seen = server.seen();
    assert_eq!(seen[0].target, "/rest/ping?u=me");
    assert!(seen[0].head.contains("accept: text/x"));
    assert!(seen[0].head.contains("user-agent: rove/"));
    assert_eq!(seen[1].method, "POST");
    assert_eq!(seen[1].body, "q=a+b%26c&p=pw");
    assert!(
        seen[1]
            .head
            .contains("content-type: application/x-www-form-urlencoded")
    );
}

#[tokio::test]
async fn faults_are_retried_a_fixed_number_of_times() {
    let server = Server::start(|count, _| match count {
        0 | 1 => reply("503 No", &[], ""),
        _ => ok("fine"),
    })
    .await;
    assert_eq!(
        client().send(get(&server, "/")).await.unwrap().body(),
        b"fine"
    );
    assert_eq!(server.seen().len(), 3);

    let server = Server::start(|_, _| reply("500 No", &[], "")).await;
    let error = client().send(get(&server, "/")).await.unwrap_err();
    assert_eq!(
        (error.kind, error.status),
        (ErrorKind::ServerFault, Some(500))
    );
    assert_eq!(server.seen().len(), 3);
    assert!(client().open(get(&server, "/")).await.is_err());
    assert_eq!(server.seen().len(), 6);
}

#[tokio::test]
async fn refusals_and_posts_are_not_retried() {
    for (status, kind) in [
        ("401 No", ErrorKind::AuthRejected),
        ("403 No", ErrorKind::NotPermitted),
        ("404 No", ErrorKind::NotFound),
    ] {
        let server = Server::start(move |_, _| reply(status, &[], "")).await;
        let error = client().send(get(&server, "/")).await.unwrap_err();
        assert_eq!(error.kind, kind);
        assert_eq!(server.seen().len(), 1);
    }
    let server = Server::start(|_, _| reply("503 No", &[], "")).await;
    let error = client().send(post(&server, "/")).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::ServerFault);
    assert_eq!(server.seen().len(), 1);
    // Unless the caller says that repeating it is safe.
    let request = post(&server, "/").idempotent();
    client().send(request).await.unwrap_err();
    assert_eq!(server.seen().len(), 4);
}

#[tokio::test]
async fn retry_after_is_honoured() {
    let server = Server::start(|count, _| match count {
        0 => reply("429 Slow", &["retry-after: 1"], ""),
        _ => ok(""),
    })
    .await;
    client().send(get(&server, "/")).await.unwrap();
    let seen = server.seen();
    let gap = seen[1].at - seen[0].at;
    assert!(gap >= MILLI * 990 && gap < MILLI * 1900, "{gap:?}");

    // Too long to wait here, so the caller learns about it at once.
    let server = Server::start(|_, _| reply("429 Slow", &["retry-after: 90"], "")).await;
    let started = Instant::now();
    let error = client().send(get(&server, "/")).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::RateLimited);
    assert_eq!(error.retry_after, Some(Duration::from_secs(90)));
    assert!(started.elapsed() < MILLI * 500);
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn a_pause_from_the_service_stops_every_client_that_shares_the_limiter() {
    let server = Server::start(|_, _| reply("429 Slow", &["retry-after: 90"], "")).await;
    let limiter = Arc::new(RateLimiter::new(MILLI));
    let limited = || {
        let mut config = config();
        config.limiter = Some(limiter.clone());
        HttpClient::new(config).unwrap()
    };
    limited().send(get(&server, "/a")).await.unwrap_err();
    let error = limited().send(get(&server, "/b")).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::RateLimited);
    assert!(error.retry_after.unwrap() > Duration::from_secs(80));
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn the_limiter_spaces_requests() {
    let server = Server::start(|_, _| ok("")).await;
    let mut config = config();
    config.limiter = Some(Arc::new(RateLimiter::new(MILLI * 100)));
    // Waiting for the limiter must not count as a timeout.
    config.timeouts.total = MILLI * 250;
    let client = HttpClient::new(config).unwrap();
    let paths = ["/1", "/2", "/3", "/4", "/5"];
    for result in join_all(paths.map(|path| client.send(get(&server, path)))).await {
        result.unwrap();
    }
    let seen = server.seen();
    assert!(seen[4].at - seen[0].at >= MILLI * 380);
}

#[tokio::test]
async fn silence_times_out() {
    let mut quick = config();
    quick.retry.max_retries = 0;
    quick.timeouts.connect = MILLI * 100;
    quick.timeouts.read_idle = MILLI * 100;
    let quick = HttpClient::new(quick).unwrap();

    let server = Server::start(|_, _| ok("").after(MILLI * 1500)).await;
    let error = quick.send(get(&server, "/")).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Timeout);

    // Headers arrive, then the body stalls.
    let server = Server::start(|_, _| Reply {
        steps: vec![
            Step::Send(b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nab".to_vec()),
            Step::Wait(MILLI * 1500),
        ],
        close: true,
    })
    .await;
    let mut body = quick.open(get(&server, "/")).await.unwrap();
    let error = read_all(&mut body).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Timeout);
    assert_eq!(body.position(), 2);
    let again = body.read(&mut [0; 4]).await.unwrap_err();
    assert_eq!(again, error);
}

/// One byte every 60 ms, 12 times.
fn trickle(_: usize, _: &Seen) -> Reply {
    let mut steps = vec![Step::Send(
        b"HTTP/1.1 200 OK\r\ncontent-length: 12\r\n\r\n".to_vec(),
    )];
    for _ in 0..12 {
        steps.push(Step::Wait(MILLI * 60));
        steps.push(Step::Send(b"x".to_vec()));
    }
    Reply {
        steps,
        close: false,
    }
}

#[tokio::test]
async fn the_total_limit_ends_a_slow_answer_but_not_a_stream() {
    let server = Server::start(trickle).await;
    let mut config = config();
    config.timeouts.total = MILLI * 300;
    let client = HttpClient::new(config).unwrap();
    let started = Instant::now();
    let error = client.send(get(&server, "/")).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Timeout);
    assert!(started.elapsed() < MILLI * 600);
    let mut body = client.open(get(&server, "/")).await.unwrap();
    assert_eq!(read_all(&mut body).await.unwrap().len(), 12);
}

#[tokio::test]
async fn an_unreachable_server_is_offline() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    drop(listener);
    // Windows takes about 2 s per refused connection, so retries would run into the total limit.
    let mut once = config();
    once.retry.max_retries = 0;
    let error = HttpClient::new(once)
        .unwrap()
        .send(Request::get(&url).unwrap())
        .await
        .unwrap_err();
    assert_eq!((error.kind, error.unsent), (ErrorKind::Offline, true));
}

#[tokio::test]
async fn nonsense_is_a_bad_response() {
    for text in [
        "SSH-2.0-OpenSSH_9.9\r\n\r\n",
        "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\nzz\r\nab\r\n",
        "HTTP/1.1 200 OK\r\ncontent-encoding: gzip\r\ncontent-length: 2\r\n\r\nab",
        "HTTP/1.1 206 Part\r\ncontent-range: bytes 0-1/2\r\ncontent-length: 2\r\n\r\nab",
        "HTTP/1.1 302 Go\r\ncontent-length: 0\r\n\r\n",
    ] {
        let server = Server::start(move |_, _| raw(text)).await;
        let error = client().send(get(&server, "/")).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::BadResponse, "{text}");
        assert_eq!(server.seen().len(), 1, "{text}");
    }
}

#[tokio::test]
async fn a_truncated_body_is_an_error_and_is_fetched_again() {
    let cut = "HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\nabc";
    let server = Server::start(move |count, _| match count {
        0 => raw(cut),
        1 => raw("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nab"),
        _ => ok("abcdefghij"),
    })
    .await;
    let response = client().send(get(&server, "/")).await.unwrap();
    assert_eq!(response.body(), b"abcdefghij");
    assert_eq!(server.seen().len(), 3);

    let server = Server::start(move |_, _| raw(cut)).await;
    let mut body = client().open(get(&server, "/")).await.unwrap();
    let error = read_all(&mut body).await.unwrap_err();
    assert_eq!((error.kind, error.unsent), (ErrorKind::Offline, false));
    assert_eq!((body.position(), body.total_bytes()), (3, Some(10)));
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn an_oversize_body_is_refused() {
    let chunked = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n8\r\nabcdefgh\r\n0\r\n\r\n";
    for text in [
        // Announced, so the body is never read.
        "HTTP/1.1 200 OK\r\ncontent-length: 8000000000\r\n\r\n",
        chunked,
    ] {
        let server = Server::start(move |_, _| raw(text)).await;
        let mut small = config();
        small.max_body_bytes = 7;
        let small = HttpClient::new(small).unwrap();
        let error = small.send(get(&server, "/")).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::BadResponse);
        assert_eq!(server.seen().len(), 1);
    }
    let server = Server::start(move |_, _| raw(chunked)).await;
    let request = get(&server, "/").max_bytes(8);
    assert_eq!(client().send(request).await.unwrap().body().len(), 8);
    let mut body = client().open(get(&server, "/").max_bytes(7)).await.unwrap();
    assert_eq!(
        read_all(&mut body).await.unwrap_err().kind,
        ErrorKind::BadResponse
    );
}

#[tokio::test]
async fn a_broken_stream_is_resumed_with_a_range() {
    const FILE: &str = "0123456789";
    let server = Server::start(|_, seen| {
        let range = seen.head.lines().find_map(|l| l.strip_prefix("range: "));
        match range {
            None => raw("HTTP/1.1 200 OK\r\netag: \"v1\"\r\ncontent-length: 10\r\n\r\n0123"),
            Some("bytes=4-") => reply("206 Partial", &["content-range: bytes 4-9/10"], &FILE[4..]),
            Some("bytes=2-3") => {
                reply("206 Partial", &["content-range: bytes 2-3/10"], &FILE[2..4])
            }
            // Not what was asked for.
            Some("bytes=5-") => reply("206 Partial", &["content-range: bytes 4-9/10"], &FILE[4..]),
            Some("bytes=6-") => ok(FILE),
            Some(_) => reply("416 Range", &[], ""),
        }
    })
    .await;
    let client = client();
    let mut body = client.open(get(&server, "/f")).await.unwrap();
    read_all(&mut body).await.unwrap_err();
    let request = get(&server, "/f")
        .range(body.position(), None)
        .if_range(body.etag().unwrap());
    let mut rest = client.open(request).await.unwrap();
    assert!(rest.is_partial());
    assert_eq!((rest.start(), rest.total_bytes()), (4, Some(10)));
    assert_eq!(read_all(&mut rest).await.unwrap(), "456789");
    assert_eq!(rest.position(), 10);
    assert!(server.seen()[1].head.contains("if-range: \"v1\""));

    let range = |start, last| client.open(get(&server, "/f").range(start, last));
    let mut part = range(2, Some(3)).await.unwrap();
    assert_eq!(read_all(&mut part).await.unwrap(), "23");
    assert_eq!(
        range(5, None).await.unwrap_err().kind,
        ErrorKind::BadResponse
    );
    let whole = range(6, None).await.unwrap();
    assert!(!whole.is_partial() && whole.start() == 0);
    assert_eq!(range(10, None).await.unwrap_err().status, Some(416));
}

#[tokio::test]
async fn a_redirect_to_another_origin_drops_credentials() {
    let other = Server::start(|_, _| ok("moved")).await;
    let to = format!("location: {}/new?u=me&t=s3cret-t", other.url);
    let server = Server::start(move |_, seen| match seen.target.split('?').next() {
        Some("/far") => reply("302 Go", &[&to], ""),
        Some("/near") => reply("307 Go", &["location: /here"], ""),
        Some("/loop") => reply("302 Go", &["location: /loop"], ""),
        _ => ok("here"),
    })
    .await;
    let request = |path| {
        get(&server, path)
            .query("u", "me")
            .secret_query("t", Secret::new("s3cret-t".to_owned()))
            .secret_header("x-token", Secret::new("s3cret-h".to_owned()))
            .header("authorization", "s3cret-a")
    };
    let response = client().send(request("/far")).await.unwrap();
    assert!(response.left_origin());
    let seen = other.seen();
    assert_eq!(seen[0].target, "/new?u=me");
    assert!(!seen[0].head.contains("s3cret"), "{}", seen[0].head);

    let response = client().send(request("/near")).await.unwrap();
    assert!(!response.left_origin());
    let seen = server.seen();
    assert_eq!(seen[2].target, "/here");
    assert!(seen[2].head.contains("s3cret-h") && seen[2].head.contains("s3cret-a"));

    let error = client().send(request("/loop")).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::BadResponse);
    assert_eq!(server.seen().len(), 3 + 6);
}

#[tokio::test]
async fn identical_gets_share_one_request() {
    let server = Server::start(|_, _| ok("one").after(MILLI * 100)).await;
    let client = client();
    let salted = |salt: usize| {
        let request = get(&server, "/x").query("u", "me");
        client.send(request.volatile_query("s", Secret::new(salt.to_string())))
    };
    for result in join_all((0..5).map(salted)).await {
        assert_eq!(result.unwrap().body(), b"one");
    }
    assert_eq!(server.seen().len(), 1);
    // Finished answers are not kept, other requests are not mixed up, and forms are not shared.
    salted(0).await.unwrap();
    assert_eq!(server.seen().len(), 2);
    let (a, b) = tokio::join!(
        client.send(get(&server, "/x")),
        client.send(get(&server, "/y"))
    );
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(server.seen().len(), 4);
    let (a, b) = tokio::join!(
        client.send(post(&server, "/x")),
        client.send(post(&server, "/x"))
    );
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(server.seen().len(), 6);
    let (a, b) = tokio::join!(
        client.send(get(&server, "/x").once()),
        client.send(get(&server, "/x").once())
    );
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(server.seen().len(), 8);
}

#[tokio::test]
async fn dropping_a_caller_cancels_only_its_share() {
    let server = Server::start(|_, _| ok("one").after(MILLI * 150)).await;
    let mut one_slot = config();
    one_slot.max_connections_per_host = 1;
    let client = HttpClient::new(one_slot).unwrap();
    let send = || client.send(get(&server, "/x"));
    // The first caller gives up, the second still gets the answer of the same request.
    let first = tokio::time::timeout(MILLI * 50, send());
    let (first, second) = tokio::join!(first, send());
    assert!(first.is_err());
    assert_eq!(second.unwrap().body(), b"one");
    assert_eq!(server.seen().len(), 1);
    // With nobody left, the request ends and gives its connection slot back.
    assert!(tokio::time::timeout(MILLI * 50, send()).await.is_err());
    let started = Instant::now();
    client.send(get(&server, "/y")).await.unwrap();
    assert!(started.elapsed() < MILLI * 1000);
    assert_eq!(server.seen().len(), 3);
}

#[tokio::test]
async fn one_host_gets_a_limited_number_of_requests() {
    let server = Server::start(|_, _| ok("x").after(MILLI * 40)).await;
    let mut config = config();
    config.max_connections_per_host = 2;
    config.timeouts.total = MILLI * 1000;
    let client = HttpClient::new(config).unwrap();
    let paths = (0..8).map(|n| client.send(get(&server, &format!("/{n}"))));
    for result in join_all(paths).await {
        result.unwrap();
    }
    assert_eq!(server.busiest(), 2);

    // A stream keeps its place until it is read to the end or dropped.
    let first = client.open(get(&server, "/a")).await.unwrap();
    let mut second = client.open(get(&server, "/b")).await.unwrap();
    let error = client.open(get(&server, "/c")).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Timeout);
    drop(first);
    client.open(get(&server, "/d")).await.unwrap();
    let third = client.open(get(&server, "/e")).await.unwrap();
    assert_eq!(read_all(&mut second).await.unwrap(), "x");
    client.open(get(&server, "/f")).await.unwrap();
    drop(third);
}
