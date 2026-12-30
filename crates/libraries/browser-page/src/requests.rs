//! What a page asks of a server: who hears of it, and who answers in place of the server.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError, Weak, mpsc};

use _rustwright::{RustwrightPage, RwError};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::page::{COMMAND, EVENTS_LOST, lost};
use crate::{Page, Result};

/// Something that a page asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub url: String,
    /// What it is for, such as `document`, `script` or `fetch`.
    pub kind: String,
}

impl Request {
    fn of(event: &Value, kind: &Value) -> Self {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        Self {
            method: text(&event["request"]["method"]),
            url: text(&event["request"]["url"]),
            kind: text(kind).to_lowercase(),
        }
    }
}

/// What the page asks for. An address that has its content in itself (`data:`) asks nobody. In place of events that were lost comes a
/// request whose address says so.
pub(crate) fn requested(method: &str, event: &Value) -> Option<Request> {
    let mut request = Request::of(event, &event["type"]);
    if method == EVENTS_LOST {
        request.url = lost(event);
    }
    (!request.url.starts_with("data:")).then_some(request)
}

/// A request that waits for its answer. One that never gets any waits for as long as the page is there, so a test can hold it back.
pub struct Route {
    /// Its kind is `xhr` for a `fetch` too, because the browser does not tell them apart here. `Page::on_request` does.
    pub request: Request,
    id: Value,
    engine: RustwrightPage,
}

impl Route {
    fn answer(&self, method: &str, mut answer: Value) -> Result<()> {
        answer["requestId"] = self.id.clone();
        match self.engine.send_command(method, answer, COMMAND) {
            // Its page has loaded another one. As in Playwright, that is no failure of who answers.
            Err(RwError::Cdp { message, .. }) if message.contains("Invalid InterceptionId") => {
                Ok(())
            }
            answered => Ok(answered.map(drop)?),
        }
    }

    /// Answers in place of the server, with these two headers and no other. So a page of another address may not read it, where Playwright
    /// adds the headers that allow it.
    pub fn fulfill(self, status: u16, content_type: &str, body: &[u8]) -> Result<()> {
        let headers = json!([
            { "name": "content-type", "value": content_type },
            { "name": "content-length", "value": body.len().to_string() },
        ]);
        let answer = json!({ "responseCode": status, "responseHeaders": headers, "body": STANDARD.encode(body) });
        self.answer("Fetch.fulfillRequest", answer)
    }

    /// Lets it fail as it does without a network.
    pub fn abort(self) -> Result<()> {
        self.answer("Fetch.failRequest", json!({ "errorReason": "Failed" }))
    }

    /// Lets the server answer.
    pub fn continue_(self) -> Result<()> {
        self.answer("Fetch.continueRequest", json!({}))
    }
}

type Wanted = dyn Fn(&Request) -> bool + Send + Sync;
type Handler = dyn Fn(Route) + Send + Sync;

#[derive(Clone)]
struct Rule {
    id: RouteId,
    is_wanted: Arc<Wanted>,
    handler: Arc<Handler>,
}

/// Names what `Page::route` has added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteId(usize);

/// Who answers for the servers of a page.
#[derive(Default)]
pub(crate) struct Routes {
    rules: Vec<Rule>,
    added: usize,
}

impl Routes {
    fn handler_of(&self, request: &Request) -> Option<Arc<Handler>> {
        let rules = self.rules.iter().rev();
        rules
            .filter(|rule| (rule.is_wanted)(request))
            .map(|rule| Arc::clone(&rule.handler))
            .next()
    }
}

/// Whether an event tells of a request that waits. In place of events that were lost comes one that tells of none. Their requests wait
/// for ever, so whoever waits for such an answer fails.
fn is_paused(method: &str) -> bool {
    method != EVENTS_LOST
}

/// Hands a request that waits to who answers it.
fn answer_one(event: &Value, engine: RustwrightPage, routes: &Mutex<Routes>) {
    let route = Route {
        request: Request::of(event, &event["resourceType"]),
        id: event["requestId"].clone(),
        engine,
    };
    // Where a server sends a request on to another address, that one is asked too, as in Playwright.
    let is_sent_on = event["redirectedRequestId"].is_string();
    let handler = routes
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .handler_of(&route.request)
        .filter(|_| !is_sent_on);
    match handler {
        Some(handler) => handler(route),
        // It fails when the page is gone, and then nobody waits for it.
        None => drop(route.continue_()),
    }
}

/// Does that for each of them until the page is gone. It holds neither the page nor its rules, because a rule can hold a request, and that
/// one its page.
fn answer_all(
    paused: &mpsc::Receiver<Value>,
    engine: &_rustwright::RustwrightWeakPage,
    routes: &Weak<Mutex<Routes>>,
) {
    for event in paused {
        let page = engine.upgrade().zip(routes.upgrade());
        let Some((engine, routes)) = page else { return };
        // Who panics here has printed why. Its request waits for ever, and the ones after it still get their answer.
        drop(catch_unwind(AssertUnwindSafe(|| {
            answer_one(&event, engine, &routes);
        })));
    }
}

impl Page {
    /// Hands each request of the page to the listener, those of its frames too. A frame of another site has requests of its own, which
    /// nobody hears here.
    pub fn on_request(&self, listener: impl Fn(&Request) + Send + 'static) -> Result<()> {
        self.on_event(&["Network.requestWillBeSent"], move |method, event| {
            if let Some(request) = requested(method, event) {
                listener(&request);
            }
        });
        self.send("Network.enable", json!({})).map(drop)
    }

    /// Hands each request that `is_wanted` says yes to over to the handler, in place of the server. Of two that want it, the one that was
    /// added last gets it. The handler runs on a thread of the page, one request after the other: to answer later, it keeps the `Route`.
    /// When one of the two panics, that request gets no answer.
    ///
    /// It hears the page itself and its frames from the same site.
    pub fn route(
        &self,
        is_wanted: impl Fn(&Request) -> bool + Send + Sync + 'static,
        handler: impl Fn(Route) + Send + Sync + 'static,
    ) -> Result<RouteId> {
        let mut routes = self.routes();
        if routes.added == 0 {
            let (paused, waiting) = mpsc::channel();
            self.on_event(&["Fetch.requestPaused"], move |method, event| {
                // That some were lost is no request. Who hears the console is told of it.
                if is_paused(method) {
                    // The other end goes only with the page.
                    drop(paused.send(event.clone()));
                }
            });
            let (engine, known) = (self.engine().downgrade(), self.weak_routes());
            std::thread::spawn(move || answer_all(&waiting, &engine, &known));
        }
        routes.added += 1;
        let id = RouteId(routes.added);
        routes.rules.push(Rule {
            id,
            is_wanted: Arc::new(is_wanted),
            handler: Arc::new(handler),
        });
        let is_first = routes.rules.len() == 1;
        drop(routes);
        let held = if is_first {
            self.hold_requests()
        } else {
            Ok(())
        };
        if held.is_err() {
            // It hears nothing. Left there, it would also keep the next one from being the first.
            self.routes().rules.retain(|rule| rule.id != id);
        }
        held.map(|()| id)
    }

    fn hold_requests(&self) -> Result<()> {
        // What the browser has kept is asked of nobody.
        self.send("Network.setCacheDisabled", json!({ "cacheDisabled": true }))?;
        let all = json!({ "patterns": [{ "urlPattern": "*" }] });
        self.send("Fetch.enable", all).map(drop)
    }

    /// Takes that away again. With the last one, the servers get all requests, also those that still wait.
    pub fn unroute(&self, id: RouteId) -> Result<()> {
        let mut routes = self.routes();
        routes.rules.retain(|rule| rule.id != id);
        let is_empty = routes.rules.is_empty();
        drop(routes);
        if is_empty {
            self.send("Fetch.disable", json!({}))?;
            let kept = json!({ "cacheDisabled": false });
            self.send("Network.setCacheDisabled", kept)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_events_are_no_request_that_waits() {
        assert!(is_paused("Fetch.requestPaused"));
        assert!(!is_paused(EVENTS_LOST));
    }
}
