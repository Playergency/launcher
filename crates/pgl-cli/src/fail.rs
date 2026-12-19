//! The one error type of the CLI: a message for the user.

use pgl_core::{Error, ErrorKind};

#[derive(Debug)]
pub struct Fail(pub String);

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Fail {
    pub fn new(msg: impl Into<String>) -> Self {
        Fail(msg.into())
    }
}

impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        // The friendly text; `Display` of `AuthError` adds the Xbox code where there is one.
        let text = match &e {
            Error::Auth(a) => a.to_string(),
            other => other.to_string(),
        };
        if e.kind() == ErrorKind::SignInAgain {
            let stop = if text.ends_with('.') { "" } else { "." };
            Fail(format!("{text}{stop} Run `pgl login`."))
        } else {
            Fail(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_again_message_punctuation() {
        // A text without a full stop gets one before the hint.
        let f = Fail::from(Error::Account("mode 644".into()));
        assert_eq!(
            f.0,
            "the saved login cannot be used – sign in again. Run `pgl login`."
        );
        // A text that has one keeps exactly one.
        let f = Fail::from(Error::Auth(pgl_core::AuthError::RefreshRejected));
        assert_eq!(
            f.0,
            "The saved login is no longer valid – sign in again. Run `pgl login`."
        );
        // Other kinds get no hint.
        assert_eq!(Fail::from(Error::Config("x".into())).0, "configuration: x");
    }
}
