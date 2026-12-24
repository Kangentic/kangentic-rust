//! Gets a file over HTTP, and fails in Node's words.

use std::error::Error;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

use crate::engines::BoxFuture;
use crate::node_error::{NodeError, network_code};

/// How long a server may say nothing. It limits each silence, not the whole download.
const SILENCE_LIMIT: Duration = Duration::from_secs(60);

/// One answer. Redirects are answers too: the downloader follows them itself.
pub struct HttpAnswer {
    pub status: u16,
    pub location: Option<String>,
    pub body: Box<dyn HttpBody>,
}

pub type NextBytes<'body> = Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, NodeError>> + Send + 'body>>;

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
                location: location.map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned()),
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

async fn found_addresses(host: &str) -> Option<Vec<SocketAddr>> {
    Some(tokio::net::lookup_host((host, 0)).await.ok()?.collect())
}

#[derive(Debug, thiserror::Error)]
#[error("getaddrinfo ENOTFOUND {0}")]
struct HostNotFound(String);

impl Resolve for Lookup {
    fn resolve(&self, name: Name) -> Resolving {
        let found = Arc::clone(&self.addresses);
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let addresses: Vec<SocketAddr> = match found_addresses(&host).await {
                Some(addresses) => addresses,
                None => return Err(HostNotFound(host).into()),
            };
            found
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone_from(&addresses);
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
        if error.is_timeout() {
            return NodeError::unavailable(format!("Timed out downloading {}", self.text));
        }
        let causes: Vec<&(dyn Error + 'static)> =
            std::iter::successors(error.source(), |cause| (*cause).source()).collect();
        if let Some(missing) = causes
            .iter()
            .find_map(|cause| cause.downcast_ref::<HostNotFound>())
        {
            return NodeError::coded("ENOTFOUND", missing.to_string());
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
            Some(code) => NodeError::coded(code, format!("read {code}")),
            None if error.is_connect() => {
                let cause = texts.last().map_or("", String::as_str);
                NodeError::coded("EPROTO", format!("write EPROTO {cause}"))
            }
            None if texts.iter().any(|text| text.starts_with("invalid HTTP")) => NodeError::coded(
                "HPE_INVALID_CONSTANT",
                "Parse Error: Expected HTTP/, RTSP/ or ICE/",
            ),
            None => NodeError::coded("ECONNRESET", cut_off),
        }
    }

    fn not_connected(&self, code: &'static str) -> NodeError {
        let addresses = self.addresses.lock().unwrap_or_else(PoisonError::into_inner);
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
        NodeError::coded(code, format!("connect {code} {host}:{port}"))
    }
}

/// Node's error for a certificate it does not accept. The TLS library only gives its reason as text.
fn certificate_failure(causes: &[String]) -> Option<NodeError> {
    let reason = causes
        .iter()
        .find(|text| text.contains("invalid peer certificate"))?;
    Some(if reason.contains("xpired") {
        NodeError::coded("CERT_HAS_EXPIRED", "certificate has expired")
    } else if reason.contains("not valid for") {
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
