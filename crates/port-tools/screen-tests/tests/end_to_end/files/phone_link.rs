//! The switch of the phone link in the running program, with a stand-in relay on this computer that counts who calls it. When it breaks, the
//! computer can talk to a relay that its owner did not turn on, or a pairing code stays open after it was cancelled or the link was
//! switched off.
//!
//! No phone takes part. What a paired phone does is tested below `crates/main/mobile-bridge`.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::{Builder, Runtime};
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role as Side;

use crate::agents::Desk;
use crate::expect::{expect, poll};
use crate::folders::Data;
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::program::is_port;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "the phone link calls its relay only for a pairing with the switch on, and hangs up on cancel and on switching off",
    calls_only_when_asked,
)]);

/// What a caller may take to say what it wants.
const PATIENCE: Duration = Duration::from_secs(2);

/// One WebSocket that the program opened to the relay.
struct Dial {
    is_open: Arc<AtomicBool>,
    /// Which line of the relay it asked for. A code has its own.
    slot: Option<String>,
}

type Dials = Arc<Mutex<Vec<Dial>>>;

fn held(dials: &Dials) -> MutexGuard<'_, Vec<Dial>> {
    dials.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes every WebSocket and says nothing on it, and answers the question of the Test button. It ends when it goes away.
struct Relay {
    address: String,
    dials: Dials,
    _runtime: Runtime,
}

impl Relay {
    fn start() -> Self {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        let listener = runtime
            .block_on(TcpListener::bind("127.0.0.1:0"))
            .expect("a server");
        let port = listener.local_addr().expect("its address").port();
        let dials = Dials::default();
        runtime.spawn(answer(listener, Arc::clone(&dials)));
        Self {
            address: format!("ws://127.0.0.1:{port}/"),
            dials,
            _runtime: runtime,
        }
    }

    fn count(&self) -> usize {
        held(&self.dials).len()
    }

    fn is_open(&self, place: usize) -> bool {
        held(&self.dials)[place].is_open.load(Ordering::SeqCst)
    }

    fn slot(&self, place: usize) -> Option<String> {
        held(&self.dials)[place].slot.clone()
    }
}

/// Hears one caller after the other. So whoever called before a question is counted before the question has its answer.
async fn answer(listener: TcpListener, dials: Dials) {
    while let Ok((mut stream, _)) = listener.accept().await {
        // One that says nothing, or goes away, wants nothing.
        let Ok(Some(head)) = timeout(PATIENCE, head_of(&mut stream)).await else {
            continue;
        };
        let words = match header(&head, "sec-websocket-key") {
            Some(key) => format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                derive_accept_key(key.as_bytes())
            ),
            None => {
                let body = json!({ "version": "stand-in" }).to_string();
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
            }
        };
        let is_socket = words.starts_with("HTTP/1.1 101");
        let is_open = Arc::new(AtomicBool::new(true));
        if is_socket {
            held(&dials).push(Dial {
                is_open: Arc::clone(&is_open),
                slot: slot_of(&head),
            });
        }
        let is_told = stream.write_all(words.as_bytes()).await.is_ok();
        if is_socket {
            tokio::spawn(async move {
                if is_told {
                    listen(stream).await;
                }
                is_open.store(false, Ordering::SeqCst);
            });
        }
    }
}

/// Hears a line until the other side hangs up.
async fn listen(stream: TcpStream) {
    let mut socket = WebSocketStream::from_raw_socket(stream, Side::Server, None).await;
    while let Some(Ok(message)) = socket.next().await {
        if message.is_close() {
            return;
        }
    }
}

/// All that a caller says before its content, or nothing when it goes away.
async fn head_of(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.ok()?);
    }
    String::from_utf8(head).ok()
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = head.lines().filter_map(|line| line.split_once(':'));
    let (_, value) = lines.find(|(known, _)| known.eq_ignore_ascii_case(name))?;
    Some(value.trim())
}

/// The `slot` in the first line, such as `GET /?slot=one HTTP/1.1`.
fn slot_of(head: &str) -> Option<String> {
    let address = head.split(' ').nth(1)?;
    let (_, questions) = address.split_once('?')?;
    let slot = questions
        .split('&')
        .find_map(|one| one.strip_prefix("slot="))?;
    Some(slot.to_owned())
}

fn status(page: &Page) -> Value {
    page.evaluate("() => window.electronAPI.mobile.getStatus()")
}

/// The code that a phone would read.
fn start_pairing(page: &Page) -> String {
    page.read(
        "async () => (await window.electronAPI.mobile.startPairing()).qrUri",
        Value::Null,
    )
}

/// Why no pairing starts, or nothing when one does.
fn refusal(page: &Page) -> String {
    page.read(
        "() => window.electronAPI.mobile.startPairing().then(() => '', (error) => String(error))",
        Value::Null,
    )
}

fn switch_link(page: &Page, is_on: bool, relay: &Relay) {
    page.evaluate_with(
        "(mobileBridge) => window.electronAPI.config.set({ mobileBridge })",
        json!({ "enabled": is_on, "relayMode": "custom", "relayUrl": relay.address }),
    );
}

/// Claims that a question reaches the relay. It gets there after all that the program did before it.
#[track_caller]
fn ask_relay(page: &Page, relay: &Relay) {
    let answer = page.evaluate_with(
        "(address) => window.electronAPI.mobile.testRelay(address)",
        &relay.address,
    );
    assert_eq!(answer["reachable"], true, "{answer}");
}

fn calls_only_when_asked() {
    set_timeout(90_000);
    let relay = Relay::start();
    let name = "phone-link";
    let data = Data::new(name);
    let identity = data.path().join("mobile-bridge-identity.json");
    let settings = json!({
        "mobileBridge": { "enabled": false, "relayMode": "custom", "relayUrl": relay.address },
    });
    let desk = Desk::open(data, name, &settings, &[]);
    let page = &desk.page;

    // Switched off, a look at the link makes no key and calls nobody, and nobody gets a code.
    page.get_by_test_id("settings-button").click();
    page.get_by_role(&Role::exactly("button", "Mobile Devices"))
        .click();
    expect(&page.get_by_role(&Role::named("switch", "Mobile bridge"))).to_be_visible();
    let at_first = status(page);
    assert_eq!(at_first["enabled"], false);
    assert_eq!(at_first["pairingInProgress"], false);
    assert_eq!(at_first["relayUrl"], relay.address);
    let devices = page.evaluate("() => window.electronAPI.mobile.listDevices()");
    assert_eq!(devices, json!([]));
    assert!(refusal(page).contains("Mobile bridge is not enabled"));
    ask_relay(page, &relay);
    assert_eq!(relay.count(), 0);
    assert!(!identity.exists());

    let can_store_keys = at_first["secureStorageAvailable"] == true;
    // The port has a store for keys in the container. 0.74.0 finds no keyring there.
    if is_port() {
        assert!(can_store_keys);
    }
    switch_link(page, true, &relay);
    if can_store_keys {
        pairs_and_hangs_up(page, &relay, &identity);
    } else {
        assert!(refusal(page).contains("secure storage is unavailable"));
        ask_relay(page, &relay);
        assert_eq!(relay.count(), 0);
        assert_eq!(status(page)["pairingInProgress"], false);
    }
}

/// The link has just been switched on, and no phone is paired.
fn pairs_and_hangs_up(page: &Page, relay: &Relay, identity: &Path) {
    // Nobody is called until somebody asks for a pairing.
    ask_relay(page, relay);
    assert_eq!(relay.count(), 0);
    assert_eq!(status(page)["enabled"], true);
    assert_ne!(start_pairing(page), "");
    poll(|| relay.count()).to_be(1_usize);
    assert!(relay.is_open(0));
    assert_eq!(status(page)["pairingInProgress"], true);
    assert!(identity.exists());

    // Cancel hangs up the line of the code.
    page.evaluate("() => window.electronAPI.mobile.cancelPairing()");
    poll(|| relay.is_open(0)).to_be(false);
    assert_eq!(status(page)["pairingInProgress"], false);
    ask_relay(page, relay);
    assert_eq!(relay.count(), 1);

    // Switching off in the middle of a pairing hangs up too, and gives no new code.
    start_pairing(page);
    poll(|| relay.count()).to_be(2_usize);
    assert!(relay.is_open(1));
    // It is not the cancelled code that calls again.
    assert_ne!(relay.slot(1), relay.slot(0));
    switch_link(page, false, relay);
    poll(|| relay.is_open(1)).to_be(false);
    let at_last = status(page);
    assert_eq!(at_last["enabled"], false);
    assert_eq!(at_last["pairingInProgress"], false);
    assert!(refusal(page).contains("Mobile bridge is not enabled"));
    ask_relay(page, relay);
    assert_eq!(relay.count(), 2);
}
