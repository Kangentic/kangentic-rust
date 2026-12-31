//! What a Rust program needs to test a page: assertions that wait, functions on elements, a pointer with a button and a
//! place, and commands to the browser. The engine has all of it. Before, only the Python side could reach it.
use super::*;

/// How an assertion on elements ended.
#[derive(Clone, Debug, PartialEq)]
pub struct RustwrightAssertion {
    pub passed: bool,
    /// What the last look found, in the shape of the matcher.
    pub actual: Value,
    /// Why it could not hold, such as more than one element for a strict selector.
    pub log: String,
}

/// What the pointer does with an element.
#[derive(Clone, Debug, PartialEq)]
pub struct RustwrightPointer {
    /// `left`, `right` or `middle`, or `None` to find the place and leave the pointer where it is.
    pub button: Option<String>,
    pub click_count: i64,
    /// From the left upper corner of the element. Its middle, when there is none.
    pub position: Option<(f64, f64)>,
    /// The sum of the keys that are held: 1 Alt, 2 Control, 4 Meta, 8 Shift.
    pub modifiers: i64,
    /// Does not wait until the element is visible, enabled, still and uncovered.
    pub force: bool,
}

impl Default for RustwrightPointer {
    fn default() -> Self {
        Self {
            button: Some("left".to_string()),
            click_count: 1,
            position: None,
            modifiers: 0,
            force: false,
        }
    }
}

/// What a pointer does on its place, for `act_on_selector`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RustwrightAct {
    /// It only comes there.
    Move,
    /// It comes there and presses a button.
    Press,
}

impl RustwrightAct {
    /// The events that must be for the element.
    fn events(self) -> &'static [&'static str] {
        match self {
            Self::Move => &["mousemove"],
            Self::Press => &[
                "mousedown",
                "mouseup",
                "pointerdown",
                "pointerup",
                "click",
                "auxclick",
                "dblclick",
                "contextmenu",
            ],
        }
    }
}

/// What a listener hears in place of events that came faster than it could take them. `missed` is their number.
pub const RUSTWRIGHT_EVENTS_LOST: &str = "Rustwright.eventsLost";

/// Goes through the events of a browser, so that a listener that has heard it has heard all before it.
const FLUSH: &str = "Rustwright.flush";
static FLUSHES: Mutex<u64> = Mutex::new(0);

/// A listener of `on_protocol_event`, to ask how far it is.
#[derive(Clone)]
pub struct RustwrightListener {
    flushed: tokio::sync::watch::Receiver<u64>,
}

/// Whether this build can report its use to the makers of the engine.
pub const RUSTWRIGHT_SENDS_TELEMETRY: bool = cfg!(feature = "telemetry");

/// Attaches to a browser that runs already, and hides from none of its pages that a program drives it. Closing it leaves the
/// browser running.
pub fn rustwright_connect_as_it_is(
    endpoint: &str,
    timeout: Duration,
) -> RwResult<RustwrightBrowser> {
    connect_browser_over_cdp_sanitized(endpoint.to_string(), Vec::new(), timeout, None, false)
        .map(RustwrightBrowser::from_inner)
}

impl RustwrightBrowserContext {
    /// The id for commands to the browser, or `None` for the default context.
    pub fn context_id(&self) -> Option<&str> {
        self.inner.context_id.as_deref()
    }
}

impl RustwrightBrowser {
    /// Sends one command of the DevTools protocol to the browser and returns its answer.
    pub fn send_command(&self, method: &str, params: Value, timeout: Duration) -> RwResult<Value> {
        self.inner
            .block_on(self.inner.client.send(method, params, None, timeout))
    }
}

/// The sessions of a page and of its frames of other sites. The page itself may not have seen the last events yet.
fn frames_of(page: &PageInner) -> PageEventStreamState {
    let events = {
        let log = page.browser.client.event_log.lock().unwrap();
        log.target_transitions()
    };
    let mut frames = PageEventStreamState::for_page(page);
    for (_, event) in &events {
        frames.apply_target_transition(event, &page.session_id);
    }
    frames
}

/// A page that does not stay because of this. A thread that works for a page keeps it so, and ends with it.
#[derive(Clone)]
pub struct RustwrightWeakPage {
    inner: std::sync::Weak<PageInner>,
}

impl RustwrightWeakPage {
    pub fn upgrade(&self) -> Option<RustwrightPage> {
        self.inner.upgrade().map(|inner| RustwrightPage { inner })
    }
}

impl RustwrightPage {
    pub fn downgrade(&self) -> RustwrightWeakPage {
        RustwrightWeakPage {
            inner: Arc::downgrade(&self.inner),
        }
    }

    /// Sends one command of the DevTools protocol to the page and returns its answer.
    pub fn send_command(&self, method: &str, params: Value, timeout: Duration) -> RwResult<Value> {
        let page = &self.inner;
        page.browser.block_on(page.browser.client.send(
            method,
            params,
            Some(&page.session_id),
            timeout,
        ))
    }

    /// Sends this command once for each of the parameters, in their order, and waits for the answers only after all are sent.
    pub fn send_commands(
        &self,
        method: &str,
        params: Vec<Value>,
        timeout: Duration,
    ) -> RwResult<Vec<Value>> {
        let page = &self.inner;
        page.browser.block_on(async {
            let mut sent = Vec::with_capacity(params.len());
            for params in params {
                let session = Some(page.session_id.as_str());
                sent.push(page.browser.client.enqueue(method, params, session, timeout)?);
            }
            let mut answers = Vec::with_capacity(sent.len());
            for command in sent {
                answers.push(command.wait().await?);
            }
            Ok(answers)
        })
    }

    /// Hands each event of these methods to the listener, in their order, until the page is gone and all that came before is heard.
    ///
    /// The listener runs on a thread of the engine, so it must not wait for the browser. Its domain has to be enabled. One that is
    /// too slow hears `RUSTWRIGHT_EVENTS_LOST` in place of what it missed.
    pub fn on_protocol_event(
        &self,
        methods: &'static [&'static str],
        listener: impl Fn(&str, &Value) + Send + 'static,
    ) -> RustwrightListener {
        self.listen(methods, false, listener)
    }

    /// The same, and hears the page's frames of other sites too. Such a frame has a session of its own. Its console is on as soon as
    /// the page's is. With an event of `Log` among the methods, that domain is turned on in the frames as well.
    pub fn on_protocol_event_in_all_frames(
        &self,
        methods: &'static [&'static str],
        listener: impl Fn(&str, &Value) + Send + 'static,
    ) -> RustwrightListener {
        self.listen(methods, true, listener)
    }

    fn listen(
        &self,
        methods: &'static [&'static str],
        in_all_frames: bool,
        listener: impl Fn(&str, &Value) + Send + 'static,
    ) -> RustwrightListener {
        let (flushes, flushed) = tokio::sync::watch::channel(0);
        let page = Arc::downgrade(&self.inner);
        let client = Arc::downgrade(&self.inner.browser.client);
        let session_id = self.inner.session_id.clone();
        let mut events = self.inner.browser.client.subscribe();
        // Read when the events are heard already, so that no frame is missed in between.
        let mut frames = in_all_frames.then(|| frames_of(&self.inner));
        let hears_log = methods.iter().any(|method| method.starts_with("Log."));
        let enable_log = move |session: String| {
            let Some(client) = client.upgrade().filter(|_| hears_log) else {
                return;
            };
            tokio::spawn(async move {
                // It fails when the frame has gone, and then nobody has to hear it.
                let _ = client
                    .send("Log.enable", json!({}), Some(&session), Duration::from_secs(5))
                    .await;
            });
        };
        self.inner.browser.runtime.handle().spawn(async move {
            for session in frames.iter().flat_map(|frames| &frames.owned_sessions) {
                if *session != session_id {
                    enable_log(session.clone());
                }
            }
            loop {
                let next = if page.strong_count() == 0 {
                    match events.try_recv() {
                        Err(broadcast::error::TryRecvError::Lagged(missed)) => {
                            Err(broadcast::error::RecvError::Lagged(missed))
                        }
                        next => next.map_err(|_| broadcast::error::RecvError::Closed),
                    }
                } else {
                    events.recv().await
                };
                let event = match next {
                    Ok(event) => event,
                    Err(broadcast::error::RecvError::Lagged(missed)) => {
                        listener(RUSTWRIGHT_EVENTS_LOST, &json!({ "missed": missed }));
                        // A flush can be among them, and nobody has to wait for it any longer.
                        let last = *FLUSHES.lock().unwrap();
                        flushes.send_replace(last);
                        // So can the coming and going of a frame.
                        if let (Some(frames), Some(page)) = (frames.as_mut(), page.upgrade()) {
                            let before = std::mem::replace(frames, frames_of(&page));
                            for session in &frames.owned_sessions {
                                if !before.owns_session(session) {
                                    enable_log(session.clone());
                                }
                            }
                        }
                        continue;
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                let method = event["method"].as_str().unwrap_or_default();
                if let Some(frames) = frames.as_mut() {
                    frames.apply_target_transition(&event, &session_id);
                    let came = event["params"]["sessionId"].as_str().filter(|session| {
                        method == "Target.attachedToTarget" && frames.owns_session(session)
                    });
                    if let Some(session) = came {
                        enable_log(session.to_owned());
                    }
                }
                let is_ours = event["sessionId"].as_str().is_some_and(|session| {
                    session == session_id
                        || frames
                            .as_ref()
                            .is_some_and(|frames| frames.owns_session(session))
                });
                if method == FLUSH {
                    flushes.send_replace(event["id"].as_u64().unwrap_or_default());
                } else if is_ours && methods.contains(&method) {
                    listener(method, &event["params"]);
                }
            }
        });
        RustwrightListener { flushed }
    }

    /// Waits until these listeners have heard all that the page has said until now. A frame of another site speaks for itself, so its
    /// last words can still be on their way.
    pub fn flush_listeners(
        &self,
        listeners: &[RustwrightListener],
        timeout: Duration,
    ) -> RwResult<()> {
        let page = &self.inner;
        page.browser.block_on_raw(async {
            let client = &page.browser.client;
            let deadline = OperationDeadline::new(timeout);
            // The browser answers after all it said before.
            client
                .send(
                    "Runtime.evaluate",
                    json!({ "expression": "0" }),
                    Some(&page.session_id),
                    deadline.remaining()?,
                )
                .await?;
            // One after the other, so that a higher number never goes before a lower one.
            let id = {
                let mut last = FLUSHES.lock().unwrap();
                *last += 1;
                // Without a listener nobody has to hear it.
                let _ = client
                    .events
                    .send(json!({ "method": FLUSH, "id": *last }));
                *last
            };
            for listener in listeners {
                let mut flushed = listener.flushed.clone();
                let heard = flushed.wait_for(|last| *last >= id);
                // An error in it is a listener that has ended, and it ends only when it has heard all.
                if tokio::time::timeout(deadline.remaining()?, heard)
                    .await
                    .is_err()
                {
                    return Err(RwError::Timeout(duration_millis_u64(timeout)));
                }
            }
            Ok(())
        })
    }

    /// Looks again and again until the matcher holds or the time is over.
    ///
    /// The matcher is the JSON object that the assertions of the Python side send. It names its `kind`, such as `visible`,
    /// `text` or `accessible_name`, what is `expected`, and whether it is `negated` or `strict`.
    pub fn assert_selector(
        &self,
        selector: &str,
        matcher: &Value,
        timeout: Duration,
    ) -> RwResult<RustwrightAssertion> {
        let page = Arc::clone(&self.inner);
        let browser = Arc::clone(&page.browser);
        let locator_json = selector_to_locator_json(selector)?;
        let answer = browser.block_on(assert_locator_for_page(
            page,
            locator_json,
            0,
            matcher.to_string(),
            timeout,
            Duration::from_millis(50),
        ))?;
        let result: LocatorAssertionResult = serde_json::from_str(&answer)?;
        Ok(RustwrightAssertion {
            passed: result.passed,
            actual: result.actual,
            log: result.log,
        })
    }

    /// Runs the body of a function beside the scripts of the page, once. It sees `matches`, all elements of the selector, and `el`, the
    /// first, but not what the page put on them or changed in the browser's own prototypes. The page does not see its work before an
    /// event tells it.
    ///
    /// `writes` says that the body changes the page, so it never runs a second time after a navigation.
    pub fn evaluate_selector(
        &self,
        selector: &str,
        body: &str,
        writes: bool,
        timeout: Duration,
    ) -> RwResult<String> {
        let page = Arc::clone(&self.inner);
        let browser = Arc::clone(&page.browser);
        let locator_json = selector_to_locator_json(selector)?;
        let kind = if writes {
            EvaluationKind::EngineWrite
        } else {
            EvaluationKind::EngineRead
        };
        browser.block_on_raw(async move {
            let deadline = OperationDeadline::new(timeout);
            evaluate_locator_action_with_deadline(kind, &page, &locator_json, 0, body, deadline)
                .await
                .map(|(value, _)| value)
        })
    }

    /// Calls a function among the scripts of the frame that the selector ends in, so `window` and `document` are those of that frame. It gets
    /// the one element as soon as there is one, or with `all` a list of those that are there now, and then the argument.
    pub fn call_on_selector(
        &self,
        selector: &str,
        function: &str,
        argument: &Value,
        all: bool,
        timeout: Duration,
    ) -> RwResult<String> {
        let page = &self.inner;
        let request = EvaluationRequest {
            locator: Some(selector_to_locator_json(selector)?),
            all,
            strict: !all,
            ..Default::default()
        };
        page.browser.block_on_raw(evaluate_request(
            &page.browser.client,
            Some(page),
            &page.session_id,
            function,
            &argument.to_string(),
            request,
            OperationDeadline::new(timeout),
        ))
    }

    /// Finds the one element of the selector as soon as it is ready for the pointer, and lets `act` do something at its place. It does
    /// both again when the first event there was not for the element. The page has then heard of nothing but the moves.
    ///
    /// Returns the place on the page.
    fn act_at_place<E: From<RwError>>(
        &self,
        selector: &str,
        pointer: &RustwrightPointer,
        guard: Option<RustwrightAct>,
        timeout: Duration,
        act: impl Fn(&ResolvedLocatorPoint, OperationDeadline) -> Result<(), E>,
    ) -> Result<(f64, f64), E> {
        let page = &self.inner;
        let guard = guard.filter(|_| !pointer.force);
        let locator_json = selector_to_locator_json(selector)?;
        let deadline = OperationDeadline::new(timeout);
        let action = match pointer.button {
            Some(_) => PhysicalPointerAction::Click {
                click_count: pointer.click_count,
            },
            None => PhysicalPointerAction::Hover,
        };
        let mut has_missed = false;
        loop {
            let found = page.browser.block_on_raw(wait_for_guarded_locator_point(
                Arc::clone(page),
                &locator_json,
                0,
                pointer.position,
                timeout,
                true,
                action,
                pointer.force,
                guard.map(RustwrightAct::events),
                deadline,
            ));
            let place = match found {
                Err(RwError::Timeout(_)) if has_missed => {
                    return Err(RwError::from(ActionabilityError::NotReceivingEvents).into())
                }
                found => found?,
            };
            let acted = act(&place, deadline);
            if guard.is_none() {
                acted?;
                return Ok((place.x, place.y));
            }
            if acted.is_err() {
                // What the pointer does next is not for this element. The error of the act is the one that is told.
                let soon = OperationDeadline::new(Duration::from_secs(1));
                let _ = page.browser.block_on_raw(release_guard(page, &place, soon));
                acted?;
            }
            let released = release_guard(page, &place, deadline);
            if page.browser.block_on_raw(released)? {
                return Ok((place.x, place.y));
            }
            has_missed = true;
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Finds the one element of the selector as soon as the pointer can come to it, and lets `act` bring the pointer to that place.
    /// It does both again when the pointer came to something else there.
    pub fn act_on_selector<E: From<RwError>>(
        &self,
        selector: &str,
        guard: RustwrightAct,
        timeout: Duration,
        act: impl Fn(f64, f64) -> Result<(), E>,
    ) -> Result<(f64, f64), E> {
        let pointer = RustwrightPointer {
            button: None,
            ..RustwrightPointer::default()
        };
        self.act_at_place(selector, &pointer, Some(guard), timeout, |place, _| {
            act(place.x, place.y)
        })
    }

    /// Finds a place on the one element of the selector as soon as it is ready for the pointer, and presses there.
    ///
    /// Returns the place on the page, so that a caller who moves the pointer further knows where it is.
    pub fn point_at_selector(
        &self,
        selector: &str,
        pointer: &RustwrightPointer,
        timeout: Duration,
    ) -> RwResult<(f64, f64)> {
        let Some(button) = pointer.button.as_deref() else {
            return self.act_at_place(selector, pointer, None, timeout, |_, _| Ok(()));
        };
        let mask = match button {
            "left" => 1,
            "right" => 2,
            "middle" => 4,
            other => {
                return Err(RwError::InvalidInput(format!(
                    "unknown mouse button: {other}"
                )))
            }
        };
        let page = &self.inner;
        let press = |place: &ResolvedLocatorPoint, deadline: OperationDeadline| {
            page.browser.block_on_raw(async {
                let client = &page.browser.client;
                let mut events = client.subscribe();
                dispatch_mouse_click_sequence_in_session(
                    client,
                    &place.session_id,
                    place.x,
                    place.y,
                    place.x,
                    place.y,
                    1,
                    button,
                    mask,
                    pointer.click_count,
                    0.0,
                    0,
                    pointer.modifiers,
                    deadline,
                )
                .await?;
                settle_after_pointer_action(page, &place.session_id, &mut events, deadline).await
            })
        };
        self.act_at_place(selector, pointer, Some(RustwrightAct::Press), timeout, press)
    }
}

/// Lets the events of the pointer through again, and says whether the last ones were for the element. A page that has gone, or that
/// heard of none, has nothing to say against it.
async fn release_guard(
    page: &PageInner,
    place: &ResolvedLocatorPoint,
    deadline: OperationDeadline,
) -> RwResult<bool> {
    let Some(frame_id) = place.frame_id.as_deref() else {
        return Ok(true);
    };
    let release = "(() => {
      const guard = globalThis.rustwrightGuard;
      if (!guard) return true;
      guard.look = null;
      return guard.isHit !== false;
    })()";
    let client = &page.browser.client;
    let looked = async {
        let (world, context) =
            utility_context(client, &place.session_id, frame_id, deadline).await?;
        evaluate_serialized_expression_before(
            client,
            &world,
            Some(&context),
            release.to_string().into(),
            deadline,
            None,
        )
        .await
    }
    .await;
    match looked {
        Ok(answer) => Ok(answer != "false"),
        Err(RwError::Timeout(limit)) => Err(RwError::Timeout(limit)),
        Err(_) => Ok(true),
    }
}
