//! Following redirects without handing credentials to someone else.

use percent_encoding::percent_decode_str;
use reqwest::header::CONTENT_TYPE;
use reqwest::{Method, StatusCode, Url};
use rove_types::ErrorKind;

use crate::error::NetError;
use crate::request::{Hop, Request};

pub(crate) fn is_redirect(status: StatusCode) -> bool {
    matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
}

/// Points `hop` at the new address.
///
/// Another scheme, host or port is another origin. On the way there, private headers go, and so do
/// query values that the server copied from the request into `Location`.
pub(crate) fn follow(
    hop: &mut Hop,
    status: StatusCode,
    location: Option<&str>,
    request: &Request,
) -> Result<(), NetError> {
    let refuse = |kind, why| {
        let mut error = NetError::new(kind, why);
        error.status = Some(status.as_u16());
        Err(error)
    };
    let next = location.and_then(|location| hop.url.join(location).ok());
    let Some(mut next) = next.filter(|next| matches!(next.scheme(), "http" | "https")) else {
        return refuse(ErrorKind::BadResponse, "redirect without a usable address");
    };
    // Otherwise the HTTP library would turn these into an Authorization header.
    if next.set_username("").is_err() || next.set_password(None).is_err() {
        return refuse(ErrorKind::BadResponse, "redirect without a usable address");
    }
    next.set_fragment(None);
    if hop.url.scheme() == "https" && next.scheme() == "http" {
        return refuse(ErrorKind::Tls, "redirect from https to http");
    }

    if matches!(status.as_u16(), 301..=303) && hop.method == Method::POST {
        hop.method = Method::GET;
        hop.body = None;
        hop.headers.remove(CONTENT_TYPE);
    }
    hop.crossed |= next.origin() != hop.url.origin();
    if hop.crossed {
        if hop.body.is_some() {
            return refuse(
                ErrorKind::BadResponse,
                "redirect of a form to another origin",
            );
        }
        for name in &hop.private {
            hop.headers.remove(name);
        }
        remove_secret_values(&mut next, request);
        if leaks(next.as_str(), request) {
            return refuse(ErrorKind::BadResponse, "redirect with a credential in it");
        }
    }
    hop.url = next;
    Ok(())
}

fn remove_secret_values(url: &mut Url, request: &Request) {
    let is_secret = |value: &str| leaks(value, request);
    // An untouched query keeps its exact bytes, which signed addresses need.
    if !url.query_pairs().any(|(_, value)| is_secret(&value)) {
        return;
    }
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(_, value)| !is_secret(value))
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    url.set_query(None);
    if !kept.is_empty() {
        url.query_pairs_mut().extend_pairs(kept);
    }
}

/// Looks at the text as it is and with percent escapes undone.
pub(crate) fn leaks(text: &str, request: &Request) -> bool {
    request.leaks_into(text) || request.leaks_into(&percent_decode_str(text).decode_utf8_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rove_types::Secret;

    fn request() -> Request {
        let secret = |text: &str| Secret::new(text.to_owned());
        Request::get("https://a.example/x")
            .unwrap()
            .query("u", "me")
            .secret_query("t", secret("can ary/1"))
            .secret_header("X-Token", secret("Bearer canary2"))
            .header("Accept", "audio/*")
            .header("Cookie", "session")
    }

    fn go(to: &str) -> Result<Hop, NetError> {
        let request = request();
        let mut hop = request.prepare()?;
        follow(&mut hop, StatusCode::FOUND, Some(to), &request)?;
        Ok(hop)
    }

    #[test]
    fn same_origin_keeps_credentials() {
        let hop = go("/y?t=can+ary%2F1").unwrap();
        assert_eq!(hop.url.as_str(), "https://a.example/y?t=can+ary%2F1");
        assert_eq!(hop.headers.len(), 3);
        assert!(!hop.crossed);
    }

    #[test]
    fn other_origins_get_no_credentials() {
        for to in [
            "https://b.example/y?u=me&t=can+ary%2F1&sig=a%20b",
            "//b.example/y?u=me&t=can%20ary%2f1&sig=a+b",
            "https://a.example:444/y?u=me&x=canary2&sig=a+b",
            "https://me:pw@b.example/y?u=me&sig=a+b",
        ] {
            let hop = go(to).unwrap();
            assert!(hop.crossed);
            assert_eq!(hop.url.path(), "/y");
            assert!(hop.url.query().unwrap().starts_with("u=me&sig=a"), "{to}");
            assert!(hop.url.username().is_empty() && hop.url.password().is_none());
            assert_eq!(hop.headers.keys().collect::<Vec<_>>(), ["accept"]);
        }
        for to in [
            "https://b.example/canary2/y",
            "https://b.example/can%20ary%2F1",
            "https://b.example/?canary2",
            "https://canary2.example/",
        ] {
            assert_eq!(go(to).err().unwrap().kind, ErrorKind::BadResponse, "{to}");
        }
    }

    #[test]
    fn credentials_do_not_come_back() {
        let request = request();
        let mut hop = request.prepare().unwrap();
        for to in ["https://b.example/", "https://a.example/?t=can+ary%2F1"] {
            follow(&mut hop, StatusCode::FOUND, Some(to), &request).unwrap();
        }
        assert_eq!(hop.url.as_str(), "https://a.example/");
        assert_eq!(hop.headers.len(), 1);
    }

    #[test]
    fn unsafe_or_missing_targets_are_refused() {
        let kind = |to| go(to).err().unwrap().kind;
        assert_eq!(kind("http://a.example/x"), ErrorKind::Tls);
        assert_eq!(kind("file:///etc/passwd"), ErrorKind::BadResponse);
        let request = request();
        let mut hop = request.prepare().unwrap();
        assert!(follow(&mut hop, StatusCode::FOUND, None, &request).is_err());
    }

    #[test]
    fn forms_stay_with_their_origin() {
        let request = Request::post_form("https://a.example/x")
            .unwrap()
            .secret_form("p", Secret::new("canary".to_owned()));
        let go = |status, to| {
            let mut hop = request.prepare().unwrap();
            follow(&mut hop, status, Some(to), &request).map(|()| hop)
        };
        let kept = go(StatusCode::TEMPORARY_REDIRECT, "/y").unwrap();
        assert_eq!((kept.method, kept.body.is_some()), (Method::POST, true));
        assert!(go(StatusCode::TEMPORARY_REDIRECT, "https://b.example/").is_err());
        let changed = go(StatusCode::SEE_OTHER, "https://b.example/").unwrap();
        assert_eq!((changed.method, changed.body), (Method::GET, None));
    }
}
