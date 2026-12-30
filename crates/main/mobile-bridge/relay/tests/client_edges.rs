//! What the relay client does with a socket and a listener when something gives way.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::KeptReports;
use kangentic_analytics::outside::{BoxError, SystemClock};
use kangentic_mobile_bridge_relay::transport::relay_client::{
    NODE_STACK, NamedStack, RelayClient, RelayClientParts,
};
use kangentic_mobile_bridge_relay::transport::socket::{
    AddressError, RelaySocket, SocketEvent, SocketEvents, WebSocketStack,
};
use kangentic_protocol::crypto::random::{RandomError, RandomSource, SystemRandom};
use kangentic_protocol::transport::Transport;
use tokio::runtime::Handle;
use url::Url;

#[derive(Default)]
struct Socket {
    closes: AtomicUsize,
}

impl RelaySocket for Socket {
    fn send(&self, _: Vec<u8>) {}

    fn close(&self) {
        self.closes.fetch_add(1, Ordering::SeqCst);
    }

    fn buffered_amount(&self) -> usize {
        0
    }
}

/// Refuses every address, or keeps what it was asked for.
#[derive(Default)]
struct Stack {
    refuses: bool,
    socket: Arc<Socket>,
    events: Mutex<Vec<SocketEvents>>,
}

impl WebSocketStack for Stack {
    fn dial(&self, _: &Url, on_event: SocketEvents) -> Result<Arc<dyn RelaySocket>, BoxError> {
        if self.refuses {
            return Err(AddressError::Scheme.into());
        }
        self.events.lock().unwrap().push(on_event);
        Ok(Arc::clone(&self.socket) as Arc<dyn RelaySocket>)
    }
}

struct NoBytes;

impl RandomSource for NoBytes {
    fn fill(&self, _: &mut [u8]) -> Result<(), RandomError> {
        Err(RandomError("none left".to_owned()))
    }
}

fn client(
    stack: &Arc<Stack>,
    random: Arc<dyn RandomSource>,
    reports: &Arc<KeptReports>,
) -> RelayClient {
    RelayClient::new(RelayClientParts {
        relay_url: "wss://relay.example.com".to_owned(),
        slot_id: "slot".to_owned(),
        max_bytes_per_session: None,
        log_label: None,
        primary: NamedStack {
            name: NODE_STACK,
            sockets: Arc::clone(stack) as Arc<dyn WebSocketStack>,
        },
        fallback: None,
        on_dial_outcome: None,
        reports: Arc::clone(reports) as _,
        random,
        clock: Arc::new(SystemClock),
        runtime: Handle::current(),
    })
}

#[tokio::test(start_paused = true)]
async fn a_client_that_is_let_go_closes_its_socket_and_hears_no_more_of_it() {
    let stack = Arc::new(Stack::default());
    let client = client(&stack, Arc::new(SystemRandom), &Arc::default());
    let stop = client.on_state_change(Box::new(|_| {}));
    let connecting = client.connect();
    drop(connecting);
    drop(client);
    assert_eq!(stack.socket.closes.load(Ordering::SeqCst), 1);
    // Both come after the client, and find nothing.
    let events = stack.events.lock().unwrap();
    events[0](SocketEvent::Opened);
    stop();
}

/// The dial id tells the relay's lines apart, so no dial goes out without one.
#[tokio::test(start_paused = true)]
async fn a_computer_with_no_random_bytes_dials_nothing() {
    let stack = Arc::new(Stack::default());
    let client = client(&stack, Arc::new(NoBytes), &Arc::default());
    assert!(client.connect().await.is_err());
    assert!(stack.events.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_address_that_no_socket_takes_is_reported_as_node_names_it() {
    let stack = Arc::new(Stack {
        refuses: true,
        ..Stack::default()
    });
    let reports = Arc::new(KeptReports::default());
    let client = client(&stack, Arc::new(SystemRandom), &reports);
    assert!(client.connect().await.is_err());
    assert_eq!(reports.all()[0]["name"], "SyntaxError");
    client.close();
}
