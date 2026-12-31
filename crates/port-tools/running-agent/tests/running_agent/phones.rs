//! A phone that is paired with the app: the code and the digits, what the phone sees and does
//! while an agent works, a right that it loses, what it hears while it is away, and the end of the
//! link by the owner, by the switch in the settings and by a restart.
//!
//! The relay and the phone are made here. They speak the real protocol over 127.0.0.1, so the app
//! cannot tell them from others. The expected answers are those that
//! `scripts/port-tools/checks/phone.mjs` gets from 0.74.0.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt as _, StreamExt as _};
use kangentic_artifact_viewer::bridge::messages::mobile;
use kangentic_core_link::Follower;
use kangentic_protocol::capabilities::levels::MOBILE_VIEW_VERBS;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::crypto::handshake::{
    FinishedHandshake, PairingInitiatorOptions, SessionHandshakeOptions,
    create_pairing_initiator_handshake, create_session_handshake,
};
use kangentic_protocol::crypto::primitives::{X25519KeyPair, bytes_to_hex};
use kangentic_protocol::crypto::push::{PUSH_ENVELOPE_DATA_KEY, open_push_envelope};
use kangentic_protocol::crypto::random::{SystemRandom, random_array};
use kangentic_protocol::crypto::sas::derive_short_authentication_string;
use kangentic_protocol::crypto::secretstream::{
    FrameTag, SecretstreamPair, derive_secretstream_pair,
};
use kangentic_protocol::crypto::slot::{derive_pairing_slot_id, derive_session_slot_id};
use kangentic_protocol::pairing::confirm::seal_pairing_confirm;
use kangentic_protocol::pairing::qr::decode_pairing_qr_payload;
use kangentic_protocol::version::PROTOCOL_VERSION;
use kangentic_protocol::wire::base64url::base64_url_encode;
use kangentic_protocol::wire::framing::{decode_message, encode_message};
use kangentic_protocol::wire::messages::BridgeMessage;
use kangentic_protocol::wire::session_frame::{
    SessionFrameKind, unwrap_session_frame, wrap_session_frame,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::{WebSocketStream, accept_async, client_async};

use super::agents::{also_in_the_agent, conversation_file, found, type_in_terminal};
use super::columns::heard;
use super::task_window::say_in;
use super::*;

/// What a relay closes one end with when the other has left.
const PEER_CLOSED: u16 = 4000;

/// Long enough for an end of the link that would dial again to have done so.
const NOBODY_DIALS: Duration = Duration::from_secs(3);

/// One of the two connections that name a slot.
struct End {
    number: usize,
    is_desktop: bool,
    /// The connection is closed once this is gone.
    to_it: mpsc::UnboundedSender<Message>,
    /// What it sent before the other end was there.
    parked: Vec<Message>,
}

#[derive(Default)]
struct Slots {
    ends: HashMap<String, Vec<End>>,
    last: usize,
}

impl Slots {
    fn enter(
        &mut self,
        slot: &str,
        is_desktop: bool,
        to_it: mpsc::UnboundedSender<Message>,
    ) -> usize {
        self.last += 1;
        let ends = self.ends.entry(slot.to_owned()).or_default();
        // One that dials again takes the place of its old connection, and what that one had to say
        // is gone with it.
        ends.retain(|end| end.is_desktop != is_desktop);
        for message in ends.iter_mut().flat_map(|end| end.parked.drain(..)) {
            let _the_connection_may_be_over = to_it.send(message);
        }
        ends.push(End {
            number: self.last,
            is_desktop,
            to_it,
            parked: Vec::new(),
        });
        self.last
    }

    fn pass(&mut self, slot: &str, from: usize, message: Message) {
        let Some(ends) = self.ends.get_mut(slot) else {
            return;
        };
        if let Some(other) = ends.iter().find(|end| end.number != from) {
            let _the_connection_may_be_over = other.to_it.send(message);
        } else if let Some(own) = ends.first_mut() {
            own.parked.push(message);
        }
    }

    /// The end of one connection is the end of the other.
    fn leave(&mut self, slot: &str, number: usize) {
        let is_in = |ends: &Vec<End>| ends.iter().any(|end| end.number == number);
        if self.ends.get(slot).is_some_and(is_in) {
            self.ends.remove(slot);
        }
    }
}

/// Joins the two ends of a slot, and reads nothing.
struct Relay {
    url: String,
    slots: Arc<Mutex<Slots>>,
}

impl Relay {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let slots = Arc::new(Mutex::new(Slots::default()));
        let shared = Arc::clone(&slots);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, Arc::clone(&shared)));
            }
        });
        Self { url, slots }
    }

    /// Whether the desktop waits for this phone, or talks with it.
    fn has_desktop_for(&self, phone: &Phone) -> bool {
        self.desktop_of(phone).is_some()
    }

    /// The number of the connection that the desktop has for this phone. A new one gets another.
    fn desktop_of(&self, phone: &Phone) -> Option<usize> {
        let slot = derive_session_slot_id(&phone.desktop_key, &phone.keys.public_key);
        let slots = self.slots.lock().unwrap();
        let mut ends = slots.ends.get(&slot)?.iter();
        ends.find(|end| end.is_desktop).map(|end| end.number)
    }
}

/// The path of a request, which stays to be read. `None` for a connection that ends before.
async fn path_of(stream: &TcpStream) -> Option<String> {
    let mut head = [0; 4096];
    loop {
        let length = stream
            .peek(&mut head)
            .await
            .ok()
            .filter(|length| *length > 0)?;
        let head = String::from_utf8_lossy(&head[..length]);
        if head.contains("\r\n\r\n") {
            return head.split(' ').nth(1).map(str::to_owned);
        }
        sleep(Duration::from_millis(5)).await;
    }
}

async fn tell_health(mut stream: TcpStream) {
    let _it_has_been_looked_at = stream.read(&mut [0; 4096]).await;
    answer(&mut stream, &json!({ "status": "ok", "version": "9.9.9" })).await;
}

/// Answers a request with this, and is done with the connection.
async fn answer(stream: &mut TcpStream, body: &Value) {
    let body = body.to_string();
    let answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _nobody_may_be_there = stream.write_all(answer.as_bytes()).await;
}

async fn serve(stream: TcpStream, slots: Arc<Mutex<Slots>>) {
    let Some(path) = path_of(&stream).await else {
        return;
    };
    if path.starts_with("/healthz") {
        tell_health(stream).await;
        return;
    }
    let asked = path.split_once('?').map_or("", |(_, asked)| asked);
    let named = |name: &str| {
        let mut parts = asked.split('&').filter_map(|part| part.split_once('='));
        parts.find(|(key, _)| *key == name).map(|(_, value)| value)
    };
    let (Some(slot), Some(role)) = (named("slot"), named("role")) else {
        return;
    };
    let Ok(mut socket) = accept_async(stream).await else {
        return;
    };
    let (to_it, mut outgoing) = mpsc::unbounded_channel();
    let number = slots.lock().unwrap().enter(slot, role == "desktop", to_it);
    loop {
        tokio::select! {
            message = outgoing.recv() => {
                let Some(message) = message else {
                    let close = CloseFrame { code: PEER_CLOSED.into(), reason: "".into() };
                    let _it_may_be_gone = socket.send(Message::Close(Some(close))).await;
                    // Until it has said goodbye too.
                    while let Some(Ok(_)) = socket.next().await {}
                    return;
                };
                if socket.send(message).await.is_err() {
                    break;
                }
            }
            message = socket.next() => match message {
                Some(Ok(message)) => {
                    if message.is_binary() {
                        slots.lock().unwrap().pass(slot, number, message);
                    }
                }
                Some(Err(_)) | None => break,
            },
        }
    }
    slots.lock().unwrap().leave(slot, number);
}

type Socket = WebSocketStream<TcpStream>;

async fn within<T>(what: &str, work: impl Future<Output = T>) -> T {
    let done = timeout(NEXT_WRITE, work).await;
    done.unwrap_or_else(|_| panic!("never: {what}"))
}

/// Connects as a phone does.
async fn dial(relay: &str, slot: &str) -> Socket {
    let address = relay.trim_start_matches("ws://").trim_end_matches('/');
    let stream = TcpStream::connect(address).await.unwrap();
    let asked = format!("ws://{address}/?slot={slot}&role=phone");
    let (socket, _) = client_async(asked, stream).await.unwrap();
    socket
}

/// The next frame, or `None` at the end of the connection.
async fn next_frame(socket: &mut Socket) -> Option<Vec<u8>> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Binary(frame))) => return Some(frame.to_vec()),
            Some(Ok(_)) => {}
            Some(Err(_)) | None => return None,
        }
    }
}

async fn send_frame(socket: &mut Socket, frame: Vec<u8>) {
    socket.send(Message::Binary(frame.into())).await.unwrap();
}

/// What a phone keeps of a pairing.
struct Phone {
    keys: X25519KeyPair,
    desktop_key: [u8; 32],
}

/// A phone that has shown its digits, and waits for a tap on Confirm.
struct Pairing {
    phone: Phone,
    digits: String,
    finished: FinishedHandshake,
    socket: Socket,
}

impl Pairing {
    /// Reads the code on the screen of the desktop.
    async fn begin(code: &str, name: &str) -> Self {
        let code = decode_pairing_qr_payload(code).unwrap();
        assert_eq!(code.protocol_version, PROTOCOL_VERSION);
        let keys = X25519KeyPair::generate(&SystemRandom).unwrap();
        let slot = derive_pairing_slot_id(&code.pairing_token);
        let mut socket = dial(&code.relay_address, &slot).await;
        let options = PairingInitiatorOptions {
            local_static: &keys,
            remote_static: &code.desktop_static_public_key,
            pairing_token: &code.pairing_token,
            protocol_version: PROTOCOL_VERSION,
        };
        let mut handshake =
            create_pairing_initiator_handshake(&options, Arc::new(SystemRandom)).unwrap();
        let first = handshake.write_message(name.as_bytes()).unwrap();
        send_frame(&mut socket, first).await;
        let answer = within("the desktop answers the code", next_frame(&mut socket)).await;
        handshake.read_message(&answer.unwrap()).unwrap();
        let finished = handshake.take_finished().unwrap();
        let digits = derive_short_authentication_string(&handshake.handshake_hash()).digits;
        Self {
            phone: Phone {
                keys,
                desktop_key: code.desktop_static_public_key,
            },
            digits,
            finished,
            socket,
        }
    }

    async fn confirm(&mut self) {
        let sealed = seal_pairing_confirm(&mut self.finished.initiator_to_responder).unwrap();
        send_frame(&mut self.socket, sealed).await;
    }
}

impl Phone {
    fn id(&self) -> String {
        bytes_to_hex(&self.keys.public_key)
    }

    /// Answers the handshake that the desktop began.
    async fn answer(&self, socket: &mut Socket, first: &[u8]) -> SecretstreamPair {
        let options = SessionHandshakeOptions {
            initiator: false,
            local_static: &self.keys,
            remote_static: &self.desktop_key,
            protocol_version: PROTOCOL_VERSION,
        };
        let mut handshake = create_session_handshake(&options, Arc::new(SystemRandom)).unwrap();
        handshake.read_message(first).unwrap();
        let second = handshake.write_message(&[]).unwrap();
        send_frame(
            socket,
            wrap_session_frame(SessionFrameKind::Handshake, &second),
        )
        .await;
        let finished = handshake.take_finished().unwrap();
        derive_secretstream_pair(&finished.chaining_key, false)
    }

    async fn connect(&self, relay: &Relay) -> Link<'_> {
        let slot = derive_session_slot_id(&self.desktop_key, &self.keys.public_key);
        let mut socket = dial(&relay.url, &slot).await;
        let first = within("the desktop greets the phone", next_frame(&mut socket)).await;
        let first = first.unwrap();
        let (kind, greeting) = unwrap_session_frame(&first).unwrap();
        assert!(matches!(kind, SessionFrameKind::Handshake));
        let streams = self.answer(&mut socket, greeting).await;
        Link {
            phone: self,
            socket,
            streams,
            events: Vec::new(),
            asked: 0,
            greeted: 0,
        }
    }
}

/// What came from the desktop.
enum Heard {
    Said(Value),
    /// The desktop has let go of this phone for good.
    Goodbye,
    /// The connection is over.
    Gone,
}

/// A phone while it is connected.
struct Link<'a> {
    phone: &'a Phone,
    socket: Socket,
    streams: SecretstreamPair,
    /// What the desktop told without being asked.
    events: Vec<Value>,
    asked: u32,
    /// How often the desktop looked whether the phone is there, since it connected.
    greeted: u32,
}

impl Link<'_> {
    async fn hear(&mut self) -> Heard {
        loop {
            let Some(frame) = next_frame(&mut self.socket).await else {
                return Heard::Gone;
            };
            let (kind, payload) = unwrap_session_frame(&frame).unwrap();
            if matches!(kind, SessionFrameKind::Handshake) {
                self.streams = self.phone.answer(&mut self.socket, payload).await;
                self.greeted += 1;
                continue;
            }
            let (tag, plain) = self.streams.receive.open(payload).unwrap();
            if tag == FrameTag::Final {
                return Heard::Goodbye;
            }
            let said = serde_json::to_value(decode_message(&plain).unwrap()).unwrap();
            if said["type"] == json!("event") {
                self.events.push(said["event"].clone());
            }
            return Heard::Said(said);
        }
    }

    /// The desktop's whole answer to one request.
    async fn ask(&mut self, verb: &str, payload: Value) -> Value {
        self.asked += 1;
        let number = format!("request-{}", self.asked);
        let request: BridgeMessage = BridgeMessage::CapabilityRequest {
            request_id: number.clone(),
            verb: CapabilityVerb::from_wire(verb).unwrap(),
            payload,
        };
        let plain = encode_message(&request).unwrap();
        let sealed = self.streams.send.seal(&plain, FrameTag::Message).unwrap();
        let frame = wrap_session_frame(SessionFrameKind::Application, &sealed);
        send_frame(&mut self.socket, frame).await;
        let answering = async {
            loop {
                match self.hear().await {
                    Heard::Said(said) if said["requestId"] == json!(number) => break said,
                    Heard::Said(_) => {}
                    Heard::Goodbye | Heard::Gone => panic!("the desktop left at {verb}"),
                }
            }
        };
        within(verb, answering).await
    }

    /// What the desktop gives for a request that it accepts.
    async fn get(&mut self, verb: &str, payload: Value) -> Value {
        let answer = self.ask(verb, payload).await;
        assert_eq!(answer["ok"], json!(true), "{verb}: {answer}");
        answer["payload"].clone()
    }

    /// Asks again until `is_it` holds.
    async fn get_once(
        &mut self,
        what: &str,
        verb: &str,
        payload: Value,
        is_it: impl Fn(&Value) -> bool,
    ) -> Value {
        let asking = async {
            loop {
                let answer = self.ask(verb, payload.clone()).await;
                if is_it(&answer["payload"]) {
                    break answer["payload"].clone();
                }
                sleep(Duration::from_millis(200)).await;
            }
        };
        within(what, asking).await
    }

    /// Waits for something that the desktop tells by itself.
    async fn is_told(&mut self, what: &str, is_it: impl Fn(&Value) -> bool) {
        let hearing = async {
            while !self.events.iter().any(&is_it) {
                assert!(
                    matches!(self.hear().await, Heard::Said(_)),
                    "the desktop left"
                );
            }
        };
        within(what, hearing).await;
    }

    /// Waits for the end of the connection, and says whether the desktop said goodbye before.
    async fn ends(mut self) -> bool {
        let ending = async {
            let mut was_let_go = false;
            loop {
                match self.hear().await {
                    Heard::Said(_) => {}
                    Heard::Goodbye => was_let_go = true,
                    Heard::Gone => break was_let_go,
                }
            }
        };
        within("the connection of the phone ends", ending).await
    }
}

impl AgentRun {
    async fn turn_the_link(&self, on: bool, relay: &Relay) {
        let link = json!({ "enabled": on, "relayMode": "custom", "relayUrl": relay.url });
        self.set(json!({ "mobileBridge": link })).await;
        found("the link follows its setting", async || {
            (self.link_status().await["enabled"] == json!(on)).then_some(())
        })
        .await;
    }

    async fn link_status(&self) -> Value {
        let status = self.send::<mobile::GetStatus>(json!({})).await;
        serde_json::to_value(status).unwrap()
    }

    async fn paired_phones(&self) -> Vec<Value> {
        let phones = self.send::<mobile::ListDevices>(json!({})).await;
        let phones = serde_json::to_value(phones).unwrap();
        phones.as_array().unwrap().clone()
    }

    /// The code that a phone reads.
    async fn pairing_code(&self) -> String {
        let shown = self.send::<mobile::StartPairing>(json!({})).await;
        let shown = serde_json::to_value(shown).unwrap();
        shown["qrUri"].as_str().unwrap().to_owned()
    }

    /// A phone with this name, from the code to the entry in the list.
    async fn pair_a_phone(&self, pushes: &mut Follower<Pushes>, name: &str) -> Phone {
        let mut pairing = Pairing::begin(&self.pairing_code().await, name).await;
        let id = pairing.phone.id();
        // Both screens show the same digits, for the owner to compare.
        let shown = heard(pushes, mobile::OnPairingSas::METHOD).await;
        assert_eq!(
            shown["payload"],
            json!({ "digits": pairing.digits, "phoneStaticPublicKeyHex": id })
        );
        assert_eq!(self.paired_phones().await, Vec::<Value>::new());
        pairing.confirm().await;
        let paired = heard(pushes, mobile::OnPairingConfirmed::METHOD).await;
        assert_eq!(
            paired["payload"],
            json!({ "deviceId": id, "displayName": name })
        );
        pairing.phone
    }

    async fn sees_the_phone_as(&self, state: &str) {
        found(state, async || {
            let phones = self.paired_phones().await;
            (phones[0]["connectionState"] == json!(state)).then_some(())
        })
        .await;
    }

    async fn watched_terminals(&self) -> Vec<String> {
        self.send::<mobile::GetTerminalStreams>(json!({})).await
    }

    /// The words that the page gets when a message is refused.
    async fn refusal(&self, name: &str, fields: Value) -> String {
        let fields = serde_json::value::to_raw_value(&fields).unwrap();
        let answer = self.window.ask_by_name(name, fields).await.unwrap().await;
        answer.unwrap_err().to_string()
    }
}

/// The session of the agent, once that has a conversation.
async fn session_with_a_conversation(core: &AgentRun, task: &Task) -> Value {
    found("the agent has a conversation", async || {
        let live = core.send::<sessions::List>(json!({})).await;
        let live = serde_json::to_value(live).unwrap();
        let mut live = live.as_array().unwrap().iter();
        let of_task = live.find(|one| one["taskId"] == json!(task.id))?;
        of_task["agentSessionId"]
            .is_string()
            .then(|| of_task.clone())
    })
    .await
}

/// The phone looks at the board, the terminal and the conversation of the agent, and writes to it.
async fn watches_and_writes(
    core: &AgentRun,
    link: &mut Link<'_>,
    project: &kangentic_shared_types::Project,
    task: &Task,
) -> String {
    let projects = link.get("read-board", json!({})).await;
    assert_eq!(projects["projects"][0]["id"], json!(project.id));
    assert_eq!(projects["projects"][0]["name"], json!(project.name));

    let session = session_with_a_conversation(core, task).await;
    let id = session["id"].as_str().unwrap().to_owned();
    let asked = json!({ "projectId": project.id, "view": "full" });
    let has_the_agent = |board: &Value| {
        let tasks = board["tasks"].as_array().into_iter().flatten();
        let mut tasks = tasks.filter(|one| one["id"] == json!(task.id));
        tasks.any(|one| one["title"] == json!("Fix the door") && one["session_id"] == json!(id))
    };
    let what = "the board on the phone has the task with its agent";
    link.get_once(what, "read-board", asked, has_the_agent)
        .await;

    assert_eq!(core.watched_terminals().await, Vec::<String>::new());
    let asked = json!({ "sessionId": id, "action": "subscribe" });
    let is_drawn = |stream: &Value| {
        let text = stream["scrollback"].as_str().unwrap_or_default();
        text.contains("MOCK TUI FRAME") && text.contains("at width")
    };
    link.get_once("the text of the terminal", "read-stream", asked, is_drawn)
        .await;
    // The window marks a terminal that somebody watches from a phone.
    found("the terminal is marked as watched", async || {
        (core.watched_terminals().await == [id.clone()]).then_some(())
    })
    .await;

    let conversation = session["agentSessionId"].as_str().unwrap();
    let file = conversation_file(core, &project.path, conversation);
    say_in(&file, 1, "user", "Which color has the door?");
    say_in(&file, 2, "assistant", "The door is green.");
    let asked = json!({ "sessionId": id, "action": "transcript-window", "limit": 1 });
    let has_the_answer = |window: &Value| window["totalEntries"] == json!(2);
    let what = "the conversation on the phone";
    let window = link
        .get_once(what, "read-stream", asked, has_the_answer)
        .await;
    // It asked for one entry, and gets the last.
    assert_eq!(window["startIndex"], json!(1), "{window}");
    let entries = window["entries"].to_string();
    assert!(entries.contains("The door is green."), "{entries}");
    assert!(!entries.contains("Which color"), "{entries}");

    let message = json!({ "sessionId": id, "text": "Paint it from the phone" });
    let sent = link.get("send-user-message", message).await;
    assert_eq!(sent["delivered"], json!(true), "{sent}");
    until("the agent reads the phone", LIMIT, || {
        core.has_read("Paint it from the phone")
    })
    .await;
    id
}

/// The owner lets the phone only look. It hears of that at once, and may write no more.
async fn may_only_look(core: &AgentRun, link: &mut Link<'_>, project: &str, session: &str) {
    let id = link.phone.id();
    assert_eq!(core.paired_phones().await[0]["accessLevel"], json!("full"));
    let verbs = MOBILE_VIEW_VERBS.map(CapabilityVerb::as_str);
    let asked = json!({ "deviceId": id, "capabilities": verbs });
    core.send::<mobile::SetDeviceCapabilities>(asked).await;
    let phone = core.paired_phones().await.remove(0);
    assert_eq!(phone["accessLevel"], json!("view"));
    assert_eq!(phone["capabilities"], json!(verbs));
    link.is_told("the phone hears of its rights", |event| {
        event["payload"]["change"] == json!("grant-changed")
    })
    .await;

    let message = json!({ "sessionId": session, "text": "Burn it from the phone" });
    let refused = link.ask("send-user-message", message).await;
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert_eq!(refused["code"], json!("not-granted"), "{refused}");
    let words = "Device is not authorized for verb: send-user-message";
    assert_eq!(refused["error"], json!(words));
    let board = json!({ "projectId": project, "view": "full" });
    let board = link.get("read-board", board).await;
    assert_eq!(board["grantedCapabilities"], json!(verbs));
    assert!(!core.has_read("Burn it"), "the agent got it all the same");
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_phone_is_paired_watches_an_agent_loses_a_right_and_is_let_go() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let relay = Relay::start().await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let project = core.project().await;
    let task = core.working_task().await;

    let refused = core.refusal("mobile:startPairing", json!({})).await;
    assert!(
        refused.contains("Mobile bridge is not enabled"),
        "{refused}"
    );
    core.turn_the_link(true, &relay).await;
    let status = core.link_status().await;
    assert_eq!(status["relayUrl"], json!(format!("{}/", relay.url)));
    assert_eq!(status["secureStorageAvailable"], json!(true));

    let phone = core.pair_a_phone(&mut pushes, "Phone of the test").await;
    let status = core.link_status().await;
    // The key in the code is the one that the settings show.
    let shown = json!(bytes_to_hex(&phone.desktop_key));
    assert_eq!(status["identityFingerprint"], shown);
    assert_eq!(status["pairedDeviceCount"], json!(1), "{status}");
    assert_eq!(status["pairingInProgress"], json!(false), "{status}");
    let listed = core.paired_phones().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["deviceId"], json!(phone.id()));
    assert_eq!(listed[0]["displayName"], json!("Phone of the test"));

    let mut link = phone.connect(&relay).await;
    core.sees_the_phone_as("connected").await;
    let session = watches_and_writes(&core, &mut link, &project, &task).await;
    may_only_look(&core, &mut link, &project.id, &session).await;

    core.send::<mobile::RevokeDevice>(json!({ "deviceId": phone.id() }))
        .await;
    assert!(link.ends().await, "nobody told the phone that it is out");
    assert_eq!(core.paired_phones().await, Vec::<Value>::new());
    found("no terminal is watched any more", async || {
        core.watched_terminals().await.is_empty().then_some(())
    })
    .await;
    until("the desktop has left the phone", LIMIT, || {
        !relay.has_desktop_for(&phone)
    })
    .await;
    // It would dial again for a phone that it still knows.
    sleep(NOBODY_DIALS).await;
    assert!(!relay.has_desktop_for(&phone));
    core.finish_run().await;
}

/// The phone has read the first two entries itself. It is sent the third as soon as the agent has
/// worked, and nothing more once it looks away.
async fn hears_what_is_new(
    core: &AgentRun,
    link: &mut Link<'_>,
    project: &kangentic_shared_types::Project,
    session: &Value,
) {
    let id = session["id"].as_str().unwrap();
    let conversation = session["agentSessionId"].as_str().unwrap();
    let file = conversation_file(core, &project.path, conversation);
    say_in(&file, 1, "user", "Which color has the door?");
    say_in(&file, 2, "assistant", "The door is green.");
    let asked = |action: &str| json!({ "sessionId": id, "action": action });
    link.get("read-stream", asked("subscribe")).await;
    let has_both = |window: &Value| window["totalEntries"] == json!(2);
    let what = "the conversation on the phone";
    link.get_once(what, "read-stream", asked("transcript-window"), has_both)
        .await;

    let of_conversation = |event: &Value| event["kind"] == json!("transcript");
    say_in(&file, 3, "user", "Paint it blue.");
    type_in_terminal(core, id, "Paint it blue.\r").await;
    link.is_told("the phone gets what is new", of_conversation)
        .await;
    let told = link.events.iter().find(|event| of_conversation(event));
    let told = told.unwrap().clone();
    assert_eq!(told["sessionId"], json!(id));
    let payload = &told["payload"];
    assert_eq!(payload["mode"], json!("delta"), "{told}");
    assert_eq!(payload["totalEntries"], json!(3), "{told}");
    // Not the two that it has.
    let entries = payload["upserts"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{told}");
    assert_eq!(entries[0]["index"], json!(2), "{told}");
    assert!(entries[0].to_string().contains("Paint it blue."), "{told}");

    link.get("read-stream", asked("unsubscribe")).await;
    say_in(&file, 4, "assistant", "The door is blue.");
    type_in_terminal(core, id, "Thank you.\r").await;
    until("the agent has read it", LIMIT, || {
        core.has_read("Thank you.")
    })
    .await;
    // Longer than a turn and the reading after it.
    sleep(NOBODY_DIALS).await;
    // Its answer comes after all that was sent before.
    link.get("read-board", json!({})).await;
    let told = link.events.iter().filter(|event| of_conversation(event));
    assert_eq!(told.count(), 1, "{:?}", link.events);
}

/// A file comes in two pieces, and its path is pasted into the terminal of the agent. One that the
/// phone gives up leaves nothing behind.
async fn sends_a_file(
    core: &AgentRun,
    link: &mut Link<'_>,
    project: &kangentic_shared_types::Project,
    session: &Value,
) {
    let (first, second) = ("The door ", "is green.\n");
    let size = first.len() + second.len();
    let begin = |name: &str| {
        json!({
            "action": "begin", "projectId": project.id, "filename": name,
            "mediaType": "text/plain", "sizeBytes": size,
        })
    };
    let verb = "upload-attachment";
    let id = link.get(verb, begin("door.txt")).await["uploadId"].clone();
    let piece = |offset: usize, text: &str| {
        let data = base64_url_encode(text.as_bytes());
        json!({ "action": "piece", "uploadId": id, "offset": offset, "data": data })
    };
    let of_upload = |action: &str| json!({ "action": action, "uploadId": id });

    let received = link.get(verb, piece(0, first)).await;
    assert_eq!(received, json!({ "receivedBytes": first.len() }));
    let early = link.ask(verb, of_upload("finish")).await;
    assert_eq!(early["code"], json!("upload-incomplete"), "{early}");
    let words = format!("The desktop holds {} of {size} bytes", first.len());
    assert_eq!(early["error"], json!(words));
    link.get(verb, piece(first.len(), second)).await;
    link.get(verb, of_upload("finish")).await;
    let status = link.get(verb, of_upload("status")).await;
    let whole = json!({ "receivedBytes": size, "finished": true });
    assert_eq!(status, whole);

    let given_up = link.get(verb, begin("other.txt")).await["uploadId"].clone();
    let discard = json!({ "action": "discard", "uploadId": given_up });
    let discarded = link.get(verb, discard).await;
    assert_eq!(discarded, json!({ "discarded": true }));
    let uploads = Path::new(&project.path).join(".kangentic/uploads");
    let folders = fs::read_dir(&uploads).unwrap().map(Result::unwrap);
    let folders: Vec<PathBuf> = folders
        .map(|one| one.path())
        .filter(|path| path.is_dir())
        .collect();
    assert_eq!(folders.len(), 1, "{folders:?}");
    let file = folders[0].join("door.txt");
    let kept = fs::read_to_string(&file).unwrap();
    assert_eq!(kept, format!("{first}{second}"));

    let path = file.display().to_string();
    assert!(!core.has_read(&path));
    let paste = json!({
        "action": "paste", "sessionId": session["id"], "uploadIds": [id],
    });
    let pasted = link.get(verb, paste).await;
    assert_eq!(pasted, json!({ "pasted": true }));
    until("the agent has the path", LIMIT, || core.has_read(&path)).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_phone_hears_what_is_new_in_a_conversation_and_sends_a_file_to_its_agent() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    // Bash turns the paste mode off for the program it starts, and an agent turns it on again.
    also_in_the_agent(
        &core,
        r"if (process.stdout.isTTY) process.stdout.write('\x1b[?2004h');",
    );
    let relay = Relay::start().await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let project = core.project().await;
    let task = core.working_task().await;
    // An agent that is still starting takes no file.
    core.agent_with("--session-id").await;
    let session = session_with_a_conversation(&core, &task).await;
    core.turn_the_link(true, &relay).await;
    let phone = core.pair_a_phone(&mut pushes, "Phone of the test").await;
    let mut link = phone.connect(&relay).await;
    hears_what_is_new(&core, &mut link, &project, &session).await;
    sends_a_file(&core, &mut link, &project, &session).await;
    core.finish_run().await;
}

/// Whether a program of this app runs that was started with `word`. It has the data folder among
/// its variables.
#[cfg(unix)]
fn has_program(core: &AgentRun, word: &str) -> bool {
    let data = core.folder.path().join("data");
    let own = format!("KANGENTIC_DATA_DIR={}\0", data.display());
    let mut processes = fs::read_dir("/proc").unwrap().flatten();
    processes.any(|process| {
        let read = |file: &str| fs::read(process.path().join(file)).unwrap_or_default();
        let (command, variables) = (read("cmdline"), read("environ"));
        command.split(|byte| *byte == 0).nth(1) == Some(word.as_bytes())
            && String::from_utf8_lossy(&variables).contains(&own)
    })
}

/// `/proc` is only in the container, where these tests run.
#[cfg(not(unix))]
const fn has_program(_: &AgentRun, _: &str) -> bool {
    false
}

/// The phone asks for the whole conversation, and then for one entry before the third.
async fn reads_the_conversation(link: &mut Link<'_>, session: &Value) {
    let window = json!({ "sessionId": session["id"], "action": "transcript-window" });
    let is_whole = |window: &Value| window["totalEntries"] == json!(4);
    let what = "the whole conversation on the phone";
    let whole = link
        .get_once(what, "read-stream", window.clone(), is_whole)
        .await;
    assert_eq!(whole["startIndex"], json!(0), "{whole}");
    let entries = whole["entries"].as_array().unwrap();
    let said = [
        "Which color has the door?",
        "The door is green.",
        "Paint it blue.",
        "The door is blue.",
    ];
    assert_eq!(entries.len(), said.len(), "{whole}");
    for (entry, words) in entries.iter().zip(said) {
        assert!(entry.to_string().contains(words), "{words}: {whole}");
    }

    let mut page = window;
    page["beforeIndex"] = json!(2);
    page["limit"] = json!(1);
    let page = link.get("read-stream", page).await;
    assert_eq!(page["totalEntries"], json!(4), "{page}");
    assert_eq!(page["startIndex"], json!(1), "{page}");
    assert_eq!(page["entries"], json!([entries[1]]), "{page}");
}

/// The app is killed while the phone is connected. The process that reads the conversations for the
/// phone ends by itself then, and the next app has all that the phone could read before.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_phone_reads_a_conversation_in_pages_and_reads_it_again_after_the_app_was_killed() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    let relay = Relay::start().await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let project = core.project().await;
    let task = core.working_task().await;
    core.agent_with("--session-id").await;
    let session = session_with_a_conversation(&core, &task).await;
    core.turn_the_link(true, &relay).await;
    let phone = core.pair_a_phone(&mut pushes, "Phone of the test").await;
    let mut link = phone.connect(&relay).await;
    hears_what_is_new(&core, &mut link, &project, &session).await;
    reads_the_conversation(&mut link, &session).await;

    let programs = ["search-worker", "terminals"];
    assert!(programs.iter().all(|word| has_program(&core, word)));
    core.process.kill().unwrap();
    until("the core has ended", LIMIT, || {
        core.process.try_wait().unwrap().is_some()
    })
    .await;
    until("the other programs have ended by themselves", LIMIT, || {
        !programs.iter().any(|word| has_program(&core, word))
    })
    .await;
    assert!(!link.ends().await, "the phone was let go for good");

    let folder = core.folder.path().to_owned();
    (core.process, core.window) = AgentRun::start(test_box, &folder).await;
    let mut link = phone.connect(&relay).await;
    let after = session_with_a_conversation(&core, &task).await;
    assert_eq!(after["agentSessionId"], session["agentSessionId"]);
    reads_the_conversation(&mut link, &after).await;
    core.finish_run().await;
}

/// Takes the messages to a phone that is away, in the place of the service on the internet.
struct PushService {
    address: String,
    messages: Arc<Mutex<Vec<Value>>>,
}

impl PushService {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/push", listener.local_addr().unwrap());
        let messages = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&messages);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                if let Some(message) = take_message(stream).await {
                    kept.lock().unwrap().push(message);
                }
            }
        });
        Self { address, messages }
    }

    /// What the phone reads in the first message of this kind.
    async fn message(&self, phone: &Phone, key: &[u8; 32], kind: &str) -> Value {
        found(kind, async || {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            let messages = self.messages.lock().unwrap();
            let mut read = messages.iter().filter_map(|message| {
                let sealed = message["data"][PUSH_ENVELOPE_DATA_KEY].as_str()?;
                let now = now.as_secs_f64() * 1000.0;
                let opened = open_push_envelope(key, &phone.keys.public_key, sealed, now);
                Some(serde_json::to_value(opened.unwrap()).unwrap())
            });
            read.find(|message| message["category"] == json!(kind))
        })
        .await
    }
}

/// Reads one request to its end, and answers as the service does.
async fn take_message(mut stream: TcpStream) -> Option<Value> {
    let mut said = Vec::new();
    let mut piece = [0; 4096];
    let message = loop {
        let length = stream.read(&mut piece).await.ok()?;
        if length == 0 {
            return None;
        }
        said.extend_from_slice(&piece[..length]);
        let text = String::from_utf8_lossy(&said);
        let body = text.split_once("\r\n\r\n").map(|(_, body)| body);
        // It is whole once it can be read.
        if let Some(message) = body.and_then(|body| serde_json::from_str(body).ok()) {
            break message;
        }
    };
    let taken = json!({ "data": { "status": "ok", "id": "ticket" } });
    answer(&mut stream, &taken).await;
    Some(message)
}

/// Starts a workflow with one task, and gives the id of the task.
async fn workflow_with_one_task(core: &AgentRun, project: &str, title: &str) -> String {
    let asked = json!({ "projectId": project, "sourceTaskId": null });
    let workflow = core.ask("workflow:create", asked).await;
    let place = json!({ "projectId": project, "workflowId": workflow["id"] });
    let ask = async |name: &str, more: Value| {
        let mut fields = place.clone();
        let more = more.as_object().unwrap().clone();
        fields.as_object_mut().unwrap().extend(more);
        core.ask(name, fields).await
    };
    let name = json!({ "title": "Mend the house" });
    ask("workflow:rename", name).await;
    let key = ask("workflow:addTask", json!({ "input": { "title": title } })).await;
    let route = json!({ "key": key, "swimlaneIds": [core.column("Executing").await] });
    ask("workflow:setRoute", route).await;
    ask("workflow:start", json!({ "resetTaskIds": [] })).await;
    found("the workflow has made its task", async || {
        let detail = ask("workflow:get", json!({})).await;
        let task = detail["tasks"][0]["task"]["id"].as_str();
        task.map(str::to_owned)
    })
    .await
}

/// Nobody has chosen an agent that could judge a step, so the workflow asks the owner.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_phone_that_is_away_hears_when_a_workflow_waits_and_when_it_is_complete() {
    let service = PushService::start().await;
    let address = std::ffi::OsStr::new(&service.address);
    let variables = [("KANGENTIC_PORT_TEST_PUSHES", address)];
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin_with(test_box, "claude", write_agent, &variables).await;
    let relay = Relay::start().await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let project = core.project().await;
    core.turn_the_link(true, &relay).await;
    let phone = core.pair_a_phone(&mut pushes, "Phone of the test").await;
    let mut link = phone.connect(&relay).await;
    let key: [u8; 32] = random_array(&SystemRandom).unwrap();
    let registration = json!({
        "action": "register", "expoPushToken": "ExponentPushToken[box]", "platform": "ios",
        "pushKeyBase64": base64_url_encode(&key), "acceptsClears": true,
    });
    link.get("register-push", registration).await;
    core.sees_the_phone_as("connected").await;
    // One that is connected tells its owner by itself.
    drop(link);
    found("the phone is away", async || {
        let state = core.paired_phones().await[0]["connectionState"].clone();
        (state != json!("connected")).then_some(())
    })
    .await;

    let task = workflow_with_one_task(&core, &project.id, "Hang the door").await;
    let told = service.message(&phone, &key, "input-required").await;
    assert_eq!(told["projectId"], json!(project.id));
    assert_eq!(told["taskId"], json!(task));
    assert_eq!(told["taskTitle"], json!("Hang the door"));
    let words = "Waiting on you: no Automation agent can judge this step, \
        so drag the card on when it is done.";
    assert_eq!(told["detail"], json!(words));

    let input = json!({ "taskId": task, "targetSwimlaneId": core.column("Done").await });
    let asked = json!({ "input": input, "projectId": null });
    // While its agent works, a running workflow gives a task to nobody.
    found("the owner moves the task on", async || {
        let fields = serde_json::value::to_raw_value(&asked).unwrap();
        let moving = core.window.ask_by_name("task:move", fields).await.unwrap();
        let moved = moving.await;
        if let Err(refused) = &moved {
            eprintln!("the move to Done was refused: {refused}");
        }
        moved.ok().map(drop)
    })
    .await;
    let told = service.message(&phone, &key, "workflow-complete").await;
    assert_eq!(told["projectId"], json!(project.id));
    assert_eq!(told["taskTitle"], json!("Mend the house"));
    assert_eq!(told["detail"], json!("Its task is in Done."));
    let messages = service.messages.lock().unwrap().clone();
    let carried = json!(messages).to_string();
    // The service carries the words sealed.
    for text in ["Hang the door", "Mend the house"] {
        assert!(!carried.contains(text), "{carried}");
    }
    core.finish_run().await;
}

/// A code that is given up or replaced, and questions about a phone or relay that is not there.
async fn answers_what_goes_wrong(core: &AgentRun, relay: &Relay, pushes: &mut Follower<Pushes>) {
    let test = async |address: &str| {
        let asked = json!({ "relayUrl": address });
        let answer = core.send::<mobile::TestRelay>(asked).await;
        serde_json::to_value(answer).unwrap()
    };
    let reached = test(&relay.url).await;
    assert_eq!(reached["reachable"], json!(true), "{reached}");
    assert_eq!(reached["version"], json!("9.9.9"), "{reached}");
    // Not a relay, an address outside without encryption, and one where nobody listens.
    for address in ["nonsense", "ws://example.invalid", "ws://127.0.0.1:9"] {
        let answer = test(address).await;
        assert_eq!(answer["reachable"], json!(false), "{address}: {answer}");
        assert!(answer["reason"].is_string(), "{address}: {answer}");
    }

    let first = core.pairing_code().await;
    let is_pairing = async || core.link_status().await["pairingInProgress"].clone();
    assert_eq!(is_pairing().await, json!(true));
    let second = core.pairing_code().await;
    assert_ne!(first, second);
    let ended = heard(pushes, mobile::OnPairingEnded::METHOD).await;
    let replaced = json!({ "reason": "Superseded by a new pairing attempt", "kind": "cancelled" });
    assert_eq!(ended["payload"], replaced);
    core.send::<mobile::CancelPairing>(json!({})).await;
    let ended = heard(pushes, mobile::OnPairingEnded::METHOD).await;
    let given_up = json!({ "reason": "Cancelled by user", "kind": "cancelled" });
    assert_eq!(ended["payload"], given_up);
    assert_eq!(is_pairing().await, json!(false));

    let nobody = "ab".repeat(32);
    let words = format!("No such paired device: {nobody}");
    let renamed = json!({ "deviceId": nobody, "displayName": "Nobody" });
    let refused = core.refusal("mobile:renameDevice", renamed).await;
    assert!(refused.contains(&words), "{refused}");
    let changed = json!({ "deviceId": nobody, "capabilities": ["read-board"] });
    let refused = core.refusal("mobile:setDeviceCapabilities", changed).await;
    assert!(refused.contains(&words), "{refused}");
    // One that is gone already is no fault.
    core.send::<mobile::RevokeDevice>(json!({ "deviceId": nobody }))
        .await;
    assert_eq!(core.paired_phones().await, Vec::<Value>::new());
}

/// While the list of the phones is there and cannot be read, a change of it is dropped. The owner
/// hears of that, because the page shows no error, and the list is whole afterwards.
async fn keeps_the_list_that_it_cannot_read(
    core: &AgentRun,
    pushes: &mut Follower<Pushes>,
    phone: &Phone,
) {
    let list = core.folder.path().join("data/mobile-bridge-roster.json");
    let aside = list.with_extension("aside");
    fs::rename(&list, &aside).unwrap();
    fs::create_dir(&list).unwrap();
    let name = json!({ "deviceId": phone.id(), "displayName": "Lost name" });
    core.send::<mobile::RenameDevice>(name).await;
    let told = heard(pushes, config::OnWriteFailed::METHOD).await;
    let words = told["message"].as_str().unwrap();
    assert!(words.contains("may be lost on restart"), "{told}");
    fs::remove_dir(&list).unwrap();
    fs::rename(&aside, &list).unwrap();
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_switch_cuts_a_phone_off_and_a_paired_one_is_known_after_a_restart() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    let relay = Relay::start().await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    let project = core.project().await;
    core.turn_the_link(true, &relay).await;
    answers_what_goes_wrong(&core, &relay, &mut pushes).await;

    let phone = core.pair_a_phone(&mut pushes, "Phone of the test").await;
    let name = json!({ "deviceId": phone.id(), "displayName": "Kitchen phone" });
    core.send::<mobile::RenameDevice>(name).await;
    keeps_the_list_that_it_cannot_read(&core, &mut pushes, &phone).await;
    let mut link = phone.connect(&relay).await;
    link.get("read-board", json!({})).await;
    core.sees_the_phone_as("connected").await;

    core.turn_the_link(false, &relay).await;
    // It may come back, so nobody tells it that it is out.
    assert!(!link.ends().await, "the phone was let go for good");
    until("the desktop has left the relay", LIMIT, || {
        !relay.has_desktop_for(&phone)
    })
    .await;
    sleep(NOBODY_DIALS).await;
    assert!(!relay.has_desktop_for(&phone));

    core.turn_the_link(true, &relay).await;
    let mut link = phone.connect(&relay).await;
    link.get("read-board", json!({})).await;
    let fingerprint = core.link_status().await["identityFingerprint"].clone();

    core.finish_run().await;
    assert!(!link.ends().await, "the phone was let go for good");
    let folder = core.folder.path().to_owned();
    (core.process, core.window) = AgentRun::start(test_box, &folder).await;
    let mut link = phone.connect(&relay).await;
    let projects = link.get("read-board", json!({})).await;
    assert_eq!(projects["projects"][0]["id"], json!(project.id));
    core.sees_the_phone_as("connected").await;
    let status = core.link_status().await;
    assert_eq!(status["identityFingerprint"], fingerprint);
    let listed = core.paired_phones().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["displayName"], json!("Kitchen phone"));
    core.finish_run().await;
}

/// A sleep can end every connection without a word. So a computer that wakes dials again for a
/// phone that is away, and one that wakes or is unlocked looks at once whether a connected phone is
/// still there. By itself it looks every two minutes.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_computer_that_wakes_or_is_unlocked_looks_for_its_phones_at_once() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let relay = Relay::start().await;
    let mut pushes = core.window.follow::<Pushes>().await.unwrap();
    core.turn_the_link(true, &relay).await;
    let phone = core.pair_a_phone(&mut pushes, "Phone of the test").await;
    let system_says = async |event: &str| {
        core.ask("window.systemTold", json!({ "event": event }))
            .await;
    };

    let waits = async || relay.desktop_of(&phone);
    let before = found("the desktop waits for the phone", waits).await;
    system_says("wakes").await;
    found("the desktop dials again", async || {
        relay.desktop_of(&phone).filter(|now| *now != before)
    })
    .await;

    let mut link = phone.connect(&relay).await;
    link.get("read-board", json!({})).await;
    core.sees_the_phone_as("connected").await;
    let line = relay.desktop_of(&phone);
    for event in ["unlocked", "wakes"] {
        let greeted = link.greeted;
        system_says(event).await;
        let looks = async {
            while link.greeted == greeted {
                link.get("read-board", json!({})).await;
                sleep(Duration::from_millis(100)).await;
            }
        };
        within(event, looks).await;
        link.get("read-board", json!({})).await;
    }
    // A phone that answers keeps its connection.
    assert_eq!(relay.desktop_of(&phone), line);
    core.finish_run().await;
}

/// The rows and files that an earlier run of the app left: an upload that nobody used, more runs of
/// automations than are kept, and a tool whose time was counted wrong.
fn leave_old_things(
    core: &AgentRun,
    project: &kangentic_shared_types::Project,
    (door, lid): (&str, &str),
) {
    let events = [
        json!({ "ts": 1000, "type": "tool_start", "tool": "Bash", "toolId": "t" }),
        json!({ "ts": 4000, "type": "tool_end", "tool": "Bash", "toolId": "t" }),
    ];
    let session = Path::new(&project.path).join(".kangentic/sessions/ended");
    fs::create_dir_all(&session).unwrap();
    let events = events.map(|event| format!("{event}\n")).concat();
    fs::write(session.join("events.jsonl"), events).unwrap();

    let databases = core.folder.path().join("data/projects");
    let database = Connection::open(databases.join(format!("{}.db", project.id))).unwrap();
    // The database of another project, whose workflow has the lid as a task.
    let other = databases.join("house.db");
    database
        .execute("VACUUM INTO ?1", [other.to_str().unwrap()])
        .unwrap();
    let workflow = "INSERT INTO workflows (id, title, state, created_at)
                    VALUES ('w', 'Mend the house', 'paused', '2026-01-01T00:00:00.000Z')";
    let other = Connection::open(other).unwrap();
    other.execute_batch(workflow).unwrap();

    let run = "INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id,
                 swimlane_id, trigger, status, started_at)";
    let counted = json!([{
        "toolName": "Bash", "callCount": 1, "totalDurationMs": 9000, "interruptedCount": 0,
    }]);
    let rows = format!(
        "UPDATE tasks SET workflow_id = 'w', workflow_project_id = 'house' WHERE id = '{lid}';
         {run} VALUES
           ('of-lid', 'a', 'Tell', 'notify', '{lid}', 'gone', 'turn_end', 'succeeded',
            '2026-01-01T00:00:00.000Z'),
           ('of-door', 'a', 'Tell', 'notify', '{door}', 'gone', 'turn_end', 'succeeded',
            '2026-01-01T00:00:00.000Z');
         WITH RECURSIVE counted(number) AS (
           SELECT 1 UNION ALL SELECT number + 1 FROM counted WHERE number < 200
         )
         {run} SELECT 'new-' || number, 'a', 'Tell', 'notify', '{door}', 'gone', 'turn_end',
           'succeeded', '2026-02-01T00:00:00.000Z' FROM counted;
         INSERT INTO sessions (id, task_id, session_type, command, cwd, status, started_at,
           tool_breakdown)
         VALUES ('ended', '{door}', 'claude_agent', 'claude', '/', 'exited',
           '2026-01-01T00:00:00.000Z', '{counted}');
         DELETE FROM schema_meta WHERE key = 'tool_breakdown_duration_repair';"
    );
    database.execute_batch(&rows).unwrap();
}

/// What only a start does. A workflow can be in another project than its task, and as long as it is
/// not done it reads the runs of that task.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_start_clears_old_uploads_and_runs_and_counts_the_times_of_tools_again() {
    let test_box = TestBox::here().unwrap();
    let mut core = AgentRun::begin(test_box).await;
    let project = core.project().await;
    let door = core.new_task("Fix the door").await;
    let lid = core.new_task("Paint the lid").await;
    core.finish_run().await;
    leave_old_things(&core, &project, (door.as_str(), lid.as_str()));
    // The names begin with a time in base 36. These are of 2020 and of 2059.
    let [old, new] = ["kf12ot8g", "zzzzzzzz"].map(|time| {
        let uploads = Path::new(&project.path).join(".kangentic/uploads");
        let folder = uploads.join(format!("{time}-{}", "a".repeat(22)));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("door.txt"), "green").unwrap();
        folder
    });

    let folder = core.folder.path().to_owned();
    (core.process, core.window) = AgentRun::start(test_box, &folder).await;
    let file = folder.join(format!("data/projects/{}.db", project.id));
    let read = |sql: &str| -> String {
        let database = Connection::open_with_flags(&file, OpenFlags::SQLITE_OPEN_READ_ONLY);
        let database = database.unwrap();
        database.busy_timeout(LIMIT).unwrap();
        database.query_row(sql, [], |row| row.get(0)).unwrap()
    };
    until("the time of the tool is right", LIMIT, || {
        let counted = read("SELECT tool_breakdown FROM sessions WHERE id = 'ended'");
        let counted: Value = serde_json::from_str(&counted).unwrap();
        counted[0]["totalDurationMs"].as_f64() == Some(3000.0)
    })
    .await;
    // Of the old ones only the run that the workflow reads.
    let old_runs = "SELECT COALESCE(group_concat(id), '') FROM automation_runs
                    WHERE id LIKE 'of-%'";
    until("the old run of the door is gone", LIMIT, || {
        read(old_runs) == "of-lid"
    })
    .await;
    assert!(!old.exists(), "nobody used it for years");
    assert!(new.exists(), "it is not a day old");
    core.finish_run().await;
}
