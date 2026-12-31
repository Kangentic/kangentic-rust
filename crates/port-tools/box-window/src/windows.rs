//! The windows the core opens, each a page in the browser of `scripts/port-spec/electron-launcher.ts`.
//!
//! The core asks the window's program for all it wants of a desktop, on the topic `window.asks`
//! (`crates/shared/app-link/src/window_messages.rs`). Here there is none: a window opens, closes and takes what is done to it, the
//! display is as large as the page, the tools for developers get the main page (`own_page.rs`), and everything else is
//! refused.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_browser_pane_link::{PaneAsked, PaneServer};
use kangentic_core_link::{LinkError, Role, Window};
use kangentic_run_guard::RunGuard;
use serde::Deserialize as _;
use serde_json::value::to_raw_value;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::{OnceCell, watch};

use crate::own_page::pane_server;

/// The way of a window's page to the core, which its first load opens and its next ones keep.
type OwnWay = Arc<OnceCell<Arc<Window>>>;

pub struct Windows {
    pub(crate) guard: RunGuard,
    /// The main window's way to the core, which is this program's too.
    pub(crate) main: Arc<Window>,
    /// To whoever has the browser: `{"open": {"page": 3, "arguments": []}}` and `{"close": 3}`.
    tell: UnboundedSender<Value>,
    is_main_loaded: AtomicBool,
    beside: Mutex<HashMap<u32, OwnWay>>,
    /// The core that asks.
    run: Mutex<String>,
    /// Where the DevTools of the main page are, once somebody said so.
    tools: watch::Sender<Option<String>>,
    panes: PaneServer,
}

/// Nothing under these locks can be left half written, so a poisoned one is still good.
pub(crate) fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// As large as the page, which the launcher makes.
fn place() -> Value {
    json!({ "x": 0.0, "y": 0.0, "width": 1920.0, "height": 1080.0 })
}

impl Windows {
    /// Call it on a runtime of tokio.
    pub fn new(guard: RunGuard, main: Arc<Window>, tell: UnboundedSender<Value>) -> Self {
        let (tools, address) = watch::channel(None);
        Self {
            panes: pane_server(&main, address),
            tools,
            guard,
            main,
            tell,
            is_main_loaded: AtomicBool::new(false),
            beside: Mutex::default(),
            run: Mutex::default(),
        }
    }

    /// Lets the tools for developers drive the main page, by the address of its DevTools.
    pub fn drive_main_page(&self, address: String) {
        self.tools.send_replace(Some(address));
    }

    async fn say(&self, name: &str, message: Value) {
        let said = match to_raw_value(&message) {
            Ok(message) => self.main.ask_by_name(name, message).await.map(drop),
            Err(error) => Err(error.into()),
        };
        if let Err(error) = said {
            eprintln!("box-window: cannot say {name}: {error}");
        }
    }

    async fn happened(&self, page: Option<u32>, what: &str) {
        self.say("window.happened", json!({ "page": page, "what": what }))
            .await;
    }

    async fn stands(&self, page: Option<u32>) {
        let now = json!({
            "focused": false, "minimized": false, "maximized": false, "bounds": place(), "dark": true,
        });
        self.say("window.stands", json!({ "page": page, "now": now }))
            .await;
    }

    /// The page of a window has begun to load. Gives its way to the core. 0 is the main window's.
    pub(crate) async fn loads(&self, page: u32) -> Result<Arc<Window>, LinkError> {
        if page == 0 {
            // The first load is no news, as in the app's window.
            if self.is_main_loaded.swap(true, Ordering::Relaxed) {
                self.happened(None, "startedLoading").await;
            }
            return Ok(Arc::clone(&self.main));
        }
        let own = held(&self.beside).get(&page).cloned();
        let own = own.ok_or(LinkError::Malformed("that window is not open"))?;
        self.happened(Some(page), "startedLoading").await;
        let run = held(&self.run).clone();
        let connect = || async {
            let window = Window::connect(&self.guard, Role::Core).await?;
            let claim = to_raw_value(&json!({ "run": run, "page": page }))?;
            window.ask_by_name("window.claimPage", claim).await?.await?;
            Ok::<_, LinkError>(Arc::new(window))
        };
        Ok(Arc::clone(own.get_or_try_init(connect).await?))
    }

    /// The browser has closed the page of this window.
    pub async fn closed(&self, page: u32) {
        let was_open = held(&self.beside).remove(&page).is_some();
        if was_open {
            self.happened(Some(page), "closed").await;
        }
    }

    /// Does what the core asks, for as long as it is there.
    pub(crate) async fn answer_the_core(&self) {
        let mut asks = match self.main.follow_by_name("window.asks").await {
            Ok(asks) => asks,
            Err(error) => return eprintln!("box-window: the core asks nothing: {error}"),
        };
        // The last question that was taken up. A whole state can hold it again.
        let mut last = 0;
        loop {
            let update = match asks.next().await {
                Ok(update) => serde_json::to_value(&update).unwrap_or_default(),
                Err(error) => return eprintln!("box-window: the core asks no longer: {error}"),
            };
            if let Some(run) = update["whole"]["state"]["run"].as_str() {
                run.clone_into(&mut held(&self.run));
                self.stands(None).await;
            }
            let waiting = update["whole"]["state"]["waiting"].as_array();
            let change = &update["change"]["change"];
            let asked = waiting.into_iter().flatten();
            for ask in asked.chain((!change.is_null()).then_some(change)) {
                let id = ask["id"].as_u64().unwrap_or_default();
                if id <= last {
                    continue;
                }
                last = id;
                let done = self.take_up(&ask["call"]).await;
                let answer = match done {
                    Ok(done) => json!({ "Ok": done }),
                    Err(why) => json!({ "Err": why }),
                };
                self.say("window.answer", json!({ "id": id, "answer": answer }))
                    .await;
            }
        }
    }

    async fn take_up(&self, call: &Value) -> Result<Value, String> {
        let with = &call["with"];
        let page = with["page"]
            .as_u64()
            .and_then(|page| u32::try_from(page).ok());
        match (call["do"].as_str(), page) {
            (Some("openWindow"), Some(page)) => {
                held(&self.beside).insert(page, OwnWay::default());
                self.stands(Some(page)).await;
                let opened = json!({ "page": page, "arguments": with["arguments"] });
                // Fails only when nobody has a browser.
                let _ = self.tell.send(json!({ "open": opened }));
            }
            (Some("onWindow"), Some(page))
                if with["act"] == "close" || with["act"] == "destroy" =>
            {
                let _ = self.tell.send(json!({ "close": page }));
            }
            // The page of the main window has the number 0 in the browser, and none here.
            (Some("onWindow"), None) if with["act"] == "close" => {
                let _ = self.tell.send(json!({ "close": 0 }));
            }
            (Some("pane"), _) => {
                let asked = PaneAsked::deserialize(with).map_err(|error| error.to_string())?;
                self.panes.take(asked);
            }
            (Some("displays"), _) => {
                let display = json!({ "bounds": place(), "workArea": place() });
                return Ok(json!({ "displays": [display], "platform": "x11" }));
            }
            (Some("onWindow" | "setTitle" | "setBackground" | "setPlace"), _) => {}
            _ => return Err("the test container has no desktop".to_owned()),
        }
        Ok(Value::Null)
    }
}
