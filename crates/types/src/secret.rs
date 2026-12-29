//! Values that must not leak, and text with the private parts taken out.

use std::fmt;

use zeroize::{Zeroize, ZeroizeOnDrop};

/// A password, token or API key.
///
/// The memory is overwritten on drop. There is deliberately no `Display`, `Serialize`,
/// `Deserialize` or comparison, and `Debug` shows nothing, not even the length:
///
/// ```compile_fail
/// println!("{}", rove_types::Secret::new("x".to_owned()));
/// ```
/// ```compile_fail
/// serde_json::to_string(&rove_types::Secret::new("x".to_owned()));
/// ```
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    /// Takes ownership, so that the caller keeps no second copy.
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// The only way to read the value. Keep the borrow short and never log it.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for Secret {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl ZeroizeOnDrop for Secret {}

const HIDDEN: &str = "[redacted]";
const HOST: &str = "[host]";

/// Text that is safe to log: hosts, user names and query values are gone.
///
/// It can only be made by a constructor that removes them, so a function that takes `Redacted`
/// cannot be handed a raw URL.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Redacted(String);

impl Redacted {
    /// Keeps the scheme and path of an HTTP URL. Drops user info, host, port, query and fragment.
    /// Everything else is hidden whole.
    pub fn url(url: &str) -> Self {
        let Some((scheme, rest)) = url.split_once("://") else {
            return Self(HIDDEN.to_owned());
        };
        // Anything else before "://" may be part of a password.
        if !["http", "https"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known))
        {
            return Self(HIDDEN.to_owned());
        }
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let path = match rest.find(['/', '\\']) {
            // An '@' here means a password held an unescaped slash, so the "path" is not one.
            Some(at) if rest[at..].contains('@') => "/[redacted]",
            Some(at) => &rest[at..],
            None => "",
        };
        Self(format!("{scheme}://{HOST}{path}"))
    }

    /// Hides a host name completely.
    pub fn host(_host: &str) -> Self {
        Self(HOST.to_owned())
    }

    /// Keeps parameter names and hides every value. A part without `=` is hidden whole.
    pub fn query(query: &str) -> Self {
        let query = query.strip_prefix('?').unwrap_or(query);
        if query.is_empty() {
            return Self::default();
        }
        let parts: Vec<String> = query.split('&').map(hide_value).collect();
        Self(parts.join("&"))
    }

    /// Scrubs a free-text message, such as one from an HTTP library.
    ///
    /// Removes URLs' private parts, the value of every `name=value`, and the word after `Bearer` or
    /// `Basic`. A bare host name or password in a sentence cannot be recognised, so callers must
    /// not put one there.
    pub fn text(message: &str) -> Self {
        let mut out = String::with_capacity(message.len());
        let mut hide_next = false;
        for word in message.split_whitespace() {
            if !out.is_empty() {
                out.push(' ');
            }
            if hide_next {
                out.push_str(HIDDEN);
                hide_next = false;
                continue;
            }
            let bare = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            hide_next = bare.eq_ignore_ascii_case("bearer") || bare.eq_ignore_ascii_case("basic");
            match word.find("://") {
                Some(at) => {
                    let is_scheme =
                        |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
                    let scheme = word[..at].trim_end_matches(is_scheme).len();
                    // Text before the scheme may be `url=` or a quote; keep it only if harmless.
                    let lead = &word[..scheme];
                    out.push_str(if lead.contains(['=', '@', '&']) {
                        HIDDEN
                    } else {
                        lead
                    });
                    out.push_str(Self::url(&word[scheme..]).as_str());
                }
                None if word.contains(['=', '@']) => out.push_str(&hide_value(word)),
                None => out.push_str(word),
            }
        }
        Self(out)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn hide_value(part: &str) -> String {
    match part.split_once('=') {
        Some((name, _)) if !name.contains(['@', '&', '?']) => format!("{name}={HIDDEN}"),
        _ => HIDDEN.to_owned(),
    }
}

impl fmt::Display for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANARY: &str = "canary-7f3a";

    #[test]
    fn secret_never_prints() {
        #[derive(Debug)]
        struct Login {
            #[allow(dead_code)]
            password: Secret,
        }
        let secret = Secret::new(CANARY.to_owned());
        assert_eq!(secret.expose(), CANARY);
        let login = Login {
            password: secret.clone(),
        };
        for shown in [
            format!("{secret:?}"),
            format!("{secret:#?}"),
            format!("{login:?}"),
            format!("{login:#?}"),
            format!("{:?}", Some(&secret)),
        ] {
            assert!(!shown.contains(CANARY) && !shown.contains("11"), "{shown}");
            assert!(shown.contains("[redacted]"));
        }
    }

    #[test]
    fn secret_memory_is_overwritten() {
        fn wipes_on_drop<T: ZeroizeOnDrop>() {}
        wipes_on_drop::<Secret>();
        let mut slot = std::mem::ManuallyDrop::new(Secret::new(CANARY.to_owned()));
        let (ptr, len) = (slot.0.as_ptr(), slot.0.len());
        // The same call that Drop makes, checked while the allocation is still alive.
        slot.0.zeroize();
        // SAFETY: `zeroize` clears the string without freeing or shrinking its buffer.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        assert!(bytes.iter().all(|b| *b == 0));
        drop(std::mem::ManuallyDrop::into_inner(slot));
    }

    #[test]
    fn urls_lose_private_parts() {
        let shown = |url| Redacted::url(url).as_str().to_owned();
        assert_eq!(
            shown("https://me:canary@music.example.org:4533/rest/ping.view?u=me&t=canary#x"),
            "https://[host]/rest/ping.view"
        );
        assert_eq!(shown("http://10.0.0.2"), "http://[host]");
        assert_eq!(shown("http://host?p=canary"), "http://[host]");
        assert_eq!(
            shown("https://me:can/ary@host/rest"),
            "https://[host]/[redacted]"
        );
        assert_eq!(shown("not a url canary"), "[redacted]");
        assert_eq!(shown("canary @://x"), "[redacted]");
    }

    #[test]
    fn queries_and_hosts_are_hidden() {
        assert_eq!(
            Redacted::query("?u=me&t=canary&f=json").as_str(),
            "u=[redacted]&t=[redacted]&f=[redacted]"
        );
        assert_eq!(Redacted::query("canary").as_str(), "[redacted]");
        assert_eq!(Redacted::query("").as_str(), "");
        assert_eq!(Redacted::host("music.example.org").as_str(), "[host]");
    }

    #[test]
    fn free_text_is_scrubbed() {
        let messages = [
            "error sending request for url (https://u:canary@h.example/rest/x?p=canary)",
            "got url=\"https://h.example/a?t=canary\" back",
            "header Authorization: Bearer canary",
            "bad p=canary&u=canary",
            "login canary@example.org failed",
            "x=canary://y",
        ];
        for message in messages {
            let text = Redacted::text(message);
            assert!(!text.as_str().contains("canary"), "{text}");
            assert!(!text.as_str().contains("example"), "{text}");
        }
        assert_eq!(
            Redacted::text("status 502 from proxy").as_str(),
            "status 502 from proxy"
        );
        assert_eq!(
            Redacted::text("failed (https://h/rest/ping) twice").as_str(),
            "failed (https://[host]/rest/ping) twice"
        );
    }
}
