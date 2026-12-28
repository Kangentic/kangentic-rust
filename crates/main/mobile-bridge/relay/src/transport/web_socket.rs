//! The two real ways to dial a relay.
//!
//! [`NetworkSockets::direct`] takes the place of Node's own `WebSocket`: no proxy, and the certificates
//! browsers agree on. [`NetworkSockets::system`] takes the place of Electron's `net.WebSocket`: the
//! computer's proxy, and the certificates the computer trusts, a company's own among them.

use std::future::{Ready, ready};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use http::{HeaderValue, Uri, header};
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::proxy::{SocksV4, SocksV5, Tunnel};
use hyper_util::rt::TokioIo;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::{WebSocketStream, client_async_with_config};
use tower_service::Service;
use url::Url;

use super::proxy::{Proxy, SystemProxy, proxy_origin};
use super::socket::{AddressError, RelaySocket, SocketEvent, SocketEvents, WebSocketStack};
use kangentic_analytics::outside::BoxError;

/// Node's limit for TCP and TLS together.
const DIRECT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the relay has to answer this end's close, before the connection is dropped.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);
/// The original has no limit. The library takes the memory for a frame as soon as its length is read, so
/// one is needed, and it is far above what a phone sends.
const MAX_MESSAGE_BYTES: usize = 128 * 1024 * 1024;
/// What Node sends. A server in front of a relay may refuse a request that names no program.
const USER_AGENT: HeaderValue = HeaderValue::from_static("node");

/// `CLOSE` without a code, and no `CLOSE` at all.
const NO_CODE: u16 = 1005;
const ABNORMAL: u16 = 1006;

#[derive(Debug, thiserror::Error)]
enum DialError {
    #[error("the connection took more than 10 s")]
    TookTooLong,
    #[error("the relay address has no host")]
    NoHost,
    #[error("the proxy is of a kind this program cannot use")]
    UnknownProxy,
}

trait Bytes: AsyncRead + AsyncWrite + Send + Unpin {}
impl<Stream: AsyncRead + AsyncWrite + Send + Unpin> Bytes for Stream {}
type Line = Box<dyn Bytes>;

/// Dials with one network setup. It is cheap to share, and sends nothing until it is told to dial.
pub struct NetworkSockets {
    runtime: Handle,
    tls: TlsConnector,
    /// `None` dials directly.
    proxy: Option<Arc<dyn SystemProxy>>,
}

impl NetworkSockets {
    /// # Errors
    /// When TLS cannot be set up.
    pub fn direct(runtime: Handle) -> Result<Self, rustls::Error> {
        let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Self::with(runtime, config, None))
    }

    /// # Errors
    /// When the computer's certificates cannot be used.
    pub fn system(runtime: Handle, proxy: Arc<dyn SystemProxy>) -> Result<Self, rustls::Error> {
        let config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_platform_verifier()?
            .with_no_client_auth();
        Ok(Self::with(runtime, config, Some(proxy)))
    }

    fn with(
        runtime: Handle,
        mut config: ClientConfig,
        proxy: Option<Arc<dyn SystemProxy>>,
    ) -> Self {
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Self {
            runtime,
            tls: TlsConnector::from(Arc::new(config)),
            proxy,
        }
    }
}

impl WebSocketStack for NetworkSockets {
    fn dial(&self, url: &Url, on_event: SocketEvents) -> Result<Arc<dyn RelaySocket>, BoxError> {
        let mut url = url.clone();
        let web_socket_scheme = match url.scheme() {
            "ws" | "http" => "ws",
            "wss" | "https" => "wss",
            _ => return Err(AddressError::Scheme.into()),
        };
        // The WebSocket schemes and the web's may take each other's place.
        let _changed = url.set_scheme(web_socket_scheme);
        if url.fragment().is_some_and(|fragment| !fragment.is_empty()) {
            return Err(AddressError::Fragment.into());
        }
        let (commands, orders) = unbounded_channel();
        let buffered = Arc::new(AtomicUsize::new(0));
        let task = Dialed {
            url,
            tls: self.tls.clone(),
            proxy: self.proxy.clone(),
            on_event,
            buffered: Arc::clone(&buffered),
        };
        self.runtime.spawn(task.run(orders));
        Ok(Arc::new(OpenSocket { commands, buffered }))
    }
}

enum Command {
    Send(Vec<u8>),
    Close,
}

struct OpenSocket {
    commands: UnboundedSender<Command>,
    buffered: Arc<AtomicUsize>,
}

impl RelaySocket for OpenSocket {
    fn send(&self, frame: Vec<u8>) {
        self.buffered.fetch_add(frame.len(), Ordering::Relaxed);
        // A connection that ended meanwhile says so in its own event.
        let _ended = self.commands.send(Command::Send(frame));
    }

    fn close(&self) {
        let _ended = self.commands.send(Command::Close);
    }

    fn buffered_amount(&self) -> usize {
        self.buffered.load(Ordering::Relaxed)
    }
}

/// How a connection ended.
struct Ending {
    code: u16,
    reason: String,
    was_clean: bool,
}

impl Ending {
    const fn abnormal(reason: String) -> Self {
        Self {
            code: ABNORMAL,
            reason,
            was_clean: false,
        }
    }
}

struct Dialed {
    url: Url,
    tls: TlsConnector,
    proxy: Option<Arc<dyn SystemProxy>>,
    on_event: SocketEvents,
    buffered: Arc<AtomicUsize>,
}

impl Dialed {
    async fn run(self, mut orders: UnboundedReceiver<Command>) {
        // Nothing can be sent before the connection is open, so the first order is a close.
        let opened = tokio::select! {
            opened = self.open() => opened,
            _ = orders.recv() => return,
        };
        let ending = match opened {
            Ok(socket) => {
                (self.on_event)(SocketEvent::Opened);
                self.carry(socket, orders).await
            }
            Err(error) => {
                tracing::debug!("relay dial: {error}");
                // Node's `WebSocket` says nothing about why. Electron's says it in the reason.
                let reason = match self.proxy {
                    None => String::new(),
                    Some(_) => format!("Error in connection establishment: {error}"),
                };
                Ending::abnormal(reason)
            }
        };
        if !ending.was_clean {
            (self.on_event)(SocketEvent::Error(None));
        }
        (self.on_event)(SocketEvent::Closed {
            code: ending.code,
            reason: ending.reason,
            was_clean: ending.was_clean,
        });
    }

    async fn open(&self) -> Result<WebSocketStream<Line>, BoxError> {
        let line = if self.proxy.is_none() {
            let connected = timeout(DIRECT_CONNECT_TIMEOUT, self.connect()).await;
            connected.map_err(|_| DialError::TookTooLong)??
        } else {
            // Electron's has no limit of its own, and the client ends a dial that takes too long.
            self.connect().await?
        };
        let mut request = self.url.as_str().into_client_request()?;
        request.headers_mut().insert(header::USER_AGENT, USER_AGENT);
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let (socket, _response) = client_async_with_config(request, line, Some(config)).await?;
        Ok(socket)
    }

    async fn connect(&self) -> Result<Line, BoxError> {
        let host = self.url.host_str().ok_or(DialError::NoHost)?;
        let port = self.url.port_or_known_default().ok_or(DialError::NoHost)?;
        let is_secure = self.url.scheme() == "wss";
        let scheme = if is_secure { "https" } else { "http" };
        let relay: Uri = format!("{scheme}://{host}:{port}/").parse()?;

        let proxy = match (&self.proxy, proxy_origin(self.url.as_str())) {
            // Settings that cannot be read are no proxy.
            (Some(system), Some(origin)) => system.resolve(&origin).await.ok().flatten(),
            _ => None,
        };
        let line = match proxy {
            Some(proxy) => self.connect_through(proxy, relay).await?,
            None => connect_to(relay).await?,
        };
        if is_secure {
            self.secure(line, host).await
        } else {
            Ok(line)
        }
    }

    async fn connect_through(&self, proxy: Proxy, relay: Uri) -> Result<Line, BoxError> {
        let address = proxy.address;
        let kind = address.scheme_str().unwrap_or("http").to_owned();
        let mut line = connect_to(with_proxy_port(&address)?).await?;
        if kind == "https" {
            line = self
                .secure(line, address.host().ok_or(DialError::NoHost)?)
                .await?;
        }
        let connected = Connected(Some(TokioIo::new(line)));
        let through = match kind.as_str() {
            "http" | "https" => {
                let mut tunnel = Tunnel::new(address, connected);
                if let Some(authorization) = proxy.authorization {
                    tunnel = tunnel.with_auth(authorization);
                }
                tunnel.call(relay).await?
            }
            "socks5" | "socks5h" => SocksV5::new(address, connected).call(relay).await?,
            "socks4" | "socks4a" => SocksV4::new(address, connected).call(relay).await?,
            _ => return Err(DialError::UnknownProxy.into()),
        };
        Ok(through.into_inner())
    }

    async fn secure(&self, line: Line, host: &str) -> Result<Line, BoxError> {
        // An IPv6 address is in brackets in a URL, and without them in a certificate.
        let name = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let secured = self.tls.connect(ServerName::try_from(name)?, line).await?;
        Ok(Box::new(secured))
    }

    /// Passes frames both ways until the connection ends.
    async fn carry(
        &self,
        socket: WebSocketStream<Line>,
        mut orders: UnboundedReceiver<Command>,
    ) -> Ending {
        let (mut sink, mut stream) = socket.split();
        let sending = async {
            // No order any more means that the client is gone.
            while let Some(Command::Send(frame)) = orders.recv().await {
                let length = frame.len();
                let sent = sink.send(Message::Binary(frame.into())).await;
                self.buffered.fetch_sub(length, Ordering::Relaxed);
                if sent.is_err() {
                    // The other half reads why, and ends the connection.
                    std::future::pending::<()>().await;
                }
            }
            let _ended = sink.close().await;
            sleep(CLOSE_TIMEOUT).await;
        };
        let receiving = async {
            let mut close_frame: Option<Option<CloseFrame>> = None;
            loop {
                match stream.next().await {
                    Some(Ok(Message::Binary(frame))) => {
                        (self.on_event)(SocketEvent::Frame(frame.to_vec()));
                    }
                    Some(Ok(Message::Ping(_))) => (self.on_event)(SocketEvent::Ping),
                    // The answer goes out with the next read, and then the server ends the connection.
                    Some(Ok(Message::Close(frame))) => close_frame = Some(frame),
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => break close_frame,
                }
            }
        };
        let close_frame = tokio::select! {
            close_frame = receiving => close_frame,
            () = sending => None,
        };
        match close_frame {
            None => Ending::abnormal(String::new()),
            Some(frame) => Ending {
                code: frame.as_ref().map_or(NO_CODE, |frame| frame.code.into()),
                reason: frame
                    .map(|frame| frame.reason.to_string())
                    .unwrap_or_default(),
                was_clean: true,
            },
        }
    }
}

async fn connect_to(address: Uri) -> Result<Line, BoxError> {
    let mut connector = HttpConnector::new();
    connector.enforce_http(false);
    connector.set_nodelay(true);
    Ok(Box::new(connector.call(address).await?.into_inner()))
}

/// The proxy's address with the port of its kind, when the settings name none.
fn with_proxy_port(address: &Uri) -> Result<Uri, BoxError> {
    let host = address.host().ok_or(DialError::NoHost)?;
    let port = address.port_u16().unwrap_or(match address.scheme_str() {
        Some("https") => 443,
        Some(kind) if kind.starts_with("socks") => 1080,
        _ => 80,
    });
    Ok(format!("http://{host}:{port}/").parse()?)
}

/// Hands a proxy's handshake the connection that is there already.
struct Connected(Option<TokioIo<Line>>);

impl Service<Uri> for Connected {
    type Response = TokioIo<Line>;
    type Error = BoxError;
    type Future = Ready<Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, _context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _proxy: Uri) -> Self::Future {
        ready(self.0.take().ok_or_else(|| DialError::NoHost.into()))
    }
}
