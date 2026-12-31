//! The network, as a browser reaches it: with the computer's proxy, and with a browser's names for a failure, by which the
//! updater tells a lost connection from a broken release.

use std::error::Error as _;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use hyper_util::client::proxy::matcher::Matcher;
use reqwest::{Client, Proxy, Url, redirect};

use crate::fault::Fault;

/// How long a server may say nothing.
const SILENCE: Duration = Duration::from_secs(60);

/// A redirect more than this is a circle.
const REDIRECTS: usize = 10;

/// What a server answers, before its body is read.
pub struct Answer {
    pub status: u16,
    pub body: Box<dyn Body>,
}

/// The connection failed. The name is Chromium's, without its `net::`, but for [`CIRCLE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lost(pub &'static str);

impl From<Lost> for Fault {
    fn from(lost: Lost) -> Self {
        if lost == CIRCLE {
            return Self::new(CIRCLE.0);
        }
        Self::new(format!("net::{}", lost.0))
    }
}

/// The body of an answer, as it arrives.
#[async_trait]
pub trait Body: Send {
    /// The next piece, and nothing at the end.
    async fn piece(&mut self) -> Result<Option<Vec<u8>>, Lost>;
}

/// Asks servers.
#[async_trait]
pub trait Net: Send + Sync {
    /// Follows redirects. `accept` is the kind of answer to ask for.
    async fn get(&self, url: &Url, accept: Option<&str>) -> Result<Answer, Lost>;
}

/// The real network. It reads the settings of the computer for each question, because the app runs for days.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemNet;

#[async_trait]
impl Net for SystemNet {
    async fn get(&self, url: &Url, accept: Option<&str>) -> Result<Answer, Lost> {
        // The settings and the certificates are on the disk.
        let client = tokio::task::spawn_blocking(client).await;
        let client = client.map_err(|error| cannot_ask(&error))?;
        let client = client.map_err(|error| cannot_ask(&error))?;
        let mut asking = client.get(url.clone());
        // Nothing between here and the server may answer with the release from before.
        asking = asking.header("Cache-Control", "no-cache");
        if let Some(accept) = accept {
            asking = asking.header("Accept", accept);
        }
        let answer = asking.send().await.map_err(|error| lost(&error))?;
        Ok(Answer {
            status: answer.status().as_u16(),
            body: Box::new(Arriving(answer)),
        })
    }
}

fn cannot_ask(error: &dyn std::error::Error) -> Lost {
    tracing::error!("[UPDATER] Nothing can be asked over the network: {error:?}");
    Lost("ERR_FAILED")
}

struct Arriving(reqwest::Response);

#[async_trait]
impl Body for Arriving {
    async fn piece(&mut self) -> Result<Option<Vec<u8>>, Lost> {
        let piece = self.0.chunk().await.map_err(|error| lost(&error))?;
        Ok(piece.map(Vec::from))
    }
}

fn client() -> Result<Client, reqwest::Error> {
    let settings = Arc::new(Matcher::from_system());
    let proxy = Proxy::custom(move |url| proxy_for(&settings, url));
    Client::builder()
        .user_agent("electron-builder")
        .proxy(proxy)
        .connect_timeout(SILENCE)
        .read_timeout(SILENCE)
        .redirect(redirect::Policy::limited(REDIRECTS))
        .build()
}

fn proxy_for(settings: &Matcher, url: &Url) -> Option<String> {
    if url.host_str().is_some_and(is_this_computer) {
        return None;
    }
    let asked: http::Uri = url.as_str().parse().ok()?;
    Some(settings.intercept(&asked)?.uri().to_string())
}

/// A browser asks no proxy for these, whatever the settings say.
fn is_this_computer(host: &str) -> bool {
    let address = host.trim_start_matches('[').trim_end_matches(']');
    match address.parse::<IpAddr>() {
        Ok(address) => address.is_loopback(),
        Err(_) => host.eq_ignore_ascii_case("localhost"),
    }
}

fn lost(error: &reqwest::Error) -> Lost {
    let causes: Vec<_> = std::iter::successors(error.source(), |cause| (*cause).source()).collect();
    let texts: String = causes.iter().map(|cause| format!("{cause}\n")).collect();
    let system = causes
        .iter()
        .filter_map(|cause| cause.downcast_ref::<std::io::Error>())
        .find_map(|cause| name_of(cause.kind()));
    let (is_circle, is_late) = (error.is_redirect(), error.is_timeout());
    Lost(name_by(is_circle, is_late, &texts, system))
}

fn name_by(
    is_circle: bool,
    is_late: bool,
    texts: &str,
    system: Option<&'static str>,
) -> &'static str {
    if is_circle {
        CIRCLE.0
    } else if texts.contains("dns error") {
        "ERR_NAME_NOT_RESOLVED"
    } else if texts.contains("invalid peer certificate") {
        "ERR_CERT_INVALID"
    } else if let Some(system) = system {
        system
    } else if is_late {
        "ERR_TIMED_OUT"
    } else {
        "ERR_FAILED"
    }
}

fn name_of(kind: ErrorKind) -> Option<&'static str> {
    Some(match kind {
        ErrorKind::ConnectionRefused => REFUSED.0,
        ErrorKind::ConnectionReset => "ERR_CONNECTION_RESET",
        ErrorKind::ConnectionAborted | ErrorKind::UnexpectedEof => "ERR_CONNECTION_CLOSED",
        ErrorKind::HostUnreachable => "ERR_ADDRESS_UNREACHABLE",
        ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown => "ERR_INTERNET_DISCONNECTED",
        ErrorKind::TimedOut => "ERR_TIMED_OUT",
        _ => return None,
    })
}

/// It is a mistake of the server and not of the connection, so it is reported.
pub const CIRCLE: Lost = Lost("Too many redirects (> 10)");

/// Nobody listens there.
pub const REFUSED: Lost = Lost("ERR_CONNECTION_REFUSED");

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;

    /// Answers one question with these bytes, and gives back the question.
    async fn answered(answer: &'static [u8]) -> (Url, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") {
                asked.push(stream.read_u8().await.unwrap());
            }
            stream.write_all(answer).await.unwrap();
            String::from_utf8(asked).unwrap().to_lowercase()
        });
        let url = Url::parse(&format!("http://127.0.0.1:{port}/latest.yml")).unwrap();
        (url, asked)
    }

    // runs-here: it asks a server of its own on this computer.
    #[tokio::test]
    async fn asks_for_a_fresh_answer_by_the_name_that_servers_know() {
        let answer = b"HTTP/1.1 404 Not Found\r\nContent-Length: 3\r\n\r\nabc";
        let (url, asked) = answered(answer).await;
        let kind = Some("application/json");
        let mut answer = SystemNet.get(&url, kind).await.ok().unwrap();
        assert_eq!(answer.status, 404);
        assert_eq!(answer.body.piece().await, Ok(Some(b"abc".to_vec())));
        assert_eq!(answer.body.piece().await, Ok(None));
        let asked = asked.await.unwrap();
        for header in [
            "user-agent: electron-builder",
            "cache-control: no-cache",
            "accept: application/json",
        ] {
            assert!(asked.contains(&format!("\r\n{header}\r\n")), "{asked}");
        }
    }

    #[test]
    fn a_network_that_cannot_be_asked_has_the_name_of_an_unknown_failure() {
        assert_eq!(cannot_ask(&std::fmt::Error), Lost("ERR_FAILED"));
    }

    // runs-here: it asks a server of its own on this computer.
    #[tokio::test]
    async fn a_body_that_stops_short_is_a_failure() {
        let (url, _asked) = answered(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc").await;
        let mut body = SystemNet.get(&url, None).await.ok().unwrap().body;
        let end = loop {
            match body.piece().await {
                Ok(Some(_)) => {}
                end => break end,
            }
        };
        assert!(end.is_err(), "{end:?}");
    }

    // runs-here: it asks a server of its own on this computer.
    #[tokio::test]
    async fn a_server_that_sends_in_a_circle_is_no_lost_connection() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut asked = Vec::new();
                while !asked.ends_with(b"\r\n\r\n") {
                    asked.push(stream.read_u8().await.unwrap());
                }
                let answer = b"HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                stream.write_all(answer).await.unwrap();
            }
        });
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let failed = SystemNet.get(&url, None).await.err().unwrap();
        assert_eq!(Fault::from(failed).message, "Too many redirects (> 10)");
    }

    // runs-here: it asks a port of this computer that nobody listens on.
    #[tokio::test]
    async fn a_failure_has_the_name_a_browser_has_for_it() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let failed = SystemNet.get(&url, None).await.err().unwrap();
        assert_eq!(failed, REFUSED);
        let fault = Fault::from(failed);
        assert_eq!(fault.message, "net::ERR_CONNECTION_REFUSED");
        for (kind, name) in [
            (ErrorKind::ConnectionReset, Some("ERR_CONNECTION_RESET")),
            (ErrorKind::ConnectionAborted, Some("ERR_CONNECTION_CLOSED")),
            (ErrorKind::HostUnreachable, Some("ERR_ADDRESS_UNREACHABLE")),
            (ErrorKind::NetworkDown, Some("ERR_INTERNET_DISCONNECTED")),
            (ErrorKind::TimedOut, Some("ERR_TIMED_OUT")),
            (ErrorKind::Other, None),
        ] {
            assert_eq!(name_of(kind), name);
        }
    }

    #[test]
    fn what_no_system_error_explains_is_told_by_its_text() {
        let reset = Some("ERR_CONNECTION_RESET");
        for (circle, late, texts, system, name) in [
            (true, false, "", None, "Too many redirects (> 10)"),
            (
                false,
                false,
                "dns error\nno such host",
                reset,
                "ERR_NAME_NOT_RESOLVED",
            ),
            (
                false,
                false,
                "invalid peer certificate: Expired",
                None,
                "ERR_CERT_INVALID",
            ),
            (false, true, "", reset, "ERR_CONNECTION_RESET"),
            (false, true, "", None, "ERR_TIMED_OUT"),
            (false, false, "", None, "ERR_FAILED"),
        ] {
            assert_eq!(name_by(circle, late, texts, system), name, "{texts}");
        }
    }

    #[test]
    fn another_computer_is_reached_by_the_proxy_of_the_settings() {
        let settings = Matcher::builder()
            .all("http://proxy.example.com:3128")
            .no("intern.example.com")
            .build();
        let proxy = |url: &str| proxy_for(&settings, &Url::parse(url).unwrap());
        let own = Some("http://proxy.example.com:3128/".to_owned());
        assert_eq!(proxy("https://github.com/a?b=c"), own);
        assert_eq!(proxy("https://intern.example.com/a"), None);
        assert_eq!(proxy("http://localhost:1/a"), None);
    }

    #[test]
    fn this_computer_needs_no_proxy() {
        for host in ["127.0.0.1", "[::1]", "localhost", "LocalHost"] {
            assert!(is_this_computer(host), "{host}");
        }
        for host in ["github.com", "10.0.0.1", "localhost.example.com"] {
            assert!(!is_this_computer(host), "{host}");
        }
    }
}
