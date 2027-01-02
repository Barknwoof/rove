use std::fmt;

use reqwest::header::{
    AUTHORIZATION, CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, IF_RANGE,
    PROXY_AUTHORIZATION, RANGE,
};
use reqwest::{Method, Url};
use ring::digest::{Context, SHA256};
use rove_types::{ErrorKind, Redacted, Secret};
use url::form_urlencoded;

use crate::error::NetError;

/// One GET or form POST.
///
/// Values given as [`Secret`] never appear in logs, errors or `Debug`, and are never sent to another
/// origin by a redirect. Do not put a secret in the URL or in a plain value.
#[derive(Clone)]
pub struct Request {
    method: Method,
    url: Url,
    query: Vec<(String, Value)>,
    form: Vec<(String, Value)>,
    headers: Vec<(String, Value)>,
    range: Option<(u64, Option<u64>)>,
    max_bytes: Option<u64>,
    idempotent: bool,
    /// Whether it may take the answer of an equal request that runs already.
    shared: bool,
}

#[derive(Clone)]
enum Value {
    Plain(String),
    Secret(Secret),
    /// Secret, and different in every request.
    Volatile(Secret),
}

impl Value {
    fn text(&self) -> &str {
        match self {
            Self::Plain(text) => text,
            Self::Secret(secret) | Self::Volatile(secret) => secret.expose(),
        }
    }
}

impl Request {
    /// A GET. The URL must be http or https and hold no user name or password.
    pub fn get(url: &str) -> Result<Self, NetError> {
        Self::new(Method::GET, url)
    }

    /// A form POST. Not retried and not shared, unless [`Self::idempotent`] is called.
    pub fn post_form(url: &str) -> Result<Self, NetError> {
        Self::new(Method::POST, url)
    }

    fn new(method: Method, url: &str) -> Result<Self, NetError> {
        Ok(Self {
            idempotent: method == Method::GET,
            shared: method == Method::GET,
            method,
            url: parse_url(url)?,
            query: Vec::new(),
            form: Vec::new(),
            headers: Vec::new(),
            range: None,
            max_bytes: None,
        })
    }

    #[must_use]
    pub fn query(mut self, name: &str, value: impl Into<String>) -> Self {
        self.query.push((name.into(), Value::Plain(value.into())));
        self
    }

    #[must_use]
    pub fn secret_query(mut self, name: &str, value: Secret) -> Self {
        self.query.push((name.into(), Value::Secret(value)));
        self
    }

    /// A secret that differs in every request, such as a Subsonic salt or salted token. It is left
    /// out when two requests are compared for sharing, so another field must name the account.
    #[must_use]
    pub fn volatile_query(mut self, name: &str, value: Secret) -> Self {
        self.query.push((name.into(), Value::Volatile(value)));
        self
    }

    /// A form field. Only sent by a form POST.
    #[must_use]
    pub fn form(mut self, name: &str, value: impl Into<String>) -> Self {
        self.form.push((name.into(), Value::Plain(value.into())));
        self
    }

    #[must_use]
    pub fn secret_form(mut self, name: &str, value: Secret) -> Self {
        self.form.push((name.into(), Value::Secret(value)));
        self
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), Value::Plain(value.into())));
        self
    }

    /// The whole value is secret, for example `Bearer ...`.
    #[must_use]
    pub fn secret_header(mut self, name: &str, value: Secret) -> Self {
        self.headers.push((name.into(), Value::Secret(value)));
        self
    }

    /// Asks for the bytes from `start` to `last`, both included, or to the end.
    ///
    /// The server may ignore this and send everything. [`crate::Body::start`] tells what came.
    #[must_use]
    pub fn range(mut self, start: u64, last: Option<u64>) -> Self {
        self.range = Some((start, last));
        self
    }

    /// Makes a range apply only while the file still has this `ETag`. Otherwise all of it comes.
    #[must_use]
    pub fn if_range(self, etag: &str) -> Self {
        self.header(IF_RANGE.as_str(), etag)
    }

    /// Overrides [`crate::ClientConfig::max_body_bytes`]. Streams have no limit without this.
    #[must_use]
    pub fn max_bytes(mut self, limit: u64) -> Self {
        self.max_bytes = Some(limit);
        self
    }

    /// Promises that sending this POST twice does no harm, so it may be retried. Meant for reads
    /// that use a form only to keep credentials out of the URL.
    #[must_use]
    pub fn idempotent(mut self) -> Self {
        self.idempotent = true;
        self
    }

    /// For a GET that changes something which must not happen twice. It is neither retried nor shared.
    #[must_use]
    pub fn once(mut self) -> Self {
        self.idempotent = false;
        self.shared = false;
        self
    }

    /// For a GET whose answer must not be older than this call, such as a list that was just changed. It is not shared.
    #[must_use]
    pub fn fresh(mut self) -> Self {
        self.shared = false;
        self
    }

    pub(crate) fn is_idempotent(&self) -> bool {
        self.idempotent
    }

    pub(crate) fn is_shared(&self) -> bool {
        self.shared
    }

    pub(crate) fn asked_range(&self) -> Option<(u64, Option<u64>)> {
        self.range
    }

    pub(crate) fn body_limit(&self) -> Option<u64> {
        self.max_bytes
    }

    fn fields(&self) -> impl Iterator<Item = &(String, Value)> {
        self.query.iter().chain(&self.form).chain(&self.headers)
    }

    /// Whether `text` holds any secret of this request.
    pub(crate) fn leaks_into(&self, text: &str) -> bool {
        self.fields().any(|(_, value)| {
            !matches!(value, Value::Plain(_)) && {
                let secret = value.text();
                // `Bearer x` leaks when `x` alone shows up.
                let bare = secret.rsplit(' ').next().unwrap_or(secret);
                !bare.is_empty() && text.contains(bare)
            }
        })
    }

    /// The same for requests that would get the same answer. A digest, so that it holds no secret.
    pub(crate) fn identity(&self) -> [u8; 32] {
        let mut context = Context::new(&SHA256);
        let mut add = |part: &str| {
            context.update(&(part.len() as u64).to_le_bytes());
            context.update(part.as_bytes());
        };
        add(self.method.as_str());
        add(self.url.as_str());
        add(&format!("{:?} {:?}", self.range, self.max_bytes));
        for (group, fields) in [("q", &self.query), ("f", &self.form), ("h", &self.headers)] {
            for (name, value) in fields {
                add(group);
                add(name);
                match value {
                    Value::Volatile(_) => add("volatile"),
                    Value::Plain(text) => {
                        add("plain");
                        add(text);
                    }
                    Value::Secret(secret) => {
                        add("secret");
                        add(secret.expose());
                    }
                }
            }
        }
        let mut identity = [0; 32];
        identity.copy_from_slice(context.finish().as_ref());
        identity
    }

    /// Builds what goes over the wire first.
    pub(crate) fn prepare(&self) -> Result<Hop, NetError> {
        let invalid = || NetError::new(ErrorKind::Unsupported, "invalid header");
        let mut url = self.url.clone();
        if !self.query.is_empty() {
            let pairs = self.query.iter().map(|(name, value)| (name, value.text()));
            url.query_pairs_mut().extend_pairs(pairs);
        }
        let mut headers = HeaderMap::new();
        let mut private = vec![AUTHORIZATION, COOKIE, PROXY_AUTHORIZATION];
        for (name, value) in &self.headers {
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid())?;
            let mut text = HeaderValue::from_str(value.text()).map_err(|_| invalid())?;
            if !matches!(value, Value::Plain(_)) {
                text.set_sensitive(true);
                private.push(name.clone());
            }
            headers.append(name, text);
        }
        if let Some((start, last)) = self.range {
            let last = last.map(|last| last.to_string()).unwrap_or_default();
            let range = HeaderValue::from_str(&format!("bytes={start}-{last}"));
            headers.insert(RANGE, range.map_err(|_| invalid())?);
        }
        let body = (self.method == Method::POST).then(|| {
            let kind = HeaderValue::from_static("application/x-www-form-urlencoded");
            headers.insert(CONTENT_TYPE, kind);
            form_urlencoded::Serializer::new(String::new())
                .extend_pairs(self.form.iter().map(|(name, value)| (name, value.text())))
                .finish()
        });
        Ok(Hop {
            method: self.method.clone(),
            url,
            headers,
            private,
            body,
            crossed: false,
        })
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &Redacted::url(self.url.as_str()))
            .field("range", &self.range)
            .finish_non_exhaustive()
    }
}

/// What is sent to one address. Each redirect changes it.
pub(crate) struct Hop {
    pub(crate) method: Method,
    pub(crate) url: Url,
    pub(crate) headers: HeaderMap,
    /// Headers that must not leave the first origin.
    pub(crate) private: Vec<HeaderName>,
    pub(crate) body: Option<String>,
    /// A redirect led to another origin. Stays true even if a later one leads back.
    pub(crate) crossed: bool,
}

pub(crate) fn parse_url(url: &str) -> Result<Url, NetError> {
    let invalid = |why| NetError::new(ErrorKind::Unsupported, why);
    let mut url = Url::parse(url).map_err(|_| invalid("invalid URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("not an http or https URL"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("the URL holds a user name or password"));
    }
    url.set_fragment(None);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(text: &str) -> Secret {
        Secret::new(text.to_owned())
    }

    #[test]
    fn identity_covers_everything_but_volatile_values() {
        let base = || Request::get("http://h/rest/x").unwrap().query("u", "me");
        let id = |request: Request| request.identity();
        assert_eq!(id(base()), id(base()));
        assert_ne!(id(base()), id(base().query("id", "1")));
        assert_ne!(id(base()), id(base().header("id", "1")));
        assert_ne!(id(base()), id(base().range(0, None)));
        assert_ne!(
            id(base().secret_query("k", secret("a"))),
            id(base().secret_query("k", secret("b")))
        );
        assert_eq!(
            id(base().volatile_query("s", secret("a"))),
            id(base().volatile_query("s", secret("b")))
        );
        assert_ne!(id(base().query("a", "bc")), id(base().query("ab", "c")),);
    }

    #[test]
    fn bad_urls_and_headers_are_refused() {
        for url in ["", "/rest", "ftp://h/", "http://me:pw@h/", "http://me@h/"] {
            let error = Request::get(url).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Unsupported, "{url}");
            assert!(!format!("{error} {error:?}").contains("pw"));
        }
        let request = Request::get("http://h/").unwrap();
        assert!(request.clone().header("a b", "x").prepare().is_err());
        assert!(request.header("a", "x\r\nb: y").prepare().is_err());
    }

    #[test]
    fn values_are_escaped() {
        let hop = Request::post_form("http://h/x?v=1")
            .unwrap()
            .query("q", "a&b=c d")
            .secret_form("p", secret("ä&="))
            .prepare()
            .unwrap();
        assert_eq!(hop.url.as_str(), "http://h/x?v=1&q=a%26b%3Dc+d");
        assert_eq!(hop.body.as_deref(), Some("p=%C3%A4%26%3D"));
    }
}
