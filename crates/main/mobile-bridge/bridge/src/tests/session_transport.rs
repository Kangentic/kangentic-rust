//! What a phone's session asks of its relay client reaches the real client. The socket is a fake, so nothing goes out.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_analytics::outside::{BoxError, SystemClock};
use kangentic_mobile_bridge_relay::transport::relay_client::{
    NODE_STACK, NamedStack, RelayClient, RelayClientParts,
};
use kangentic_mobile_bridge_relay::transport::socket::{
    RelaySocket, SocketEvent, SocketEvents, WebSocketStack,
};
use kangentic_protocol::crypto::random::SystemRandom;
use kangentic_protocol::transport::{Transport, TransportState};
use tokio::runtime::Handle;
use url::Url;

use crate::session::bridge_session::SessionTransport;
use crate::testing::KeptReports;

/// Seven bytes wait to go out on it.
#[derive(Default)]
struct Socket;

impl RelaySocket for Socket {
    fn send(&self, _: Vec<u8>) {}

    fn close(&self) {}

    fn buffered_amount(&self) -> usize {
        7
    }
}

#[derive(Default)]
struct Stack {
    dials: AtomicUsize,
    events: Mutex<Vec<SocketEvents>>,
}

impl WebSocketStack for Stack {
    fn dial(&self, _: &Url, on_event: SocketEvents) -> Result<Arc<dyn RelaySocket>, BoxError> {
        self.dials.fetch_add(1, Ordering::SeqCst);
        self.events.lock().unwrap().push(on_event);
        Ok(Arc::new(Socket))
    }
}

/// A session that hears nothing gives up a socket that still looks open. A dial that only asked nicely would keep it.
#[tokio::test(start_paused = true)]
async fn a_session_reads_its_own_connection_and_can_give_it_up() {
    let stack = Arc::new(Stack::default());
    let client = RelayClient::new(RelayClientParts {
        relay_url: "wss://relay.example.com".to_owned(),
        slot_id: "slot".to_owned(),
        max_bytes_per_session: None,
        log_label: None,
        primary: NamedStack {
            name: NODE_STACK,
            sockets: Arc::clone(&stack) as Arc<dyn WebSocketStack>,
        },
        fallback: None,
        on_dial_outcome: None,
        reports: Arc::new(KeptReports::default()),
        random: Arc::new(SystemRandom),
        clock: Arc::new(SystemClock),
        runtime: Handle::current(),
    });
    // The socket opens below, so nobody waits for this.
    drop(client.connect());
    stack.events.lock().unwrap()[0](SocketEvent::Opened);
    assert!(matches!(client.state(), TransportState::Connected));

    assert_eq!(SessionTransport::buffered_amount(&client), 7);
    assert_eq!(SessionTransport::relay_ping_age_ms(&client), None);
    stack.events.lock().unwrap()[0](SocketEvent::Ping);
    assert!(SessionTransport::relay_ping_age_ms(&client).is_some());
    let first = SessionTransport::current_dial_id(&client);
    assert!(first.is_some());

    SessionTransport::redial(&client, "silent");
    assert_eq!(stack.dials.load(Ordering::SeqCst), 2);
    assert_ne!(SessionTransport::current_dial_id(&client), first);
    client.close();
}
