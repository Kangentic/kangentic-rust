//! The local server that shows artifacts, on loopback only.
//!
//! An artifact is reached by a token nobody can guess. Its files carry a policy that keeps them off the network,
//! and a request under another host name gets nothing. [`site`] holds what it answers.

use std::convert::Infallible;
use std::io;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::stream;
use http::header::{HOST, HeaderMap, HeaderName, HeaderValue, IF_NONE_MATCH, IF_RANGE, RANGE};
use http::{Request, Response, StatusCode, Version};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Empty, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use kangentic_analytics::analytics::handled_report::ErrorReports;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::OnceCell;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

use crate::error::{Result, disk_failed, failed};
use crate::outside::Machine;
use kangentic_app_traits::PartError;

pub mod request;
pub mod site;

use site::{Answer, AnswerBody, ArtifactSite, Head, ServedArtifact, ViewerFolder};

/// The folder of the viewer page, beside the app.
pub const ARTIFACT_VIEWER_FOLDER: &str = "artifact-viewer";

/// The server's name for one artifact, the same for the whole launch.
#[must_use]
pub fn artifact_server_key(project_id: &str, task_id: &str, artifact_id: &str) -> String {
    format!("{project_id}:{task_id}:{artifact_id}")
}

/// A running server. It ends when it is closed or dropped.
pub struct ArtifactServer {
    site: Arc<ArtifactSite>,
    closed: CancellationToken,
}

impl ArtifactServer {
    /// Listens on a free port of loopback.
    ///
    /// # Errors
    /// When the computer gives no port.
    pub async fn start(
        viewer: ViewerFolder,
        machine: Machine,
        reports: Arc<dyn ErrorReports>,
    ) -> Result<Self> {
        let address = (Ipv4Addr::LOCALHOST, 0);
        let not_listening = |error: io::Error| disk_failed(&error, "listen", "127.0.0.1");
        let listener = TcpListener::bind(address).await.map_err(not_listening)?;
        let port = listener.local_addr().map_err(not_listening)?.port();
        let site = Arc::new(ArtifactSite::new(port, viewer, machine, reports));
        let closed = CancellationToken::new();
        tokio::spawn(accept_connections(listener, site.clone(), closed.clone()));
        Ok(Self { site, closed })
    }

    #[must_use]
    pub fn port(&self) -> u16 {
        self.site.port()
    }

    #[must_use]
    pub fn origin(&self) -> &str {
        self.site.origin()
    }

    /// Shows an artifact, and gives the token its addresses hold. An artifact shown already keeps its token.
    ///
    /// # Errors
    /// When the computer gives no random bytes.
    pub fn register(&self, key: &str, artifact: Arc<dyn ServedArtifact>) -> Result<String> {
        self.site.register(key, artifact)
    }

    /// Stops showing an artifact.
    pub fn unregister(&self, key: &str) {
        self.site.unregister(key);
    }

    /// Reads a version again the next time, because its files were replaced or deleted.
    pub fn forget_version(&self, key: &str, version: u32) {
        self.site.forget_version(key, version);
    }

    /// The address of the viewer page.
    #[must_use]
    pub fn viewer_url(&self, query: &[(&str, &str)]) -> String {
        self.site.viewer_url(query)
    }

    /// Stops listening and drops every connection.
    pub fn close(&self) {
        self.closed.cancel();
    }
}

impl Drop for ArtifactServer {
    fn drop(&mut self) {
        self.close();
    }
}

async fn accept_connections(
    listener: TcpListener,
    site: Arc<ArtifactSite>,
    closed: CancellationToken,
) {
    loop {
        let accepted = tokio::select! {
            () = closed.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, _)) => {
                tokio::spawn(serve_connection(stream, site.clone(), closed.clone()));
            }
            // The other side left before its turn came.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset
                ) => {}
            Err(error) => {
                tracing::error!(%error, "the artifact server could not take a connection");
                site.report_server_error(&disk_failed(&error, "accept", "127.0.0.1"));
                // Too many open files, most likely. The next one may work.
                sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn serve_connection(stream: TcpStream, site: Arc<ArtifactSite>, closed: CancellationToken) {
    if let Err(error) = stream.set_nodelay(true) {
        tracing::debug!(%error, "a connection stays without TCP_NODELAY");
    }
    let service = service_fn(move |request| {
        let site = site.clone();
        async move { Ok::<_, Infallible>(respond(&site, &request).await) }
    });
    let mut http = http1::Builder::new();
    let connection = http
        .timer(TokioTimer::new())
        .serve_connection(TokioIo::new(stream), service);
    tokio::select! {
        () = closed.cancelled() => {}
        result = connection => {
            if let Err(error) = result {
                tracing::debug!(%error, "a connection to the artifact server ended early");
            }
        }
    }
}

type HttpBody = UnsyncBoxBody<Bytes, PartError>;

async fn respond(site: &ArtifactSite, request: &Request<Incoming>) -> Response<HttpBody> {
    let headers = request.headers();
    if request.version() == Version::HTTP_11 && !headers.contains_key(HOST) {
        // Node refuses this before the app sees it. HTTP/1.0 has no such header.
        return written(Answer {
            status: 400,
            headers: Vec::new(),
            body: AnswerBody::Nothing,
        });
    }
    let head = Head {
        method: request.method().to_string(),
        target: request.uri().to_string(),
        host: text_of(headers, &HOST),
        range: text_of(headers, &RANGE),
        if_range: text_of(headers, &IF_RANGE),
        if_none_match: text_of(headers, &IF_NONE_MATCH),
    };
    written(site.answer(&head).await)
}

/// A header as Node has it, with one character per byte. One that comes again is added after a comma, but for `Host`,
/// whose first counts.
fn text_of(headers: &HeaderMap, name: &HeaderName) -> Option<String> {
    let taken = if *name == HOST { 1 } else { usize::MAX };
    let values = headers.get_all(name).iter().take(taken);
    let values: Vec<String> = values
        .map(|value| value.as_bytes().iter().copied().map(char::from).collect())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

fn written(answer: Answer) -> Response<HttpBody> {
    let body = match answer.body {
        AnswerBody::Nothing => Empty::new().map_err(|never| match never {}).boxed_unsync(),
        AnswerBody::Whole(bytes) => Full::new(bytes)
            .map_err(|never| match never {})
            .boxed_unsync(),
        AnswerBody::Pieces(pieces) => {
            // An error ends the connection, so that nobody takes half a file for the whole one.
            let sent = stream::try_unfold(pieces, async |mut pieces| {
                let piece = pieces.next().await.inspect_err(|error| {
                    tracing::warn!(error = %error.caught().error().name.as_deref().unwrap_or("unknown"), "a streamed file stopped mid-send");
                })?;
                Ok(piece.map(|piece| (Frame::data(piece), pieces)))
            });
            StreamBody::new(sent).boxed_unsync()
        }
    };
    let mut response = Response::new(body);
    *response.status_mut() =
        StatusCode::from_u16(answer.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in answer.headers {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    }
    response
}

/// The app's one server, which starts when it is first asked for.
pub struct ArtifactServers {
    viewer: ViewerFolder,
    machine: Machine,
    reports: Arc<dyn ErrorReports>,
    /// Replaced by a close, so that a start from before it finds itself forgotten.
    current: Mutex<Arc<OnceCell<Arc<ArtifactServer>>>>,
}

impl ArtifactServers {
    #[must_use]
    pub fn new(viewer: ViewerFolder, machine: Machine, reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            viewer,
            machine,
            reports,
            current: Mutex::default(),
        }
    }

    /// The running server, started on the first call. A start that failed is tried again on the next.
    ///
    /// # Errors
    /// When it cannot listen, or was closed while it started.
    pub async fn get(&self) -> Result<Arc<ArtifactServer>> {
        let attempt = crate::lock(&self.current).clone();
        let server = attempt
            .get_or_try_init(async || {
                let (viewer, machine) = (self.viewer.clone(), self.machine.clone());
                let server = ArtifactServer::start(viewer, machine, self.reports.clone()).await?;
                tracing::info!(origin = server.origin(), "the artifact server listens");
                Ok::<_, PartError>(Arc::new(server))
            })
            .await?;
        if Arc::ptr_eq(&attempt, &crate::lock(&self.current)) {
            return Ok(server.clone());
        }
        server.close();
        Err(failed("The artifact server was closed while it started."))
    }

    /// The server if it is running, without starting it.
    #[must_use]
    pub fn running(&self) -> Option<Arc<ArtifactServer>> {
        crate::lock(&self.current).get().cloned()
    }

    /// For the quit path: it waits for nothing.
    pub fn close(&self) {
        let ended = std::mem::take(&mut *crate::lock(&self.current));
        if let Some(server) = ended.get() {
            server.close();
        }
    }
}
