#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use common::{Server, config, ok, raw};
use rove_net::{ClientConfig, Fingerprint, HttpClient, Request, presented_fingerprint};
use rove_types::ErrorKind;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;
use tokio_rustls::rustls::{ServerConfig, crypto::ring, version};

/// A server with a fresh self-signed certificate, and that certificate's fingerprint.
async fn self_signed(tls12: bool) -> (Server, Fingerprint) {
    let made = rcgen::generate_simple_self_signed(["music.example".to_owned()]).unwrap();
    let certificate = made.cert.der().clone();
    let print = Fingerprint::of_certificate(&certificate);
    let key = PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(ring::default_provider());
    let versions = [if tls12 {
        &version::TLS12
    } else {
        &version::TLS13
    }];
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&versions)
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    (Server::start_tls(acceptor, |_, _| ok("safe")).await, print)
}

async fn get(server: &Server, pin: Option<Fingerprint>) -> Result<Vec<u8>, ErrorKind> {
    let config = ClientConfig { pin, ..config() };
    let request = Request::get(&server.url).unwrap();
    let result = HttpClient::new(config).unwrap().send(request).await;
    result
        .map(|response| response.body().to_vec())
        .map_err(|error| error.kind)
}

#[tokio::test]
async fn only_the_pinned_certificate_is_accepted() {
    for tls12 in [false, true] {
        let (server, print) = self_signed(tls12).await;
        let (_, other) = self_signed(tls12).await;
        assert_eq!(get(&server, None).await, Err(ErrorKind::Tls));
        assert_eq!(get(&server, Some(other)).await, Err(ErrorKind::Tls));
        assert!(server.seen().is_empty());
        assert_eq!(get(&server, Some(print)).await.unwrap(), b"safe");
        assert_eq!(server.seen().len(), 1);
    }
}

#[tokio::test]
async fn the_presented_fingerprint_can_be_read_without_a_request() {
    let (server, print) = self_signed(false).await;
    let url = format!("{}/rest/ping?t=x", server.url);
    let timeouts = config().timeouts;
    let shown = presented_fingerprint(&url, timeouts, false).await;
    assert_eq!(shown, Ok(print));
    assert!(server.seen().is_empty());

    // Not TLS at all.
    let plain = Server::start(|_, _| raw("no")).await;
    let error = presented_fingerprint(&plain.url, timeouts, false).await;
    assert_eq!(error.unwrap_err().kind, ErrorKind::Unsupported);
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}", silent.local_addr().unwrap());
    let mut quick = timeouts;
    quick.connect = std::time::Duration::from_millis(200);
    let error = presented_fingerprint(&url, quick, false).await;
    assert_eq!(error.unwrap_err().kind, ErrorKind::Timeout);
}
