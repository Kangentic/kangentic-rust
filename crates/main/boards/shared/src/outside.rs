//! What the imports reach outside the process for, as traits.
//!
//! The tests answer them from memory. [`SystemHttp`] and [`SystemClock`] are the real ones. So is
//! `windows_secret_store` on Windows and `keyring_secret_store` elsewhere. Programs and saved files belong
//! to other parts of the app, which hand theirs in.

use std::fmt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use jiff::tz::TimeZone;
use serde_json::Value;

use crate::answer::parse_json;
use crate::error::{BoardError, NetworkFailure};

/// The time.
pub trait Clock: Send + Sync {
    /// `Date.now()`
    fn now_ms(&self) -> i64;

    /// The computer's zone, which a date that names none is in.
    fn zone(&self) -> TimeZone;
}

/// The computer's own clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| since.as_millis().try_into().ok())
            .unwrap_or_default()
    }

    fn zone(&self) -> TimeZone {
        TimeZone::system()
    }
}

/// Bytes nobody can guess, from the operating system.
pub fn random_bytes<const COUNT: usize>() -> Result<[u8; COUNT], BoardError> {
    let mut bytes = [0; COUNT];
    getrandom::fill(&mut bytes).map_err(|error| BoardError::Other(error.to_string()))?;
    Ok(bytes)
}

/// The browser the user has.
#[async_trait]
pub trait Browser: Send + Sync {
    /// Opens a page in it.
    ///
    /// # Errors
    ///
    /// When there is no browser to open it.
    async fn open(&self, url: &str) -> Result<(), BoardError>;
}

/// HTTP methods the imports use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    /// `GET`
    Get,
    /// `POST`
    Post,
    /// `DELETE`
    Delete,
}

/// A request to a service.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// The method.
    pub method: HttpMethod,
    /// The whole address.
    pub url: String,
    /// The headers, in order.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Option<String>,
    /// Whether a redirect is followed, as `fetch` does. A download follows its own.
    pub follow_redirects: bool,
}

impl HttpRequest {
    /// A `GET` with no headers, whose redirects are followed.
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            follow_redirects: true,
        }
    }

    /// A `POST` of this body, whose redirects are followed.
    pub fn post(url: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Post,
            body: Some(body.into()),
            ..Self::get(url)
        }
    }

    /// The same request with one more header.
    #[must_use]
    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }
}

/// Keeps every token out: an address, a header and a body can each hold one.
impl fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        formatter
            .debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("headers", &names)
            .finish_non_exhaustive()
    }
}

/// The body of an answer, as it arrives.
#[async_trait]
pub trait HttpBody: Send {
    /// The next piece, or `None` at the end.
    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, NetworkFailure>;
}

/// An answer whose body has not been read yet.
pub struct HttpResponse {
    /// The status.
    pub status: u16,
    /// The headers.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Box<dyn HttpBody>,
}

/// A body that is already here, which a test answers with.
struct WholeBody(Option<Vec<u8>>);

#[async_trait]
impl HttpBody for WholeBody {
    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, NetworkFailure> {
        Ok(self.0.take())
    }
}

impl HttpResponse {
    /// An answer whose body is known.
    pub fn whole(status: u16, headers: Vec<(String, String)>, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers,
            body: Box::new(WholeBody(Some(body.into()))),
        }
    }
}

/// The network.
#[async_trait]
pub trait Http: Send + Sync {
    /// Sends a request and waits for the start of its answer.
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure>;
}

/// The value of a header, whatever the case of its name.
#[must_use]
pub fn header_value<'headers>(
    headers: &'headers [(String, String)],
    name: &str,
) -> Option<&'headers str> {
    headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// An answer with its body.
///
/// The body can fail by itself. `fetch` answers as soon as the headers are here, and most callers take a
/// body that did not arrive as an empty one.
pub struct Fetched {
    /// The status.
    pub status: u16,
    /// The headers.
    pub headers: Vec<(String, String)>,
    /// The body, or why it did not arrive.
    pub body: Result<Vec<u8>, NetworkFailure>,
}

/// Without the body and the headers, which can hold a new token.
impl fmt::Debug for Fetched {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Fetched")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl Fetched {
    /// `response.ok`
    #[must_use]
    pub const fn is_ok(&self) -> bool {
        self.status >= 200 && self.status <= 299
    }

    /// `response.headers.get(name)`
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        header_value(&self.headers, name)
    }

    /// `response.text()`
    ///
    /// # Errors
    ///
    /// When the body did not arrive.
    pub fn text(&self) -> Result<String, BoardError> {
        match &self.body {
            Ok(body) => {
                let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body);
                Ok(String::from_utf8_lossy(body).into_owned())
            }
            Err(failure) => Err(failure.clone().into()),
        }
    }

    /// `response.json()`
    ///
    /// # Errors
    ///
    /// When the body did not arrive, or is not JSON.
    pub fn json(&self) -> Result<Value, BoardError> {
        parse_json(&self.text()?)
    }
}

/// `fetch` with `AbortSignal.timeout(limit)`, which covers the body too.
///
/// # Errors
///
/// When no answer came, or not in time.
pub async fn fetch(
    http: &dyn Http,
    request: HttpRequest,
    limit: Duration,
) -> Result<Fetched, BoardError> {
    let deadline = tokio::time::Instant::now() + limit;
    let HttpResponse {
        status,
        headers,
        mut body,
    } = tokio::time::timeout_at(deadline, http.send(request))
        .await
        .map_err(|_| NetworkFailure::TimedOut)??;
    let read = async {
        let mut bytes = Vec::new();
        while let Some(chunk) = body.chunk().await? {
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    };
    let body = tokio::time::timeout_at(deadline, read)
        .await
        .unwrap_or(Err(NetworkFailure::TimedOut));
    Ok(Fetched {
        status,
        headers,
        body,
    })
}

/// The real network.
///
/// Like the original it uses no proxy, and keeps no cookies.
#[derive(Debug, Clone)]
pub struct SystemHttp {
    following: reqwest::Client,
    direct: reqwest::Client,
}

impl SystemHttp {
    /// Sets up the two clients.
    ///
    /// # Errors
    ///
    /// When the system's certificates cannot be read.
    pub fn new() -> Result<Self, reqwest::Error> {
        let client = || reqwest::Client::builder().no_proxy();
        Ok(Self {
            // `fetch` names itself `node`, never says where it was sent from, and gives up after 20
            // redirects, or after 10 seconds without a connection. A download has no such limit of its own.
            following: client()
                .user_agent("node")
                .referer(false)
                .redirect(reqwest::redirect::Policy::limited(20))
                .connect_timeout(Duration::from_secs(10))
                .build()?,
            direct: client()
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        })
    }
}

#[async_trait]
impl Http for SystemHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        let client = if request.follow_redirects {
            &self.following
        } else {
            &self.direct
        };
        let method = match request.method {
            HttpMethod::Get => reqwest::Method::GET,
            HttpMethod::Post => reqwest::Method::POST,
            HttpMethod::Delete => reqwest::Method::DELETE,
        };
        let mut sending = client.request(method, &request.url);
        for (name, value) in &request.headers {
            sending = sending.header(name, value);
        }
        if let Some(body) = request.body {
            sending = sending.body(body);
        }
        let response = sending
            .send()
            .await
            .map_err(|error| network_failure(&error))?;
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                // One character per byte, which is how Node reads a header.
                let value = value.as_bytes().iter().copied().map(char::from).collect();
                (name.as_str().to_owned(), value)
            })
            .collect();
        Ok(HttpResponse {
            status: response.status().as_u16(),
            headers,
            body: Box::new(ArrivingBody(response)),
        })
    }
}

struct ArrivingBody(reqwest::Response);

#[async_trait]
impl HttpBody for ArrivingBody {
    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, NetworkFailure> {
        match self.0.chunk().await {
            Ok(chunk) => Ok(chunk.map(|bytes| bytes.to_vec())),
            Err(error) => Err(network_failure(&error)),
        }
    }
}

/// The name Node has for a failure. A connect dialog shows it.
fn network_failure(error: &reqwest::Error) -> NetworkFailure {
    let code = if error.is_redirect() {
        // What Node says after too many redirects has no name.
        None
    } else if error.is_connect() && error.is_timeout() {
        Some("UND_ERR_CONNECT_TIMEOUT")
    } else {
        // From the cause on, because the text of the failure itself holds the address that was asked.
        Some(code_of(std::error::Error::source(error)))
    };
    NetworkFailure::Failed {
        code: code.map(str::to_owned),
    }
}

/// The name for what is behind a failure.
fn code_of(mut cause: Option<&(dyn std::error::Error + 'static)>) -> &'static str {
    use std::io::ErrorKind;
    let mut texts = String::new();
    let mut code = None;
    while let Some(current) = cause {
        texts.push_str(&current.to_string());
        texts.push('\n');
        if let Some(system) = current.downcast_ref::<std::io::Error>() {
            code = code.or(match system.kind() {
                ErrorKind::ConnectionRefused => Some("ECONNREFUSED"),
                ErrorKind::ConnectionReset => Some("ECONNRESET"),
                ErrorKind::ConnectionAborted => Some("ECONNABORTED"),
                ErrorKind::HostUnreachable => Some("EHOSTUNREACH"),
                ErrorKind::NetworkUnreachable => Some("ENETUNREACH"),
                ErrorKind::TimedOut => Some("ETIMEDOUT"),
                _ => None,
            });
        }
        cause = current.source();
    }
    let found = |words: &[&str]| words.iter().any(|word| texts.contains(word));
    if found(&["dns error"]) {
        "ENOTFOUND"
    } else if found(&["UnknownIssuer", "not trusted", "SelfSigned"]) {
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE"
    } else if found(&["Expired"]) {
        "CERT_HAS_EXPIRED"
    } else if found(&["NotValidForName"]) {
        "ERR_TLS_CERT_ALTNAME_INVALID"
    } else {
        // What Node calls a connection that broke for any other reason.
        code.unwrap_or("UND_ERR_SOCKET")
    }
}

/// A program to run, with what it may take.
#[derive(Clone, PartialEq, Eq)]
pub struct CommandRequest {
    /// The program, as [`Commands::find`] found it.
    pub program: String,
    /// Its arguments.
    pub arguments: Vec<String>,
    /// Its whole environment.
    pub environment: Vec<(String, String)>,
    /// The folder it runs in.
    pub folder: Option<String>,
    /// How long it may take.
    pub time_limit: Duration,
    /// How many bytes it may print. A program that prints more is stopped and fails.
    pub output_limit: usize,
}

/// Without the values of the environment, which hold the user's tokens.
impl fmt::Debug for CommandRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self
            .environment
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        formatter
            .debug_struct("CommandRequest")
            .field("program", &self.program)
            .field("arguments", &self.arguments)
            .field("environment", &names)
            .field("folder", &self.folder)
            .field("time_limit", &self.time_limit)
            .field("output_limit", &self.output_limit)
            .finish()
    }
}

/// What a program that ended well printed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommandOutput {
    /// Its output.
    pub stdout: String,
    /// Its error stream.
    pub stderr: String,
}

/// Programs on this computer.
#[async_trait]
pub trait Commands: Send + Sync {
    /// `which(name)`: where the program is.
    async fn find(&self, name: &str) -> Option<String>;

    /// `childProcessEnv()`: the app's own environment, without what a child must not get.
    fn environment(&self) -> Vec<(String, String)>;

    /// `execFileAsync`: runs a program to its end.
    ///
    /// # Errors
    ///
    /// [`BoardError::Command`] when it ends badly, prints too much, takes too long or does not start.
    async fn run(&self, request: CommandRequest) -> Result<CommandOutput, BoardError>;
}

/// What the operating system's secret store decrypted.
#[derive(Clone, PartialEq, Eq)]
pub struct DecryptedText {
    /// The secret.
    pub text: String,
    /// Whether it was encrypted with a key that is no longer the current one.
    pub should_re_encrypt: bool,
}

/// Encryption with a key the operating system keeps: Electron's `safeStorage`.
#[async_trait]
pub trait SecretStore: Send + Sync {
    /// Whether the app has started far enough to use it.
    fn is_ready(&self) -> bool;

    /// Whether it can encrypt at all.
    async fn is_available(&self) -> bool;

    /// Encrypts a secret. The first three bytes name the kind of key.
    ///
    /// # Errors
    ///
    /// When the store cannot be reached.
    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError>;

    /// Decrypts what [`encrypt`](Self::encrypt) or the Electron app wrote.
    ///
    /// # Errors
    ///
    /// When the store cannot be reached, or the key that encrypted it is gone.
    async fn decrypt(&self, bytes: &[u8]) -> Result<DecryptedText, BoardError>;
}

/// The files saved sign-ins are in.
pub trait SecretFiles: Send + Sync {
    /// Whether the file is there.
    fn exists(&self, path: &Path) -> bool;

    /// Its text.
    ///
    /// # Errors
    ///
    /// When it cannot be read.
    fn read(&self, path: &Path) -> std::io::Result<String>;

    /// `safeWriteJson`: writes the value as JSON in one step, and reports a failure itself under `source`.
    /// The user alone may read the file.
    fn write_json(&self, path: &Path, value: &Value, source: &str) -> bool;

    /// Copies the file.
    ///
    /// # Errors
    ///
    /// When it cannot be copied.
    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<()>;

    /// Deletes the file. One that is not there is no failure.
    ///
    /// # Errors
    ///
    /// When it cannot be deleted.
    fn remove(&self, path: &Path) -> std::io::Result<()>;
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;

    /// A server on this computer, and what it was asked. `/start` leads to `/end`, and `/again` to itself.
    async fn server() -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let requests = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(stream.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap().to_lowercase();
                let answer = match request.split(' ').nth(1).unwrap() {
                    "/start" => "302 Found\r\nLocation: /end",
                    "/again" => "302 Found\r\nLocation: /again",
                    // Promises ten bytes and hangs up after three.
                    "/cut" => {
                        let cut = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc";
                        stream.write_all(cut).await.unwrap();
                        continue;
                    }
                    _ => "200 OK",
                };
                requests.lock().unwrap().push(request);
                let answer =
                    format!("HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        });
        (port, asked)
    }

    async fn ask(url: String) -> Result<u16, NetworkFailure> {
        let http = SystemHttp::new().unwrap();
        http.send(HttpRequest::get(url))
            .await
            .map(|answer| answer.status)
    }

    fn failed(code: Option<&str>) -> Result<u16, NetworkFailure> {
        let code = code.map(str::to_owned);
        Err(NetworkFailure::Failed { code })
    }

    // runs-here: it asks a server of its own on this computer.
    #[tokio::test]
    async fn follows_redirects_as_fetch_does() {
        let (port, asked) = server().await;
        assert_eq!(ask(format!("http://127.0.0.1:{port}/start")).await, Ok(200));
        let requests = std::mem::take(&mut *asked.lock().unwrap());
        assert_eq!(requests.len(), 2);
        for request in &requests {
            assert!(
                request.contains("\r\nuser-agent: node\r\n") && !request.contains("\r\nreferer:")
            );
        }
        // Node 24 asks 21 times too, and its failure has no code.
        assert_eq!(
            ask(format!("http://127.0.0.1:{port}/again")).await,
            failed(None)
        );
        assert_eq!(asked.lock().unwrap().len(), 21);
    }

    // runs-here: it asks a port of this computer that nobody listens on.
    #[tokio::test]
    async fn names_a_failure_whatever_the_address_says() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url = format!("http://127.0.0.1:{port}/Expired?UnknownIssuer");
        assert_eq!(ask(url).await, failed(Some("ECONNREFUSED")));
    }

    #[test]
    fn names_what_is_behind_a_failure() {
        let text = |text: &str| Error::other(text.to_owned());
        for (cause, code) in [
            (Error::from(ErrorKind::ConnectionReset), "ECONNRESET"),
            (Error::from(ErrorKind::NetworkUnreachable), "ENETUNREACH"),
            (Error::from(ErrorKind::TimedOut), "ETIMEDOUT"),
            (Error::from(ErrorKind::ConnectionRefused), "ECONNREFUSED"),
            (Error::from(ErrorKind::ConnectionAborted), "ECONNABORTED"),
            (Error::from(ErrorKind::HostUnreachable), "EHOSTUNREACH"),
            (text("dns error: no such host is known"), "ENOTFOUND"),
            (
                text("invalid peer certificate: UnknownIssuer"),
                "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
            ),
            (
                text("invalid peer certificate: Expired"),
                "CERT_HAS_EXPIRED",
            ),
            (
                text("invalid peer certificate: NotValidForName"),
                "ERR_TLS_CERT_ALTNAME_INVALID",
            ),
            (text("connection closed"), "UND_ERR_SOCKET"),
        ] {
            assert_eq!(code_of(Some(&cause)), code);
        }
        assert_eq!(code_of(None), "UND_ERR_SOCKET");
    }

    #[test]
    fn keeps_every_secret_out_of_a_log() {
        let request = CommandRequest {
            program: "gh".to_owned(),
            arguments: vec!["api".to_owned()],
            environment: vec![("GH_TOKEN".to_owned(), "the-secret".to_owned())],
            folder: None,
            time_limit: Duration::ZERO,
            output_limit: 0,
        };
        let answer = Fetched {
            status: 200,
            headers: vec![("set-cookie".to_owned(), "the-secret".to_owned())],
            body: Ok(b"the-secret".to_vec()),
        };
        let asked = HttpRequest::get("https://example.com/?key=the-secret")
            .header("Authorization", "the-secret");
        let shown = format!("{request:?} {answer:?} {asked:?}");
        assert!(shown.contains("Authorization"), "{shown}");
        assert!(
            shown.contains("GH_TOKEN") && !shown.contains("the-secret"),
            "{shown}"
        );
        // The bytes of a body, as numbers.
        assert!(!shown.contains("116, 104"), "{shown}");
    }

    /// An image or a file of an issue is read piece by piece, and half of one must not pass for all of it.
    // runs-here: it asks a server of its own on this computer.
    #[tokio::test]
    async fn a_body_that_stops_short_is_a_failure_and_not_a_shorter_body() {
        let (port, _) = server().await;
        let http = SystemHttp::new().unwrap();
        let url = format!("http://127.0.0.1:{port}/cut");
        let mut answer = http.send(HttpRequest::get(url)).await.unwrap();
        let mut read = Vec::new();
        let ended = loop {
            match answer.body.chunk().await {
                Ok(Some(piece)) => read.extend(piece),
                ended => break ended,
            }
        };
        assert_eq!(read, b"abc");
        assert!(ended.is_err(), "{ended:?}");
    }

    #[test]
    fn a_body_that_did_not_arrive_has_no_text() {
        let failure = NetworkFailure::TimedOut;
        let answer = Fetched {
            status: 200,
            headers: Vec::new(),
            body: Err(failure),
        };
        assert!(answer.text().is_err());
    }
}
