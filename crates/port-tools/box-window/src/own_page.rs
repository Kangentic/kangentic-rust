//! The page of the main window for the tools for developers, which run in the core.
//!
//! On Windows the app's window gives them its own page (`own_page.rs` of `crates/main/browser/pane`). Here that page is in the
//! Chromium of the end to end specs, so this takes it over by the address of its DevTools. Everything between is the
//! app's own: the line of `kangentic-browser-pane-link`, the driver and the server.
//!
//! As there, nothing that closes, hides, moves or loads a pane does anything, because the page is the app's.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use futures_util::{SinkExt, StreamExt};
use kangentic_browser_pane::{
    Answer, CdpEventSender, CdpEvents, Pane, PaneClient, PaneError, PaneEvent, PaneState, Place,
    Rect, Reply, ReplyTo, UnavailablePanes, cdp_events, reply,
};
use kangentic_browser_pane_link::{Back, MAIN_WINDOW, PaneNews, PaneServer, Saying};
use kangentic_core_link::Window;
use serde::Deserialize;
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, client_async};

use crate::windows::held;

/// The way back to the core for what the page says.
struct ToCore(Weak<Window>);

impl Back for ToCore {
    fn say(&self, news: PaneNews) -> Saying {
        let core = self.0.upgrade();
        Box::pin(async move {
            let news = to_raw_value(&news).ok()?;
            let answer = core?
                .ask_by_name("window.panesSaid", news)
                .await
                .ok()?
                .await
                .ok()?;
            serde_json::from_str(answer.get()).ok()
        })
    }
}

/// Answers what the core asks of panes. The main window's page is the only one here, once `address` names its DevTools.
pub(crate) fn pane_server(
    core: &Arc<Window>,
    address: watch::Receiver<Option<String>>,
) -> PaneServer {
    let runtime = Handle::current();
    let of_pages = runtime.clone();
    PaneServer::new(
        Arc::new(UnavailablePanes),
        Arc::new(|_| None),
        Arc::new(ToCore(Arc::downgrade(core))),
        runtime,
    )
    .with_own_pages(Arc::new(move |window, client| {
        if window != MAIN_WINDOW {
            return Reply::ready(Err(PaneError::BadWindow));
        }
        let (to, taken) = reply();
        let mut address = address.clone();
        of_pages.spawn(async move {
            // It is told once Chromium is there. The core gives up by itself when that takes too long.
            let Ok(address) = address
                .wait_for(Option::is_some)
                .await
                .map(|address| address.clone())
            else {
                return;
            };
            to.send(take_over(&address.unwrap_or_default(), client).await);
        });
        taken
    }))
}

/// What the page's DevTools sent: an answer with the number of its call, or an event.
#[derive(Deserialize)]
struct Heard<'a> {
    id: Option<u64>,
    method: Option<&'a str>,
    #[serde(rename = "sessionId")]
    session: Option<&'a str>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    error: Option<Refusal>,
}

#[derive(Deserialize)]
struct Refusal {
    code: Option<i64>,
    message: String,
}

struct Listener {
    methods: Vec<Arc<str>>,
    events: CdpEventSender,
}

struct Shared {
    client: Arc<dyn PaneClient>,
    state: Mutex<PaneState>,
    last: AtomicU64,
    waiting: Mutex<HashMap<u64, ReplyTo<String>>>,
    listeners: Mutex<HashMap<u64, Listener>>,
}

impl Shared {
    fn next(&self) -> u64 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn hear(&self, text: &str) {
        let Ok(heard) = serde_json::from_str::<Heard<'_>>(text) else {
            return eprintln!("box-window: the page's DevTools sent something that cannot be read");
        };
        if let Some(call) = heard.id {
            let waiting = held(&self.waiting).remove(&call);
            if let Some(waiting) = waiting {
                waiting.send(match heard.error {
                    Some(Refusal { code, message }) => Err(PaneError::Command { code, message }),
                    None => Ok(heard.result.map_or("{}", RawValue::get).to_owned()),
                });
            }
        } else if let Some(method) = heard.method {
            let params = heard.params.map_or("{}", RawValue::get);
            if method == "Page.frameNavigated" {
                self.navigated(params);
            }
            for listener in held(&self.listeners).values() {
                if let Some(method) = listener.methods.iter().find(|wanted| &***wanted == method) {
                    let session = heard.session.map(str::to_owned);
                    listener
                        .events
                        .send(Arc::clone(method), session, params.to_owned());
                }
            }
        }
    }

    /// Another document has taken the page over, which a picture that is being taken has to know.
    fn navigated(&self, params: &str) {
        let params: Value = serde_json::from_str(params).unwrap_or_default();
        let frame = &params["frame"];
        if let (Some(url), None) = (frame["url"].as_str(), frame.get("parentId")) {
            let event = PaneEvent::NavigationCommitted {
                url: url.to_owned(),
                is_error_page: false,
            };
            held(&self.state).apply(&event);
            self.client.event(event);
        }
    }
}

async fn take_over(address: &str, client: Arc<dyn PaneClient>) -> Result<Arc<dyn Pane>, PaneError> {
    let unreachable = |error: String| PaneError::Unreadable { message: error };
    let host = address.trim_start_matches("ws://").split('/').next();
    let stream = TcpStream::connect(host.unwrap_or_default()).await;
    let stream = stream.map_err(|error| unreachable(error.to_string()))?;
    let connected = client_async(address, stream).await;
    let (socket, _) = connected.map_err(|error| unreachable(error.to_string()))?;
    let shared = Arc::new(Shared {
        client,
        state: Mutex::default(),
        last: AtomicU64::new(0),
        waiting: Mutex::default(),
        listeners: Mutex::default(),
    });
    let (say, said) = unbounded_channel();
    let line = tokio::spawn(run(socket, said, Arc::clone(&shared))).abort_handle();
    let page = OwnPage { shared, say, line };
    page.send(None, "Page.enable", Value::Null).await?;
    let tree = page.send(None, "Page.getFrameTree", Value::Null).await?;
    if let Some(url) = tree["frameTree"]["frame"]["url"].as_str() {
        url.clone_into(&mut held(&page.shared.state).url);
    }
    Ok(Arc::new(page))
}

async fn run(
    mut socket: WebSocketStream<TcpStream>,
    mut said: UnboundedReceiver<Message>,
    shared: Arc<Shared>,
) {
    loop {
        tokio::select! {
            heard = socket.next() => match heard {
                Some(Ok(Message::Text(text))) => shared.hear(text.as_str()),
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            say = said.recv() => match say {
                Some(say) => if socket.send(say).await.is_err() {
                    break;
                },
                None => break,
            },
        }
    }
    // First, so that nothing is asked after the list of who waits is empty. Each of them hears that the page is closed.
    drop(said);
    held(&shared.waiting).clear();
    held(&shared.listeners).clear();
}

/// Dropping it lets go of the page and leaves it as it is.
struct OwnPage {
    shared: Arc<Shared>,
    say: UnboundedSender<Message>,
    line: AbortHandle,
}

impl Drop for OwnPage {
    fn drop(&mut self) {
        self.line.abort();
    }
}

/// What a pane can be told and the app's own page is not.
fn left_alone() -> Reply<()> {
    Reply::ready(Ok(()))
}

impl Pane for OwnPage {
    fn state(&self) -> PaneState {
        held(&self.shared.state).clone()
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        let call = self.shared.next();
        let mut asked = json!({ "id": call, "method": method });
        if !params.is_null() {
            asked["params"] = params;
        }
        if let Some(session) = session.filter(|session| !session.is_empty()) {
            asked["sessionId"] = session.into();
        }
        let (to, answer) = reply();
        held(&self.shared.waiting).insert(call, to);
        if self.say.send(Message::text(asked.to_string())).is_err() {
            // The line has ended, and nobody else would take it out again.
            held(&self.shared.waiting).remove(&call);
        }
        Answer::from_text(answer)
    }

    fn events(&self, methods: &[&str]) -> Reply<CdpEvents> {
        let number = self.shared.next();
        let shared = Arc::downgrade(&self.shared);
        let (sender, events) = cdp_events(move || {
            if let Some(shared) = shared.upgrade() {
                held(&shared.listeners).remove(&number);
            }
        });
        let listener = Listener {
            methods: methods.iter().map(|method| Arc::from(*method)).collect(),
            events: sender,
        };
        held(&self.shared.listeners).insert(number, listener);
        if self.say.is_closed() {
            // The line has ended, and nobody else would take it out again. Dropping `events` does.
            return Reply::ready(Err(PaneError::Closed));
        }
        Reply::ready(Ok(events))
    }

    fn place(&self, _: Rect) -> Reply<()> {
        left_alone()
    }

    fn cut(&self, _: Vec<Rect>) -> Reply<()> {
        left_alone()
    }

    fn show(&self) -> Reply<()> {
        left_alone()
    }

    fn hide(&self) -> Reply<()> {
        left_alone()
    }

    fn raise(&self) -> Reply<()> {
        left_alone()
    }

    fn focus(&self) -> Reply<()> {
        left_alone()
    }

    fn move_to(&self, _: Place) -> Reply<()> {
        left_alone()
    }

    fn window_moved(&self) -> Reply<()> {
        left_alone()
    }

    fn close(&self) -> Reply<()> {
        left_alone()
    }

    fn navigate(&self, _: &str) -> Reply<()> {
        left_alone()
    }

    fn reload(&self) -> Reply<()> {
        left_alone()
    }

    fn stop(&self) -> Reply<()> {
        left_alone()
    }

    fn go_back(&self) -> Reply<()> {
        left_alone()
    }

    fn go_forward(&self) -> Reply<()> {
        left_alone()
    }

    fn set_zoom(&self, _: f64) -> Reply<()> {
        left_alone()
    }

    fn set_muted(&self, _: bool) -> Reply<()> {
        left_alone()
    }

    fn set_user_agent(&self, _: &str) -> Reply<()> {
        left_alone()
    }
}
