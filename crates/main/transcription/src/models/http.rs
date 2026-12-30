//! Gets a file over HTTP, and fails in Node's words.

use std::error::Error;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

use crate::engines::BoxFuture;
use crate::locks::lock;
use crate::node_error::{NodeError, network_code};

/// How long a server may say nothing. It limits each silence, not the whole download.
const SILENCE_LIMIT: Duration = Duration::from_secs(60);

/// One answer. Redirects are answers too: the downloader follows them itself.
pub struct HttpAnswer {
    pub status: u16,
    pub location: Option<String>,
    pub body: Box<dyn HttpBody>,
}

pub type NextBytes<'body> =
    Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, NodeError>> + Send + 'body>>;

/// The bytes of an answer, as they arrive.
pub trait HttpBody: Send {
    /// The next bytes, or `None` at the end.
    fn chunk(&mut self) -> NextBytes<'_>;
}

pub trait DownloadHttp: Send + Sync {
    fn get(&self, url: &str) -> BoxFuture<Result<HttpAnswer, NodeError>>;
}

/// The network. Like Node, it reads no proxy settings.
pub struct NodeHttp {
    silence_limit: Duration,
}

impl Default for NodeHttp {
    fn default() -> Self {
        Self::with_silence_limit(SILENCE_LIMIT)
    }
}

impl NodeHttp {
    pub fn with_silence_limit(silence_limit: Duration) -> Self {
        Self { silence_limit }
    }
}

impl DownloadHttp for NodeHttp {
    fn get(&self, url: &str) -> BoxFuture<Result<HttpAnswer, NodeError>> {
        let silence_limit = self.silence_limit;
        let url = url.to_owned();
        Box::pin(async move {
            let parsed = Url::parse(&url).map_err(|_| NodeError::invalid_url())?;
            let expected = if url.starts_with("http://") {
                "http"
            } else {
                "https"
            };
            if parsed.scheme() != expected {
                let message = format!(
                    "Protocol \"{}:\" not supported. Expected \"{expected}:\"",
                    parsed.scheme()
                );
                return Err(NodeError {
                    name: "TypeError",
                    ..NodeError::coded("ERR_INVALID_PROTOCOL", message)
                });
            }
            let lookup = Lookup::default();
            let place = Place {
                addresses: Arc::clone(&lookup.addresses),
                url: parsed.clone(),
                text: url,
            };
            let answer = client(lookup, silence_limit)
                .map_err(|error| place.failure(&error, "socket hang up"))?
                .get(parsed)
                .send()
                .await
                .map_err(|error| place.failure(&error, "socket hang up"))?;
            let location = answer.headers().get(reqwest::header::LOCATION);
            Ok(HttpAnswer {
                status: answer.status().as_u16(),
                location: location
                    .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned()),
                body: Box::new(NetworkBody { answer, place }),
            })
        })
    }
}

fn client(lookup: Lookup, silence_limit: Duration) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .http1_only()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(silence_limit)
        .read_timeout(silence_limit)
        .dns_resolver(Arc::new(lookup))
        .build()
}

struct NetworkBody {
    answer: reqwest::Response,
    place: Place,
}

impl HttpBody for NetworkBody {
    fn chunk(&mut self) -> NextBytes<'_> {
        Box::pin(async move {
            match self.answer.chunk().await {
                Ok(bytes) => Ok(bytes.map(Vec::from)),
                Err(error) => Err(self.place.failure(&error, "aborted")),
            }
        })
    }
}

/// Looks a host up, and remembers what it found for the text of a failed connection.
#[derive(Default)]
struct Lookup {
    addresses: Arc<Mutex<Vec<SocketAddr>>>,
}

#[derive(Debug, thiserror::Error)]
#[error("getaddrinfo {code} {host}")]
struct HostNotFound {
    code: &'static str,
    host: String,
}

/// Node's code for a failed lookup. Unix gives the reason only as text.
fn lookup_code(error: &io::Error) -> &'static str {
    const WINDOWS_TRY_AGAIN: i32 = 11002;
    let text = error.to_string().to_lowercase();
    let is_temporary = (cfg!(windows) && error.raw_os_error() == Some(WINDOWS_TRY_AGAIN))
        || text.contains("temporary failure in name resolution")
        || text.ends_with("try again");
    if is_temporary {
        "EAI_AGAIN"
    } else {
        "ENOTFOUND"
    }
}

impl Resolve for Lookup {
    fn resolve(&self, name: Name) -> Resolving {
        let found = Arc::clone(&self.addresses);
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let looked_up = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map(Iterator::collect::<Vec<SocketAddr>>);
            let addresses = looked_up.map_err(|error| HostNotFound {
                code: lookup_code(&error),
                host,
            })?;
            lock(&found).clone_from(&addresses);
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

/// Where a request went, for the text of its failure.
struct Place {
    text: String,
    url: Url,
    addresses: Arc<Mutex<Vec<SocketAddr>>>,
}

impl Place {
    /// What Node says. `cut_off` is its text for a server that closed the connection early.
    fn failure(&self, error: &reqwest::Error, cut_off: &str) -> NodeError {
        let causes: Vec<&(dyn Error + 'static)> =
            std::iter::successors(error.source(), |cause| (*cause).source()).collect();
        // The system can give up on a connection before our limit does. That one has a number.
        if error.is_timeout() && !has_system_number(&causes) {
            return NodeError::unavailable(format!("Timed out downloading {}", self.text));
        }
        if let Some(missing) = causes
            .iter()
            .find_map(|cause| cause.downcast_ref::<HostNotFound>())
        {
            return NodeError::system(missing.code, "getaddrinfo", missing.to_string());
        }
        let texts: Vec<String> = causes.iter().map(ToString::to_string).collect();
        if let Some(refused) = certificate_failure(&texts) {
            return refused;
        }
        let code = causes
            .iter()
            .filter_map(|cause| cause.downcast_ref::<io::Error>())
            .find_map(network_code);
        match code {
            Some(code) if error.is_connect() => self.not_connected(code),
            Some(code) => NodeError::system(code, "read", format!("read {code}")),
            None if error.is_connect() => {
                let cause = texts.last().map_or("", String::as_str);
                NodeError::system("EPROTO", "write", format!("write EPROTO {cause}"))
            }
            None if texts.iter().any(|text| text.starts_with("invalid HTTP")) => NodeError::coded(
                "HPE_INVALID_CONSTANT",
                "Parse Error: Expected HTTP/, RTSP/ or ICE/",
            ),
            None => NodeError::coded("ECONNRESET", cut_off),
        }
    }

    fn not_connected(&self, code: &'static str) -> NodeError {
        let addresses = lock(&self.addresses);
        let port = self.url.port_or_known_default().unwrap_or_default();
        let host = match addresses.as_slice() {
            [] => self.url.host_str().unwrap_or_default().to_owned(),
            [address] => address.ip().to_string(),
            // Kept from the original: with several addresses tried, Node's error has no text.
            _ => {
                return NodeError {
                    name: "AggregateError",
                    ..NodeError::coded(code, "")
                };
            }
        };
        NodeError::system(code, "connect", format!("connect {code} {host}:{port}"))
    }
}

fn has_system_number(causes: &[&(dyn Error + 'static)]) -> bool {
    let mut system = causes
        .iter()
        .filter_map(|cause| cause.downcast_ref::<io::Error>());
    system.any(|error| error.raw_os_error().is_some())
}

/// Node's error for a certificate it does not accept. The TLS library only gives its reason as text.
fn certificate_failure(causes: &[String]) -> Option<NodeError> {
    let reason = causes
        .iter()
        .find(|text| text.contains("invalid peer certificate"))?;
    Some(if reason.contains("xpired") {
        NodeError::coded("CERT_HAS_EXPIRED", "certificate has expired")
    } else if reason.contains("not valid for") || reason.contains("NotValidForName") {
        NodeError::coded(
            "ERR_TLS_CERT_ALTNAME_INVALID",
            "Hostname/IP does not match certificate's altnames",
        )
    } else {
        NodeError::coded(
            "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
            "unable to verify the first certificate",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_systems_own_timeout_has_a_number() {
        let system = io::Error::from_raw_os_error(if cfg!(windows) { 10060 } else { 110 });
        let ours = io::Error::from(io::ErrorKind::TimedOut);
        assert!(has_system_number(&[&ours, &system]));
        assert!(!has_system_number(&[&ours]));
    }

    #[test]
    fn a_lookup_that_can_be_tried_again_is_not_a_missing_host() {
        let glibc = "failed to lookup address information: Temporary failure in name resolution";
        assert_eq!(lookup_code(&io::Error::other(glibc)), "EAI_AGAIN");
        let missing = "failed to lookup address information: Name or service not known";
        assert_eq!(lookup_code(&io::Error::other(missing)), "ENOTFOUND");
    }

    /// Node names the one address it tried. With several tried, its error has no text, as in 0.74.0.
    #[test]
    fn a_refused_connection_names_where_it_went() {
        let place = |found: &[&str]| Place {
            text: "http://example.invalid/x".to_owned(),
            url: Url::parse("http://example.invalid/x").unwrap(),
            addresses: Arc::new(Mutex::new(
                found.iter().map(|one| one.parse().unwrap()).collect(),
            )),
        };
        let none = place(&[]).not_connected("ECONNREFUSED");
        assert_eq!(none.message, "connect ECONNREFUSED example.invalid:80");
        let one = place(&["127.0.0.1:0"]).not_connected("ECONNREFUSED");
        assert_eq!(one.message, "connect ECONNREFUSED 127.0.0.1:80");
        let several = place(&["127.0.0.1:0", "[::1]:0"]).not_connected("ECONNREFUSED");
        assert_eq!(
            (several.name, several.code, several.message.as_str()),
            ("AggregateError", Some("ECONNREFUSED"), "")
        );
    }

    /// The texts are those of rustls: with the names it checked, and as the Windows verifier gives them.
    #[test]
    fn a_refused_certificate_has_nodes_code() {
        for (reason, code) in [
            ("Expired", "CERT_HAS_EXPIRED"),
            (
                "certificate expired: verification time 2 (UNIX), but certificate is not valid after 1",
                "CERT_HAS_EXPIRED",
            ),
            ("NotValidForName", "ERR_TLS_CERT_ALTNAME_INVALID"),
            (
                "certificate not valid for name \"a.example\"",
                "ERR_TLS_CERT_ALTNAME_INVALID",
            ),
            ("UnknownIssuer", "UNABLE_TO_VERIFY_LEAF_SIGNATURE"),
        ] {
            let failure = certificate_failure(&[format!("invalid peer certificate: {reason}")]);
            assert_eq!(
                failure.and_then(|failure| failure.code),
                Some(code),
                "{reason}"
            );
        }
    }
}
