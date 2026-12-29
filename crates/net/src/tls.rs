//! Certificate checks: the platform's own, or one pinned certificate.

use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};

use reqwest::Url;
use ring::digest::{SHA256, digest};
use rove_types::ErrorKind;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};

use crate::config::{ClientConfig, Timeouts};
use crate::error::NetError;
use crate::request::parse_url;
use crate::retry::{instant_after, timed_out};

/// SHA-256 of a server certificate in DER form.
///
/// Shown as `AB:CD:...`, the way browsers and `openssl x509 -fingerprint -sha256` show it, so that
/// the user can compare. Parsing also accepts lower case and text without colons.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    pub fn of_certificate(der: &[u8]) -> Self {
        let mut bytes = [0; 32];
        bytes.copy_from_slice(digest(&SHA256, der).as_ref());
        Self(bytes)
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(":")?;
            }
            write!(f, "{byte:02X}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a fingerprint is 64 hexadecimal digits")]
pub struct InvalidFingerprint;

impl FromStr for Fingerprint {
    type Err = InvalidFingerprint;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut bytes = [0; 32];
        let mut count = 0;
        for digit in text.trim().chars().filter(|c| *c != ':') {
            let value = digit.to_digit(16).ok_or(InvalidFingerprint)?;
            let slot = bytes.get_mut(count / 2).ok_or(InvalidFingerprint)?;
            *slot = *slot * 16 + value as u8;
            count += 1;
        }
        if count == 64 {
            Ok(Self(bytes))
        } else {
            Err(InvalidFingerprint)
        }
    }
}

/// Connects once and returns the fingerprint of the certificate the server shows.
///
/// The handshake is then broken off, so no request leaves the device. Show the value to the user,
/// and put it in [`ClientConfig::pin`] only after they confirmed it.
pub async fn presented_fingerprint(
    url: &str,
    timeouts: Timeouts,
    use_env_proxy: bool,
) -> Result<Fingerprint, NetError> {
    let url = parse_url(url)?;
    if url.scheme() != "https" {
        return Err(NetError::new(ErrorKind::Unsupported, "not an https URL"));
    }
    let provider = provider();
    let check = Arc::new(Recorder {
        provider: provider.clone(),
        seen: Mutex::new(None),
    });
    let config = ClientConfig {
        timeouts,
        use_env_proxy,
        ..ClientConfig::new("certificate-check")
    };
    let client = build_client(&config, tls_config(provider, check.clone())?)?;
    // Only the origin: this request never gets past the handshake, but it needs no more anyway.
    let origin = Url::parse(&url.origin().ascii_serialization())
        .map_err(|_| NetError::new(ErrorKind::Unsupported, "invalid URL"))?;
    let end = instant_after(timeouts.total.min(timeouts.connect));
    let result = tokio::time::timeout_at(end, client.get(origin).send()).await;
    let seen = *check.seen.lock().unwrap_or_else(PoisonError::into_inner);
    match (seen, result) {
        (Some(fingerprint), _) => Ok(fingerprint),
        (None, Err(elapsed)) => Err(timed_out(elapsed)),
        (None, Ok(Err(error))) => Err(NetError::from_reqwest(&error)),
        (None, Ok(Ok(_))) => Err(NetError::new(ErrorKind::Tls, "no certificate was shown")),
    }
}

/// `ring` instead of aws-lc, whose larger C build is the harder one for mobile targets (TD-011).
///
/// rustls marks it deprecated since 0.23.48 only because it has no post-quantum key exchange.
/// This function is the one place to change when that starts to matter.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// A reqwest client that trusts what `config` says and leaves redirects and retries to us.
pub(crate) fn client_for(config: &ClientConfig) -> Result<reqwest::Client, NetError> {
    let provider = provider();
    let verifier: Arc<dyn ServerCertVerifier> = match config.pin {
        Some(pin) => Arc::new(Pinned {
            provider: provider.clone(),
            pin,
        }),
        None => Arc::new(
            rustls_platform_verifier::Verifier::new(provider.clone())
                .map_err(|_| NetError::new(ErrorKind::Tls, "no system certificate store"))?,
        ),
    };
    build_client(config, tls_config(provider, verifier)?)
}

fn tls_config(
    provider: Arc<CryptoProvider>,
    verifier: Arc<dyn ServerCertVerifier>,
) -> Result<rustls::ClientConfig, NetError> {
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| NetError::new(ErrorKind::Tls, "TLS set-up"))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth())
}

fn build_client(
    config: &ClientConfig,
    tls: rustls::ClientConfig,
) -> Result<reqwest::Client, NetError> {
    let mut builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .user_agent(&config.user_agent)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .referer(false)
        .http1_only()
        .connect_timeout(config.timeouts.connect)
        .pool_max_idle_per_host(config.max_connections_per_host.max(1));
    if !config.use_env_proxy {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|_| NetError::new(ErrorKind::Unsupported, "HTTP client set-up"))
}

/// Trusts exactly one certificate, whatever its name, issuer or dates say: the user confirmed it.
#[derive(Debug)]
struct Pinned {
    provider: Arc<CryptoProvider>,
    pin: Fingerprint,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if Fingerprint::of_certificate(end_entity) == self.pin {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }

    // A certificate is public, so the server must also prove that it holds the key.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Notes the certificate and refuses it.
#[derive(Debug)]
struct Recorder {
    provider: Arc<CryptoProvider>,
    seen: Mutex<Option<Fingerprint>>,
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Fingerprint::of_certificate(end_entity));
        Err(CertificateError::ApplicationVerificationFailure.into())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(CertificateError::ApplicationVerificationFailure.into())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(CertificateError::ApplicationVerificationFailure.into())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_round_trip() {
        let print = Fingerprint::of_certificate(b"abc");
        let shown = print.to_string();
        assert!(shown.starts_with("BA:78:16:BF") && shown.len() == 95);
        assert_eq!(shown.parse(), Ok(print));
        let bare = shown.replace(':', "").to_lowercase();
        assert_eq!(bare.parse(), Ok(print));
        for bad in ["", "BA:78", &shown[1..], &format!("{shown}00"), "zz"] {
            assert_eq!(bad.parse::<Fingerprint>(), Err(InvalidFingerprint));
        }
    }
}
