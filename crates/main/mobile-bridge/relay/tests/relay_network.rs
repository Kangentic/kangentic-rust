//! The real dialers, against servers this file starts on 127.0.0.1. No test here reaches any other
//! computer.

use crate::common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::KeptReports;
use futures_util::{SinkExt, StreamExt};
use http::HeaderValue;
use kangentic_analytics::outside::SystemClock;
use kangentic_mobile_bridge_relay::pairing::service::{PairingEvent, PairingParts, PairingService};
use kangentic_mobile_bridge_relay::transport::factory::TransportFactory;
use kangentic_mobile_bridge_relay::transport::proxy::{
    Proxy, ProxyDecisions, ProxyLookup, SystemProxy,
};
use kangentic_mobile_bridge_relay::transport::relay_client::{
    NODE_STACK, NamedStack, RedialOptions, RelayClient, RelayClientParts, RelayDialOutcome,
};
use kangentic_mobile_bridge_relay::transport::socket::{
    AddressError, RelaySocket, SocketEvent, WebSocketStack,
};
use kangentic_mobile_bridge_relay::transport::web_socket::NetworkSockets;
use kangentic_protocol::crypto::handshake::{
    PairingInitiatorOptions, create_pairing_initiator_handshake,
};
use kangentic_protocol::crypto::primitives::X25519KeyPair;
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_protocol::crypto::slot::derive_pairing_slot_id;
use kangentic_protocol::pairing::confirm::seal_pairing_confirm;
use kangentic_protocol::transport::{Transport, TransportState};
use kangentic_protocol::version::PROTOCOL_VERSION;
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::broadcast;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::{WebSocketStream, accept_async};
use url::Url;

/// Waits until it is so, and fails after ten seconds.
async fn until(what: &str, is_so: impl Fn() -> bool) {
    let waited = timeout(Duration::from_secs(10), async {
        while !is_so() {
            sleep(Duration::from_millis(5)).await;
        }
    });
    assert!(waited.await.is_ok(), "waited too long: {what}");
}

async fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    (listener, address)
}

/// What the server does with every open connection.
#[derive(Clone)]
enum Order {
    Ping,
    Drop,
    Close(u16, &'static str),
}

/// Sends every frame back, and remembers what it saw.
struct EchoServer {
    address: String,
    seen: Arc<Mutex<Vec<String>>>,
    orders: broadcast::Sender<Order>,
}

impl EchoServer {
    async fn start() -> Self {
        let (listener, address) = listen().await;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (orders, _) = broadcast::channel(8);
        let (kept, ordered) = (Arc::clone(&seen), orders.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (kept, orders) = (Arc::clone(&kept), ordered.subscribe());
                tokio::spawn(async move {
                    if let Ok(socket) = accept_async(stream).await {
                        kept.lock().unwrap().push("opened".to_owned());
                        Self::echo(socket, orders, &kept).await;
                    }
                });
            }
        });
        Self {
            address,
            seen,
            orders,
        }
    }

    async fn echo(
        mut socket: WebSocketStream<TcpStream>,
        mut orders: broadcast::Receiver<Order>,
        seen: &Mutex<Vec<String>>,
    ) {
        loop {
            let message = tokio::select! {
                order = orders.recv() => match order {
                    Ok(Order::Ping) => Message::Ping(vec![7].into()),
                    Ok(Order::Close(code, reason)) => {
                        Message::Close(Some(CloseFrame { code: code.into(), reason: reason.into() }))
                    }
                    Ok(Order::Drop) | Err(_) => return,
                },
                message = socket.next() => match message {
                    Some(Ok(Message::Binary(frame))) => {
                        seen.lock().unwrap().push(String::from_utf8_lossy(&frame).into_owned());
                        Message::Binary(frame)
                    }
                    Some(Ok(message)) => {
                        let kind = if message.is_pong() { "pong" } else { "close" };
                        seen.lock().unwrap().push(kind.to_owned());
                        continue;
                    }
                    Some(Err(_)) | None => return,
                },
            };
            let _the_other_end_may_be_gone = socket.send(message).await;
        }
    }

    fn url(&self) -> String {
        format!("ws://{}", self.address)
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    fn opened(&self) -> usize {
        self.seen().iter().filter(|line| *line == "opened").count()
    }

    fn order(&self, order: Order) {
        assert!(self.orders.send(order).is_ok(), "nobody is connected");
    }
}

fn direct() -> Arc<dyn WebSocketStack> {
    Arc::new(NetworkSockets::direct(Handle::current()).unwrap())
}

struct Settings(Option<Proxy>);

impl SystemProxy for Settings {
    fn resolve(&self, _origin: &str) -> ProxyLookup {
        let proxy = self.0.clone();
        Box::pin(async move { Ok(proxy) })
    }
}

fn system(proxy: Option<&str>, authorization: Option<&'static str>) -> Arc<dyn WebSocketStack> {
    let proxy = proxy.map(|address| Proxy {
        address: address.parse().unwrap(),
        authorization: authorization.map(HeaderValue::from_static),
    });
    Arc::new(NetworkSockets::system(Handle::current(), Arc::new(Settings(proxy))).unwrap())
}

fn client(
    relay_url: &str,
    slot_id: &str,
    max_bytes_per_session: Option<usize>,
) -> Arc<RelayClient> {
    Arc::new(RelayClient::new(RelayClientParts {
        relay_url: relay_url.to_owned(),
        slot_id: slot_id.to_owned(),
        max_bytes_per_session,
        log_label: None,
        primary: NamedStack {
            name: NODE_STACK,
            sockets: direct(),
        },
        fallback: None,
        on_dial_outcome: None,
        reports: Arc::new(KeptReports::default()),
        random: Arc::new(SystemRandom),
        clock: Arc::new(SystemClock),
        runtime: Handle::current(),
    }))
}

fn keep_frames(transport: &RelayClient) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let frames = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&frames);
    let _stays_subscribed = transport.on_frame(Box::new(move |frame| {
        kept.lock().unwrap().push(frame.to_vec());
    }));
    frames
}

/// One socket with no client around it.
struct Watched {
    socket: Arc<dyn RelaySocket>,
    events: Arc<Mutex<Vec<SocketEvent>>>,
}

impl Watched {
    fn dial(stack: &Arc<dyn WebSocketStack>, url: &str) -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&events);
        let url = Url::parse(url).unwrap();
        let on_event = Box::new(move |event| kept.lock().unwrap().push(event));
        Self {
            socket: stack.dial(&url, on_event).unwrap(),
            events,
        }
    }

    fn events(&self) -> Vec<SocketEvent> {
        self.events.lock().unwrap().clone()
    }

    async fn opened(&self) {
        until("the connection opens", || {
            self.events().contains(&SocketEvent::Opened)
        })
        .await;
    }

    async fn ended(&self) -> Vec<SocketEvent> {
        until("the connection ends", || {
            matches!(self.events().last(), Some(SocketEvent::Closed { .. }))
        })
        .await;
        self.events()
    }
}

fn closed(code: u16, reason: &str, was_clean: bool) -> SocketEvent {
    SocketEvent::Closed {
        code,
        reason: reason.to_owned(),
        was_clean,
    }
}

fn abnormal() -> [SocketEvent; 2] {
    [SocketEvent::Error(None), closed(1006, "", false)]
}

#[tokio::test]
async fn carries_frames_and_connects_again_after_a_drop() {
    let server = EchoServer::start().await;
    let client = client(&server.url(), "test-slot", None);
    let frames = keep_frames(&client);
    client.connect().await.unwrap();
    client.send(b"hello relay").unwrap();
    until("the echo", || frames.lock().unwrap().len() == 1).await;
    assert_eq!(client.relay_ping_age_ms(), None);
    server.order(Order::Ping);
    until("the ping", || client.relay_ping_age_ms().is_some()).await;

    server.order(Order::Drop);
    until("the second connection", || server.opened() == 2).await;
    until("the client knows", || {
        client.state() == TransportState::Connected
    })
    .await;
    client.send(b"still alive").unwrap();
    until("the second echo", || frames.lock().unwrap().len() == 2).await;
    assert_eq!(
        *frames.lock().unwrap(),
        [b"hello relay".to_vec(), b"still alive".to_vec()]
    );
    client.close();
}

#[tokio::test]
async fn takes_a_new_connection_when_it_is_told_to_or_the_cap_is_reached() {
    let server = EchoServer::start().await;
    let client = client(&server.url(), "test-slot", Some(4));
    client.connect().await.unwrap();
    client.redial_now(RedialOptions {
        force: true,
        reason: Some("test"),
    });
    until("the second connection", || server.opened() == 2).await;
    until("it is open here too", || {
        client.state() == TransportState::Connected
    })
    .await;
    client.send(&[0; 5]).unwrap();
    until("the third connection", || server.opened() == 3).await;
    // The first two were closed in an orderly way, and nothing of the last frame went out.
    until("both closes", || {
        server.seen().iter().filter(|line| *line == "close").count() == 2
    })
    .await;
    assert_eq!(server.seen().len(), 5);
    client.close();
}

#[tokio::test]
async fn sends_what_is_queued_before_it_closes() {
    let server = EchoServer::start().await;
    let client = client(&server.url(), "test-slot", None);
    client.connect().await.unwrap();
    client.send(b"goodbye").unwrap();
    client.close();
    until("the close", || server.seen().len() == 3).await;
    assert_eq!(server.seen(), ["opened", "goodbye", "close"]);
}

#[tokio::test]
async fn ends_as_the_sockets_of_node_do() {
    let server = EchoServer::start().await;
    for (order, ending) in [
        (
            Order::Close(4408, "park_timeout"),
            vec![closed(4408, "park_timeout", true)],
        ),
        (Order::Drop, abnormal().to_vec()),
    ] {
        let watched = Watched::dial(&direct(), &server.url());
        watched.opened().await;
        watched.socket.send(b"one".to_vec());
        until("the echo", || watched.events().len() == 2).await;
        assert_eq!(watched.socket.buffered_amount(), 0);
        server.order(Order::Ping);
        until("the ping", || watched.events().len() == 3).await;
        until("the pong", || {
            server.seen().last().is_some_and(|line| line == "pong")
        })
        .await;
        server.order(order);
        let mut expected = vec![
            SocketEvent::Opened,
            SocketEvent::Frame(b"one".to_vec()),
            SocketEvent::Ping,
        ];
        expected.extend(ending);
        assert_eq!(watched.ended().await, expected);
    }
}

#[tokio::test]
async fn says_why_a_dial_failed_only_where_the_original_does() {
    let (listener, nobody) = listen().await;
    drop(listener);
    let refused = Watched::dial(&direct(), &format!("ws://{nobody}"))
        .ended()
        .await;
    assert_eq!(refused, abnormal());

    let (listener, busy) = listen().await;
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let _request = stream.read(&mut [0; 2048]).await;
            let answer = b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n";
            let _the_other_end_may_be_gone = stream.write_all(answer).await;
        }
    });
    let not_a_web_socket = Watched::dial(&direct(), &format!("ws://{busy}"));
    assert_eq!(not_a_web_socket.ended().await, abnormal());

    let through_system = Watched::dial(&system(None, None), &format!("ws://{busy}"));
    let ended = through_system.ended().await;
    let said = matches!(&ended[..], [SocketEvent::Error(None), SocketEvent::Closed { code: 1006, reason, was_clean: false }]
        if reason.starts_with("Error in connection establishment: ") && reason.contains("503"));
    assert!(said, "{ended:?}");
}

#[tokio::test]
async fn refuses_an_address_no_web_socket_has() {
    let dial = |url: &str| {
        let answer = direct().dial(&Url::parse(url).unwrap(), Box::new(|_| {}));
        answer
            .err()
            .and_then(|error| error.downcast::<AddressError>().ok())
    };
    assert_eq!(
        dial("ftp://127.0.0.1/"),
        Some(Box::new(AddressError::Scheme))
    );
    assert_eq!(
        dial("ws://127.0.0.1/#x"),
        Some(Box::new(AddressError::Fragment))
    );
}

#[tokio::test]
async fn a_closed_dial_says_nothing() {
    // It takes the connection and never answers.
    let (listener, address) = listen().await;
    let watched = Watched::dial(&direct(), &format!("ws://{address}"));
    let (mut stream, _) = listener.accept().await.unwrap();
    watched.socket.close();
    let mut request = Vec::new();
    stream.read_to_end(&mut request).await.unwrap();
    assert_eq!(watched.events(), []);
    let request = String::from_utf8(request).unwrap().to_lowercase();
    assert!(
        request.is_empty() || request.contains("user-agent: node\r\n"),
        "{request}"
    );
}

#[tokio::test]
async fn a_secure_dial_starts_tls_and_names_the_relay() {
    for stack in [direct(), system(None, None)] {
        let (listener, address) = listen().await;
        let port = address.rsplit(':').next().unwrap();
        let watched = Watched::dial(&stack, &format!("wss://localhost:{port}"));
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut hello = vec![0; 4096];
        let length = stream.read(&mut hello).await.unwrap();
        hello.truncate(length);
        // A TLS handshake record, with the server's name and the protocol in it as plain text.
        assert_eq!(hello[..2], [0x16, 0x03]);
        for part in [&b"localhost"[..], b"http/1.1"] {
            assert!(hello.windows(part.len()).any(|window| window == part));
        }
        drop(stream);
        let ended = watched.ended().await;
        assert!(matches!(
            ended[..],
            [
                SocketEvent::Error(None),
                SocketEvent::Closed { code: 1006, .. }
            ]
        ));
    }
}

/// An HTTP proxy that keeps the head of each request, and connects to where it asks.
async fn start_proxy() -> (String, Arc<Mutex<Vec<String>>>) {
    let (listener, address) = listen().await;
    let requests = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&requests);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            let target = head.split(' ').nth(1).unwrap().to_owned();
            kept.lock().unwrap().push(head);
            let mut relay = TcpStream::connect(target).await.unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
            tokio::spawn(async move { copy_bidirectional(&mut stream, &mut relay).await });
        }
    });
    (address, requests)
}

#[tokio::test]
async fn dials_through_the_proxy_of_the_computer() {
    let server = EchoServer::start().await;
    let (proxy, requests) = start_proxy().await;
    let stack = system(Some(&format!("http://{proxy}")), Some("Basic dXNlcjpwYXNz"));
    let watched = Watched::dial(&stack, &server.url());
    watched.opened().await;
    watched.socket.send(b"through".to_vec());
    until("the echo", || watched.events().len() == 2).await;
    assert_eq!(watched.events()[1], SocketEvent::Frame(b"through".to_vec()));
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with(&format!("CONNECT {} HTTP/1.1\r\n", server.address)));
    let authorization = "proxy-authorization: basic dxnlcjpwyxnz\r\n";
    assert!(
        requests[0].to_lowercase().contains(authorization),
        "{requests:?}"
    );
}

#[tokio::test]
async fn the_app_uses_the_proxy_once_it_knows_of_one() {
    let server = EchoServer::start().await;
    let (address, requests) = start_proxy().await;
    let proxy = Proxy {
        address: format!("http://{address}").parse().unwrap(),
        authorization: None,
    };
    let settings: Arc<dyn SystemProxy> = Arc::new(Settings(Some(proxy)));
    let outcomes = Arc::new(Mutex::new(Vec::<RelayDialOutcome>::new()));
    let kept = Arc::clone(&outcomes);
    let runtime = Handle::current();
    let proxies = ProxyDecisions::new(
        Arc::clone(&settings),
        Arc::new(SystemClock),
        runtime.clone(),
    );
    let proxies = Arc::new(proxies);
    let factory = TransportFactory {
        direct: direct(),
        system: Arc::new(NetworkSockets::system(runtime.clone(), settings).unwrap()),
        proxies: Arc::clone(&proxies),
        on_dial_outcome: Arc::new(move |outcome| kept.lock().unwrap().push(outcome)),
        reports: Arc::new(KeptReports::default()),
        random: Arc::new(SystemRandom),
        clock: Arc::new(SystemClock),
        runtime,
    };
    let client = factory.create(&server.url(), "test-slot", Some("abcd1234"));
    client.connect().await.unwrap();
    until("the settings are read", || {
        proxies.is_proxied(&server.url())
    })
    .await;
    client.redial_now(RedialOptions {
        force: true,
        reason: None,
    });
    until("the second dial", || outcomes.lock().unwrap().len() == 2).await;
    let stacks: Vec<_> = outcomes
        .lock()
        .unwrap()
        .iter()
        .map(|dial| dial.stack)
        .collect();
    assert_eq!(stacks, ["node", "chromium"]);
    assert_eq!(requests.lock().unwrap().len(), 1);
    client.close();
}

/// Joins the two connections that name one slot, and reads nothing.
async fn start_relay() -> String {
    let (listener, address) = listen().await;
    tokio::spawn(async move {
        let mut waiting: HashMap<String, WebSocketStream<TcpStream>> = HashMap::new();
        while let Ok((stream, _)) = listener.accept().await {
            let mut head = [0; 2048];
            // Read ahead of the handshake, which reads the same bytes again.
            while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                stream.peek(&mut head).await.unwrap();
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let path = head.split(' ').nth(1).unwrap();
            let asked = Url::parse("ws://relay").unwrap().join(path).unwrap();
            let slot = asked.query_pairs().find(|(name, _)| name == "slot");
            let slot = slot.unwrap().1.into_owned();
            let socket = accept_async(stream).await.unwrap();
            let Some(other) = waiting.remove(&slot) else {
                waiting.insert(slot, socket);
                continue;
            };
            let (near_sink, near_stream) = socket.split();
            let (far_sink, far_stream) = other.split();
            tokio::spawn(near_stream.forward(far_sink));
            tokio::spawn(far_stream.forward(near_sink));
        }
    });
    format!("ws://{address}")
}

#[tokio::test]
async fn pairs_a_phone_over_a_relay_and_ignores_a_wrong_token() {
    let relay = start_relay().await;
    let desktop_key = X25519KeyPair::generate(&SystemRandom).unwrap();
    let desktop_public_key = desktop_key.public_key;
    let events = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&events);
    let service = PairingService::new(PairingParts {
        static_key_pair: desktop_key,
        enroll: Box::new(|_| {}),
        on_event: Box::new(move |event| kept.lock().unwrap().push(event)),
        reports: Arc::new(KeptReports::default()),
        random: Arc::new(SystemRandom),
        clock: Arc::new(SystemClock),
        runtime: Handle::current(),
    });
    let token = service.mint_token().unwrap();
    let slot = derive_pairing_slot_id(&token.token);
    let desktop = client(&relay, &slot, None);
    desktop.connect().await.unwrap();
    service
        .start(Arc::clone(&desktop) as Arc<dyn Transport>)
        .unwrap();

    let phone = client(&relay, &slot, None);
    let answers = keep_frames(&phone);
    phone.connect().await.unwrap();
    let phone_key = X25519KeyPair::generate(&SystemRandom).unwrap();
    let handshake_with = |pairing_token: &[u8; 32]| {
        let options = PairingInitiatorOptions {
            local_static: &phone_key,
            remote_static: &desktop_public_key,
            pairing_token,
            protocol_version: PROTOCOL_VERSION,
        };
        create_pairing_initiator_handshake(&options, Arc::new(SystemRandom)).unwrap()
    };
    let wrong = handshake_with(&[0x42; 32]).write_message(b"Wrong Token Phone");
    phone.send(&wrong.unwrap()).unwrap();
    let mut handshake = handshake_with(&token.token);
    let first = handshake.write_message("Real Relay Phone".as_bytes());
    phone.send(&first.unwrap()).unwrap();
    until("the desktop's answer", || {
        !answers.lock().unwrap().is_empty()
    })
    .await;
    let answer = answers.lock().unwrap()[0].clone();
    handshake.read_message(&answer).unwrap();
    let mut finished = handshake.take_finished().unwrap();
    let confirm = seal_pairing_confirm(&mut finished.initiator_to_responder);
    phone.send(&confirm.unwrap()).unwrap();

    until("the pairing", || events.lock().unwrap().len() == 2).await;
    let events = events.lock().unwrap();
    assert!(matches!(&events[0], PairingEvent::Sas { .. }));
    assert!(
        matches!(&events[1], PairingEvent::Confirmed { display_name, .. } if display_name == "Real Relay Phone")
    );
    desktop.close();
    phone.close();
}

#[tokio::test]
async fn speaks_to_each_kind_of_proxy_in_its_own_way() {
    // The first byte of TLS, SOCKS 5 and SOCKS 4.
    for (scheme, first) in [("https", 0x16), ("socks5", 0x05), ("socks4", 0x04)] {
        let (listener, address) = listen().await;
        let stack = system(Some(&format!("{scheme}://{address}")), None);
        let watched = Watched::dial(&stack, "ws://127.0.0.1:9");
        let (mut stream, _) = listener.accept().await.unwrap();
        assert_eq!(stream.read_u8().await.unwrap(), first, "{scheme}");
        watched.socket.close();
    }
}

#[tokio::test]
async fn sends_nothing_to_a_proxy_of_a_kind_it_does_not_know() {
    let (listener, address) = listen().await;
    let stack = system(Some(&format!("quic://{address}")), None);
    let watched = Watched::dial(&stack, "ws://127.0.0.1:9");
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut sent = Vec::new();
    stream.read_to_end(&mut sent).await.unwrap();
    assert_eq!(sent, Vec::<u8>::new());
    let ended = watched.ended().await;
    assert!(matches!(
        ended.last(),
        Some(SocketEvent::Closed { code: 1006, .. })
    ));
}

/// A server of one connection that sends these messages and then reads nothing.
async fn start_deaf_server(messages: Vec<Message>) -> String {
    let (listener, address) = listen().await;
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        for message in messages {
            socket.send(message).await.unwrap();
        }
        std::future::pending::<()>().await;
    });
    format!("ws://{address}")
}

/// The relay's frames are bytes. The original drops a text.
#[tokio::test]
async fn hears_no_frame_in_a_text() {
    let text = Message::Text("hello".into());
    let bytes = Message::Binary(vec![1].into());
    let url = start_deaf_server(vec![text, bytes]).await;
    let watched = Watched::dial(&direct(), &url);
    until("the bytes", || watched.events().len() == 2).await;
    assert_eq!(
        watched.events(),
        [SocketEvent::Opened, SocketEvent::Frame(vec![1])]
    );
    watched.socket.close();
}

#[tokio::test]
async fn gives_up_on_a_relay_that_never_answers_a_goodbye() {
    let url = start_deaf_server(Vec::new()).await;
    let watched = Watched::dial(&direct(), &url);
    watched.opened().await;
    watched.socket.close();
    let mut expected = vec![SocketEvent::Opened];
    expected.extend(abnormal());
    assert_eq!(watched.ended().await, expected);
}
