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

/// Where a function on elements runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RustwrightWorld {
    /// Beside the scripts of the page. It sees the same elements, but not what the page put on them or changed in the browser's
    /// own prototypes, and the page does not see its work before an event tells it.
    Isolated,
    /// Among the scripts of the page.
    Page,
}

/// Whether this build can report its use to the makers of the engine.
pub const RUSTWRIGHT_SENDS_TELEMETRY: bool = cfg!(feature = "telemetry");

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

impl RustwrightPage {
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

    /// Hands each event of these methods to the listener, in their order, until the page is gone.
    ///
    /// The listener runs on a thread of the engine, so it must not wait for the browser. Its domain has to be enabled.
    pub fn on_protocol_event(
        &self,
        methods: &'static [&'static str],
        listener: impl Fn(&str, &Value) + Send + 'static,
    ) {
        let page = Arc::downgrade(&self.inner);
        let session_id = self.inner.session_id.clone();
        let mut events = self.inner.browser.client.subscribe();
        self.inner.browser.runtime.handle().spawn(async move {
            loop {
                let event = match events.recv().await {
                    Ok(event) => event,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                if page.strong_count() == 0 {
                    break;
                }
                let method = event["method"].as_str().unwrap_or_default();
                if event["sessionId"] == *session_id && methods.contains(&method) {
                    listener(method, &event["params"]);
                }
            }
        });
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

    /// Runs the body of a function in the page, once. It sees `matches`, all elements of the selector, and `el`, the first.
    ///
    /// `writes` says that the body changes the page, so it never runs a second time after a navigation.
    pub fn evaluate_selector(
        &self,
        selector: &str,
        body: &str,
        world: RustwrightWorld,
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
            if world == RustwrightWorld::Isolated {
                let deadline = OperationDeadline::new(timeout);
                return evaluate_locator_action_with_deadline(
                    kind,
                    &page,
                    &locator_json,
                    0,
                    body,
                    deadline,
                )
                .await
                .map(|(value, _)| value);
            }
            evaluate_locator_for_page(kind, page, locator_json, 0, body.to_string(), timeout).await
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
        let page = Arc::clone(&self.inner);
        let browser = Arc::clone(&page.browser);
        let locator_json = selector_to_locator_json(selector)?;
        let pointer = pointer.clone();
        browser.block_on_raw(async move {
            let deadline = OperationDeadline::new(timeout);
            let (x, y) = pointer.position.unzip();
            let action = match pointer.button {
                Some(_) => PhysicalPointerAction::Click {
                    click_count: pointer.click_count,
                },
                None => PhysicalPointerAction::Hover,
            };
            let resolved = wait_for_actionable_locator_point(
                Arc::clone(&page),
                &locator_json,
                0,
                x,
                y,
                timeout,
                true,
                action,
                pointer.force,
                deadline,
            )
            .await?;
            let client = &page.browser.client;
            let mut events = client.subscribe();
            if let Some(button) = &pointer.button {
                let mask = match button.as_str() {
                    "left" => 1,
                    "right" => 2,
                    "middle" => 4,
                    other => {
                        return Err(RwError::InvalidInput(format!(
                            "unknown mouse button: {other}"
                        )))
                    }
                };
                dispatch_mouse_click_sequence_in_session(
                    client,
                    &resolved.session_id,
                    resolved.x,
                    resolved.y,
                    resolved.x,
                    resolved.y,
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
                settle_after_pointer_action(&page, &resolved.session_id, &mut events, deadline)
                    .await?;
            }
            Ok((resolved.x, resolved.y))
        })
    }
}
