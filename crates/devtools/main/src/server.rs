//! The inspection server: HTTP on this computer alone, which the devtools tools of an agent ask.
//!
//! The screenshots go where [`Machine::shot_folder`](kangentic_browser_cdp::Machine::shot_folder) of the
//! window's driver says, which is what `configureScreenshotProjectRoot` sets in the original.

pub mod app;
mod ask;
mod input;
mod inspector;
mod lag;
mod logs;
mod page;
mod script;
mod sessions;
mod terminal;

use std::convert::Infallible;
use std::io;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http::header::{CONNECTION, CONTENT_TYPE, HeaderValue};
use http::{Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

use self::app::InspectedApp;
pub use self::ask::RequestBody;
use self::inspector::is_quit;
pub use self::inspector::{InspectionParts, Inspector};
pub use self::terminal::{FrameRows, frame_rows};
use crate::lock;
use crate::reply::{Reply, Unexpected};

struct Running {
    port: u16,
    closed: CancellationToken,
}

/// The server, which can be started and stopped as the setting changes.
pub struct InspectionServer {
    app: Arc<dyn InspectedApp>,
    parts: InspectionParts,
    running: Mutex<Option<Running>>,
}

impl InspectionServer {
    #[must_use]
    pub fn new(app: Arc<dyn InspectedApp>, parts: InspectionParts) -> Self {
        Self {
            app,
            parts,
            running: Mutex::default(),
        }
    }

    /// `startInspectionServer(options)`: listens on a free port and answers with it. `None` when it cannot.
    /// A server that runs keeps its port. Call it inside a tokio runtime.
    pub fn start(&self) -> Option<u16> {
        let mut running = lock(&self.running);
        if let Some(running) = &*running {
            return Some(running.port);
        }
        let (listener, port) = listen()
            .inspect_err(|error| tracing::warn!("[inspection-server] could not listen: {error}"))
            .ok()?;
        let closed = CancellationToken::new();
        let inspector = Inspector::new(Arc::clone(&self.app), self.parts.clone(), port);
        tokio::spawn(accept_connections(
            listener,
            Arc::new(inspector),
            closed.clone(),
        ));
        *running = Some(Running { port, closed });
        Some(port)
    }

    /// `stopInspectionServer()`: drops every connection and stops listening. A route that runs goes on to its
    /// end. It never waits, so the app can call it as it ends.
    pub fn stop(&self) {
        if let Some(running) = lock(&self.running).take() {
            running.closed.cancel();
        }
    }
}

impl Drop for InspectionServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn listen() -> io::Result<(TcpListener, u16)> {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    Ok((TcpListener::from_std(listener)?, port))
}

async fn accept_connections(
    listener: TcpListener,
    inspector: Arc<Inspector>,
    closed: CancellationToken,
) {
    loop {
        let accepted = tokio::select! {
            () = closed.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, _)) => {
                tokio::spawn(serve_connection(
                    stream,
                    Arc::clone(&inspector),
                    closed.clone(),
                ));
            }
            Err(error) => {
                // Too many open files, most likely. The next one may work.
                tracing::warn!("[inspection-server] could not take a connection: {error}");
                sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn serve_connection(stream: TcpStream, inspector: Arc<Inspector>, closed: CancellationToken) {
    let quits = AtomicBool::new(false);
    let service = service_fn(|request: Request<Incoming>| {
        let is_quit = is_quit(request.method().as_str(), &request.uri().to_string());
        // Before the answer, because who asked may hang up without it.
        quits.fetch_or(is_quit, Ordering::Relaxed);
        let inspector = Arc::clone(&inspector);
        async move { Ok::<_, Infallible>(respond(inspector, request, is_quit).await) }
    });
    let mut http = http1::Builder::new();
    let connection = http
        .timer(TokioTimer::new())
        .serve_connection(TokioIo::new(stream), service);
    tokio::select! {
        () = closed.cancelled() => {}
        result = connection => {
            if let Err(error) = result {
                tracing::debug!("[inspection-server] a connection ended early: {error}");
            }
        }
    }
    // Only now, so that who asked has the answer before the app is gone.
    if quits.load(Ordering::Relaxed) {
        inspector.app.quit();
    }
}

async fn respond(
    inspector: Arc<Inspector>,
    request: Request<Incoming>,
    is_quit: bool,
) -> Response<Full<Bytes>> {
    let (head, body) = request.into_parts();
    // A task of its own, so that a route goes on to its end when who asked hangs up.
    let answer = tokio::spawn(async move {
        let body = RequestBody::new(async { Some(body.collect().await.ok()?.to_bytes()) });
        let target = head.uri.to_string();
        inspector.answer(head.method.as_str(), &target, body).await
    });
    let reply = answer
        .await
        .unwrap_or_else(|error| Reply::from(Unexpected::from(error)));
    let mut response = Response::new(Full::new(Bytes::from(reply.text())));
    *response.status_mut() =
        StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    if is_quit {
        headers.insert(CONNECTION, HeaderValue::from_static("close"));
    }
    response
}
