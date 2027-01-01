//! The page of `fixtures/record/browser.ts`, which answers from a list of rules.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::{
    CommandError, DevTools, DialogResponse, EventListener, FrameOptions, FrameReply, Host, Page,
    PageEvent, Reply, Subscription, Surface, WindowState,
};
use kangentic_browser_sessions::registry::guests::{GuestPage, LoadReply};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::world::lock;

/// How the page answers a command. The first rule that matches and has turns left wins.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    on: String,
    #[serde(default)]
    having: String,
    value: Option<Value>,
    refuse: Option<String>,
    after_ms: Option<u64>,
    times: Option<u32>,
}

struct State {
    url: String,
    rules: Vec<Rule>,
    sent: Vec<(String, Value)>,
    did: Vec<String>,
    /// How a load ends.
    load: Result<(), CommandError>,
    events: Option<Arc<EventListener>>,
    commits: Vec<Arc<dyn Fn() + Send + Sync>>,
}

/// A clone is the same page.
#[derive(Clone)]
pub struct ScriptedPage(Arc<Mutex<State>>);

impl ScriptedPage {
    pub fn new(url: &str, rules: Vec<Rule>, load: Option<&str>) -> Self {
        Self(Arc::new(Mutex::new(State {
            url: url.to_owned(),
            rules,
            sent: Vec::new(),
            did: Vec::new(),
            load: load.map_or(Ok(()), |message| Err(CommandError::new(message))),
            events: None,
            commits: Vec::new(),
        })))
    }

    /// What it was sent, the oldest first.
    pub fn sent(&self) -> Vec<(String, Value)> {
        lock(&self.0).sent.clone()
    }

    pub fn did(&self) -> Vec<String> {
        lock(&self.0).did.clone()
    }

    pub fn emit(&self, method: &str, params: Value) {
        let listener = lock(&self.0).events.clone().unwrap();
        listener(PageEvent::Message {
            session: String::new(),
            method: method.to_owned(),
            params,
        });
    }

    /// Goes to the page of `direction` after the call, and says so when it `arrives`.
    pub fn go(&self, direction: &str, arrives: bool) {
        lock(&self.0).did.push(direction.to_owned());
        let (page, url) = (self.clone(), format!("http://localhost:5173/{direction}"));
        tokio::spawn(async move {
            let commits = {
                let mut state = lock(&page.0);
                state.url = url;
                state.commits.clone()
            };
            for commit in commits.iter().filter(|_| arrives) {
                commit();
            }
        });
    }
}

impl DevTools for ScriptedPage {
    fn send(&self, _: &str, method: &str, params: Option<Value>) -> Reply {
        let params = params.unwrap_or(Value::Null);
        let text = params.to_string();
        let mut state = lock(&self.0);
        state.sent.push((method.to_owned(), params));
        let rule = state.rules.iter_mut().find(|rule| {
            rule.on == method && rule.times != Some(0) && text.contains(rule.having.as_str())
        });
        let Some(rule) = rule else {
            return Box::pin(async { Ok(json!({})) });
        };
        rule.times = rule.times.map(|times| times - 1);
        let rule = rule.clone();
        Box::pin(async move {
            if let Some(after) = rule.after_ms {
                sleep(Duration::from_millis(after)).await;
            }
            match rule.refuse {
                Some(message) => Err(CommandError::new(message)),
                None => Ok(rule.value.unwrap_or_else(|| json!({}))),
            }
        })
    }

    fn listen(&self, listener: EventListener) -> Result<Subscription, CommandError> {
        lock(&self.0).events = Some(Arc::new(listener));
        Ok(Subscription::new(()))
    }
}

impl Surface for ScriptedPage {
    fn is_destroyed(&self) -> bool {
        false
    }
    fn window(&self) -> Option<WindowState> {
        None
    }
    fn take_frame(&self, _: FrameOptions) -> FrameReply {
        Box::pin(async {})
    }
}

impl Page for ScriptedPage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        None
    }
    fn zoom_factor(&self) -> f64 {
        1.0
    }
    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        Ok(false)
    }
    fn on_document_commit(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        lock(&self.0).commits.push(Arc::from(listener));
        Subscription::new(())
    }
}

impl GuestPage for ScriptedPage {
    fn url(&self) -> Result<String, CommandError> {
        Ok(lock(&self.0).url.clone())
    }
    fn is_crashed(&self) -> bool {
        false
    }
    fn set_zoom_factor(&self, _: f64) {}
    fn load(&self, url: &str) -> LoadReply {
        let mut state = lock(&self.0);
        state.did.push(format!("load {url}"));
        let ends = state.load.clone();
        Box::pin(async { ends })
    }
    fn reload(&self) -> Result<(), CommandError> {
        Ok(())
    }
    fn on_dom_ready(&self, _: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
    fn on_crash(&self, _: Box<dyn Fn(&str) + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
    fn on_gone(&self, _: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
    fn allow_unload(&self) -> Subscription {
        Subscription::new(())
    }
    fn arm_dialog(&self, _: DialogResponse) {}
    fn give_keyboard_back(&self) {}
    fn can_go(&self, _: bool) -> bool {
        false
    }
    fn go(&self, _: bool) {}
}
