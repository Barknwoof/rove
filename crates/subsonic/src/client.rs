//! Requests, the sign-in and what the server's answers mean.

use std::sync::{Mutex, MutexGuard, PoisonError};

use rove_net::{Body, ClientConfig, HttpClient, NetError, Request};
use rove_provider::{Capabilities, ErrorKind, ProviderError};
use rove_types::Capability;

use crate::auth::Login;
use crate::wire::{Envelope, Extension, Reply};

/// The oldest version of the API with the salted sign-in. Everything Rove calls exists in it, and a
/// server refuses a client that names a newer version than its own.
const API_VERSION: &str = "1.13.0";
const CLIENT_NAME: &str = "Rove";
/// More than any error takes.
const MAX_ERROR_BYTES: usize = 64 * 1024;

#[derive(Debug)]
pub(crate) struct Client {
    http: HttpClient,
    /// Ends in `/rest/`.
    base: String,
    login: Login,
    state: Mutex<State>,
    /// Held while signing in, so that requests that start together send a wrong password once.
    signing_in: tokio::sync::Mutex<()>,
}

#[derive(Clone, Debug)]
enum State {
    New,
    Ready(Server),
    /// The server refused the login. Servers limit failed sign-ins, so nobody asks again by himself.
    Refused(ProviderError),
}

/// What the server said about itself.
#[derive(Clone, Debug, Default)]
pub(crate) struct Server {
    pub capabilities: Capabilities,
    pub open_subsonic: bool,
}

/// How parameters travel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Form,
    Address,
}

pub(crate) type Parameters<'a> = &'a [(&'a str, &'a str)];

impl Client {
    pub(crate) fn new(url: &str, login: Login, http: ClientConfig) -> Result<Self, ProviderError> {
        let url = url.trim();
        if url.contains(['?', '#']) {
            let kind = ErrorKind::Unsupported;
            return Err(ProviderError::new(kind, "the address has a query"));
        }
        let base = format!("{}/rest/", url.trim_end_matches('/'));
        Request::get(&base).map_err(from_net)?;
        Ok(Self {
            http: HttpClient::new(http).map_err(from_net)?,
            base,
            login,
            state: Mutex::new(State::New),
            signing_in: tokio::sync::Mutex::new(()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The server, after a sign-in if there was none yet.
    pub(crate) async fn server(&self) -> Result<Server, ProviderError> {
        if let Some(known) = self.known() {
            return known;
        }
        let _guard = self.signing_in.lock().await;
        match self.known() {
            Some(known) => known,
            None => self.sign_in().await,
        }
    }

    /// The name of the account. A key does not tell it.
    pub(crate) fn user(&self) -> Option<&str> {
        match &self.login {
            Login::Password { user, .. } => Some(user),
            Login::ApiKey(_) => None,
        }
    }

    pub(crate) async fn method(&self) -> Result<Method, ProviderError> {
        let form = supports_form(&self.server().await?.capabilities.extensions);
        Ok(if form { Method::Form } else { Method::Address })
    }

    fn known(&self) -> Option<Result<Server, ProviderError>> {
        match &*self.state() {
            State::New => None,
            State::Ready(server) => Some(Ok(server.clone())),
            State::Refused(error) => Some(Err(error.clone())),
        }
    }

    /// Signs in even if the login was refused before.
    pub(crate) async fn probe(&self) -> Result<Capabilities, ProviderError> {
        let _guard = self.signing_in.lock().await;
        Ok(self.sign_in().await?.capabilities)
    }

    /// The extensions come first and without a login. So the login already travels in a form, and not
    /// in an address that ends up in the log of a proxy, if the server can take it.
    async fn sign_in(&self) -> Result<Server, ProviderError> {
        const EXTENSIONS: &str = "getOpenSubsonicExtensions";
        let public = self.request(EXTENSIONS, &[], None)?;
        let public = extensions_or_none(self.fetch(public).await)?;

        let form = supports_form(public.as_deref().unwrap_or_default());
        let ping = self.request("ping", &[], Some(form))?;
        let ping = self.noted(self.fetch(ping).await)?;
        let extensions = match public {
            Some(extensions) => extensions,
            // Against the specification, some servers want a login for this as well.
            None if ping.open_subsonic => {
                let again = self.request(EXTENSIONS, &[], Some(false))?;
                extensions_or_none(self.fetch(again).await)?.unwrap_or_default()
            }
            None => Vec::new(),
        };
        let server = Server {
            capabilities: Capabilities {
                server: product(&ping),
                extensions,
            },
            open_subsonic: ping.open_subsonic,
        };
        *self.state() = State::Ready(server.clone());
        Ok(server)
    }

    /// Calls an endpoint that only reads, or sets something to a value. It may be repeated.
    pub(crate) async fn call(
        &self,
        endpoint: &str,
        parameters: Parameters<'_>,
    ) -> Result<Reply, ProviderError> {
        self.call_with(endpoint, parameters, |request| request)
            .await
    }

    pub(crate) async fn call_with(
        &self,
        endpoint: &str,
        parameters: Parameters<'_>,
        adjust: impl FnOnce(Request) -> Request,
    ) -> Result<Reply, ProviderError> {
        let form = supports_form(&self.server().await?.capabilities.extensions);
        let request = adjust(self.request(endpoint, parameters, Some(form))?);
        self.noted(self.fetch(request).await)
    }

    /// Calls an endpoint that does something else when it is called twice. It is never repeated.
    ///
    /// Of the errors, `Offline` says that the server did not get it, and `Timeout` that it may have.
    pub(crate) async fn add(
        &self,
        endpoint: &str,
        parameters: Parameters<'_>,
    ) -> Result<Reply, ProviderError> {
        let form = supports_form(&self.server().await?.capabilities.extensions);
        let request = self.request(endpoint, parameters, Some(form))?.once();
        let answer = self.http.send(request).await.map_err(|mut error| {
            error.kind = match (error.kind, error.unsent) {
                (ErrorKind::Timeout, true) => ErrorKind::Offline,
                (ErrorKind::Offline | ErrorKind::Tls, false) => ErrorKind::Timeout,
                (kind, _) => kind,
            };
            from_net(error)
        });
        self.noted(answer.and_then(|answer| understand(answer.body(), answer.left_origin())))
    }

    /// Opens a file. A server reports an error here as an ordinary answer with status 200.
    pub(crate) async fn open(
        &self,
        endpoint: &str,
        parameters: Parameters<'_>,
        adjust: impl FnOnce(Request) -> Request,
    ) -> Result<Body, ProviderError> {
        let form = supports_form(&self.server().await?.capabilities.extensions);
        let request = adjust(self.request(endpoint, parameters, Some(form))?);
        let result = match self.http.open(request).await {
            Ok(body) if is_message(body.content_type()) => Err(read_error(body).await),
            Ok(body) => Ok(body),
            Err(error) => Err(from_net(error)),
        };
        self.noted(result)
    }

    /// `login` is `None` for a request without one, and tells whether to send it in a form.
    fn request(
        &self,
        endpoint: &str,
        parameters: Parameters<'_>,
        login: Option<bool>,
    ) -> Result<Request, ProviderError> {
        let url = format!("{}{endpoint}.view", self.base);
        let form = login == Some(true);
        let request = if form {
            Request::post_form(&url).map(Request::idempotent)
        } else {
            Request::get(&url)
        };
        let common = [("v", API_VERSION), ("c", CLIENT_NAME), ("f", "json")];
        let all = common.iter().chain(parameters);
        let request = all.fold(request.map_err(from_net)?, |request, (name, value)| {
            if form {
                request.form(name, *value)
            } else {
                request.query(name, *value)
            }
        });
        match login {
            Some(form) => self.login.sign(request, form),
            None => Ok(request),
        }
    }

    async fn fetch(&self, request: Request) -> Result<Reply, ProviderError> {
        let answer = self.http.send(request).await.map_err(from_net)?;
        understand(answer.body(), answer.left_origin())
    }

    /// Remembers a refused login.
    fn noted<T>(&self, result: Result<T, ProviderError>) -> Result<T, ProviderError> {
        if let Err(error) = &result
            && error.kind == ErrorKind::AuthRejected
        {
            *self.state() = State::Refused(error.clone());
        }
        result
    }
}

pub(crate) fn from_net(error: NetError) -> ProviderError {
    ProviderError {
        kind: error.kind,
        retry_after: error.retry_after,
        detail: error.detail,
    }
}

pub(crate) fn bad(detail: &str) -> ProviderError {
    ProviderError::new(ErrorKind::BadResponse, detail)
}

/// The answer, or the error that it reports.
fn understand(body: &[u8], left_origin: bool) -> Result<Reply, ProviderError> {
    // The message of serde_json quotes the answer, so it is dropped.
    let envelope: Envelope =
        serde_json::from_slice(body).map_err(|_| bad("not an answer of the Subsonic API"))?;
    let reply = envelope.reply;
    if reply.status.as_deref() == Some("ok") {
        return Ok(reply);
    }
    let code = reply.error.and_then(|error| error.code).unwrap_or(0);
    let kind = match code {
        // The login was left out, because the address led to another server.
        10 | 40..=44 if left_origin => {
            return Err(bad("the address redirects to another one"));
        }
        // A missing parameter can only be a sign-in that the server does not know.
        10 | 20 | 30 | 41..=43 => ErrorKind::Unsupported,
        40 | 44 => ErrorKind::AuthRejected,
        50 | 60 => ErrorKind::NotPermitted,
        70 => ErrorKind::NotFound,
        _ => ErrorKind::ServerFault,
    };
    Err(ProviderError::new(kind, &format!("error code {code}")))
}

/// Extensions, or `None` if the server does not know the question.
fn extensions_or_none(
    answer: Result<Reply, ProviderError>,
) -> Result<Option<Vec<Capability>>, ProviderError> {
    let named = |extension: Extension| {
        Some(Capability {
            name: extension.name?.into(),
            versions: extension.versions,
        })
    };
    match answer {
        Ok(reply) => Ok(reply
            .open_subsonic_extensions
            .map(|all| all.into_iter().filter_map(named).collect())),
        // Here the server was not reached or wants a pause, so a login would not get further.
        Err(error)
            if matches!(
                error.kind,
                ErrorKind::Offline
                    | ErrorKind::Timeout
                    | ErrorKind::Tls
                    | ErrorKind::RateLimited
                    | ErrorKind::Cancelled
            ) =>
        {
            Err(error)
        }
        Err(_) => Ok(None),
    }
}

fn supports_form(extensions: &[Capability]) -> bool {
    extensions
        .iter()
        .any(|extension| &*extension.name == "formPost" && extension.versions.contains(&1))
}

/// Product and version for display, cut to a sane length.
fn product(reply: &Reply) -> Option<String> {
    let mut text = reply.product.clone()?;
    if let Some(version) = &reply.server_version {
        text = format!("{text} {version}");
    }
    Some(text.chars().take(100).collect())
}

/// Whether this is a text for the client instead of music or an image.
fn is_message(content_type: Option<&str>) -> bool {
    let Some(kind) = content_type else {
        return false;
    };
    let kind = kind.split(';').next().unwrap_or_default().trim();
    let kind = kind.to_ascii_lowercase();
    kind.starts_with("text/") || ["application/json", "application/xml"].contains(&&*kind)
}

async fn read_error(mut body: Body) -> ProviderError {
    let left_origin = body.left_origin();
    let mut text = Vec::new();
    let mut buf = [0; 4096];
    while text.len() < MAX_ERROR_BYTES {
        match body.read(&mut buf).await {
            Ok(0) => break,
            Ok(count) => text.extend_from_slice(&buf[..count]),
            Err(error) => return from_net(error),
        }
    }
    match understand(&text, left_origin) {
        Ok(_) => bad("a message instead of a file"),
        Err(error) => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(json: &str, left_origin: bool) -> Option<ErrorKind> {
        let answer = understand(json.as_bytes(), left_origin);
        answer.err().map(|error| error.kind)
    }

    fn failed(code: &str) -> String {
        format!(
            r#"{{"subsonic-response":{{"status":"failed","error":{{"code":{code},"message":"canary"}}}}}}"#
        )
    }

    #[test]
    fn error_codes_get_their_kind_and_lose_their_message() {
        for (code, expected) in [
            ("0", ErrorKind::ServerFault),
            ("10", ErrorKind::Unsupported),
            ("30", ErrorKind::Unsupported),
            ("40", ErrorKind::AuthRejected),
            ("\"40\"", ErrorKind::AuthRejected),
            ("41", ErrorKind::Unsupported),
            ("44", ErrorKind::AuthRejected),
            ("50", ErrorKind::NotPermitted),
            ("70", ErrorKind::NotFound),
            ("999", ErrorKind::ServerFault),
        ] {
            assert_eq!(kind(&failed(code), false), Some(expected), "{code}");
        }
        let error = understand(failed("40").as_bytes(), false).err();
        assert!(!format!("{error:?}").contains("canary"));
        // Without the login that the redirect removed, a refusal says nothing about the password.
        assert_eq!(kind(&failed("40"), true), Some(ErrorKind::BadResponse));
    }

    #[test]
    fn other_pages_are_not_answers() {
        for body in ["", "<html>", "[]", "{}", r#"{"subsonic-response":7}"#] {
            assert_eq!(kind(body, false), Some(ErrorKind::BadResponse), "{body}");
        }
        assert_eq!(
            kind(r#"{"subsonic-response":{"status":"ok"}}"#, false),
            None
        );
    }

    #[test]
    fn music_is_told_from_messages() {
        assert!(is_message(Some("application/json; charset=utf-8")));
        assert!(is_message(Some("Text/XML")));
        assert!(!is_message(Some("audio/flac")) && !is_message(None));
    }
}
