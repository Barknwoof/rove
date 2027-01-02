use std::fmt::{self, Write};

use md5::{Digest, Md5};
use rove_net::Request;
use rove_provider::{ErrorKind, ProviderError};
use rove_types::Secret;

/// How the user signs in.
#[derive(Clone)]
pub enum Login {
    /// The password never leaves the device: each request carries a hash of it with a new salt.
    Password { user: String, password: Secret },
    /// For servers with the extension `apiKeyAuthentication`. The key names the account.
    ApiKey(Secret),
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Password { .. } => "Login::Password([redacted])",
            Self::ApiKey(_) => "Login::ApiKey([redacted])",
        })
    }
}

impl Login {
    /// Adds the login to a request, in the form if `form` is set and in the query otherwise.
    pub(crate) fn sign(&self, request: Request, form: bool) -> Result<Request, ProviderError> {
        let secret = |request: Request, name, value| {
            if form {
                request.secret_form(name, value)
            } else {
                request.secret_query(name, value)
            }
        };
        let (user, password) = match self {
            Self::ApiKey(key) => return Ok(secret(request, "apiKey", key.clone())),
            Self::Password { user, password } => (user, password),
        };
        let salt = new_salt()?;
        let token = Secret::new(token(password, &salt));
        let salt = Secret::new(salt);
        Ok(if form {
            let request = request.form("u", user);
            request.secret_form("t", token).secret_form("s", salt)
        } else {
            let request = request.query("u", user);
            request.volatile_query("t", token).volatile_query("s", salt)
        })
    }
}

fn new_salt() -> Result<String, ProviderError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| ProviderError::new(ErrorKind::Unsupported, "no random numbers"))?;
    Ok(hex(&bytes))
}

fn token(password: &Secret, salt: &str) -> String {
    let mut hash = Md5::new();
    hash.update(password.expose().as_bytes());
    hash.update(salt.as_bytes());
    hex(&hash.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of the Subsonic API documentation.
    #[test]
    fn the_token_is_the_documented_one() {
        let password = Secret::new("sesame".to_owned());
        assert_eq!(
            token(&password, "c19b2d"),
            "26719a1196d2a940705a59634eb18eab"
        );
    }

    #[test]
    fn every_salt_is_new_and_a_login_does_not_print() {
        assert_ne!(new_salt().ok(), new_salt().ok());
        let login = Login::Password {
            user: "canary-user".to_owned(),
            password: Secret::new("canary-password".to_owned()),
        };
        let key = Login::ApiKey(Secret::new("canary-key".to_owned()));
        assert!(!format!("{login:?} {key:?}").contains("canary"));
    }
}
