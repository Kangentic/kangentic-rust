//! What a pane does when a server asks the browser for a client certificate. A certificate says who the user is, so
//! only the user picks one, in the browser's own box.

use crate::{PermissionKind, PermissionRequest};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateAnswer {
    /// The browser shows its box with the certificates that fit.
    Ask,
    /// The server gets none, and answers as it does to somebody who has none.
    GoOnWithout,
}

/// `may_ask` says whether somebody is there to answer the box. It is called only when there is something to pick.
#[must_use]
pub fn certificate_answer(has_fitting: bool, may_ask: impl FnOnce() -> bool) -> CertificateAnswer {
    if has_fitting && may_ask() {
        CertificateAnswer::Ask
    } else {
        CertificateAnswer::GoOnWithout
    }
}

impl PermissionRequest {
    /// Asks whether the box for a certificate may show, for a server that wants one.
    #[must_use]
    pub fn certificate_box(host: &str, port: i32) -> Self {
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        Self {
            url: format!("https://{host}:{port}/"),
            kind: PermissionKind::CertificateBox,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_is_asked_when_a_certificate_fits_and_somebody_is_there() {
        assert_eq!(certificate_answer(true, || true), CertificateAnswer::Ask);
        assert_eq!(
            certificate_answer(true, || false),
            CertificateAnswer::GoOnWithout
        );
    }

    #[test]
    fn nobody_is_asked_when_no_certificate_fits() {
        let answer = certificate_answer(false, || unreachable!("there is nothing to pick"));
        assert_eq!(answer, CertificateAnswer::GoOnWithout);
    }

    #[test]
    fn names_the_server_that_wants_one() {
        let url = |host| PermissionRequest::certificate_box(host, 8443).url;
        assert_eq!(url("example.com"), "https://example.com:8443/");
        assert_eq!(url("::1"), "https://[::1]:8443/");
        assert_eq!(url("[::1]"), "https://[::1]:8443/");
    }
}
