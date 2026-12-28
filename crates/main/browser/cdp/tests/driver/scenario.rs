//! Plays a recorded scenario on the port. `fixtures/scenario.ts` plays the same one on the original.

use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_browser_cdp::capture_bounds::Point;
use kangentic_browser_cdp::page_read::ReadDeadline;
use kangentic_browser_cdp::selector::SelectorMatch;
use kangentic_browser_cdp::types::QueryAllResult;
use kangentic_browser_cdp::{
    ClickButton, CommandError, DriveTier, DriverError, EvaluationError, KeyPress, PageDriver,
    SelectOutcome, run_with_drive_tier,
};
use kangentic_port_fixtures::load;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::task::yield_now;
use tokio::time::sleep;

use crate::fake_page::{FakePage, ReplyRule};

pub async fn plays_as_recorded(fixture: &str) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&play(&case.argument::<Value>(0)).await);
    }
}

/// Lets everything that can run now run, and leaves the clock where it is.
async fn drain() {
    for _ in 0..24 {
        yield_now().await;
    }
}

type Settled = Arc<Mutex<Vec<Value>>>;

struct Player {
    page: FakePage,
    driver: PageDriver,
    settled: Settled,
}

/// An error as the tools read it.
trait Failure {
    fn describe(&self) -> Value;
}

impl Failure for CommandError {
    fn describe(&self) -> Value {
        json!({ "error": self.to_string() })
    }
}

impl Failure for DriverError {
    fn describe(&self) -> Value {
        match self {
            Self::AmbiguousSelector(refusal) => json!({
                "error": refusal.to_string(),
                "selector": refusal.selector,
                "total": serde_json::Number::from_f64(refusal.total).map(whole),
                "candidates": refusal.candidates,
            }),
            other => json!({ "error": other.to_string() }),
        }
    }
}

/// 3 for 3.0, as the recording has it.
fn whole(number: serde_json::Number) -> Value {
    number
        .to_string()
        .strip_suffix(".0")
        .map_or(Value::Number(number.clone()), |text| {
            Value::from(text.parse::<i64>().unwrap())
        })
}

/// The envelope the original answers an evaluate with.
async fn enveloped(evaluation: impl Future<Output = Result<Value, EvaluationError>>) -> Value {
    match evaluation.await {
        Ok(value) => json!({ "value": value, "error": null }),
        Err(error) => json!({ "value": null, "error": error.to_string() }),
    }
}

fn which(options: &Value) -> SelectorMatch {
    if options["strict"] == true {
        SelectorMatch::Only
    } else {
        SelectorMatch::First
    }
}

fn argument<T: DeserializeOwned>(arguments: &Value, index: impl serde_json::value::Index) -> T {
    serde_json::from_value(arguments[index].clone())
        .unwrap_or_else(|error| panic!("{arguments}: {error}"))
}

impl Player {
    /// Notes the end of a call, now or whenever it comes.
    fn note<Answer>(&self, work: Answer)
    where
        Answer: Future<Output: Serialize> + Send + 'static,
    {
        self.note_result(async { Ok::<_, CommandError>(work.await) });
    }

    fn note_result<Answer, Success, Refusal>(&self, work: Answer)
    where
        Answer: Future<Output = Result<Success, Refusal>> + Send + 'static,
        Success: Serialize,
        Refusal: Failure,
    {
        let index = {
            let mut settled = self.settled.lock().unwrap();
            settled.push(json!({ "pending": true }));
            settled.len() - 1
        };
        let (page, settled) = (self.page.clone(), Arc::clone(&self.settled));
        tokio::spawn(async move {
            let outcome = work.await;
            let at = page.at();
            let mut noted = json!({ "at": at });
            match outcome {
                Ok(value) => noted["value"] = json!(value),
                Err(error) => noted
                    .as_object_mut()
                    .unwrap()
                    .extend(error.describe().as_object().unwrap().clone()),
            }
            settled.lock().unwrap()[index] = noted;
        });
    }

    fn call(&self, name: &str, arguments: &Value) {
        let driver = &self.driver;
        match name {
            "attachDebugger" => self.note(std::future::ready(driver.attach())),
            "detachDebugger" => {
                driver.detach();
                self.note(std::future::ready(()));
            }
            "waitForDialogInterception" => self.note(driver.wait_for_dialog_interception()),
            "ensureFocusEmulation" => {
                driver.ensure_focus_emulation();
                self.note(std::future::ready(()));
            }
            "ensureVirtualAuthenticator" => self.note(driver.ensure_virtual_authenticator()),
            "removeVirtualAuthenticator" => self.note(driver.remove_virtual_authenticator()),
            "setDeviceMetrics" => self.note(driver.set_device_metrics(argument(arguments, 0))),
            "clearDeviceMetrics" => self.note(driver.clear_device_metrics()),
            "setNetworkConditions" => {
                self.note(driver.set_network_conditions(argument(arguments, 0)))
            }
            "setCpuThrottlingRate" => {
                self.note(driver.set_cpu_throttling_rate(argument(arguments, 0)))
            }
            "setRequestHolds" => self.note(driver.set_request_holds(argument(arguments, 0))),
            "setDialogResponse" => {
                self.note(std::future::ready(
                    driver.set_dialog_response(argument(arguments, 0)),
                ));
            }
            "dismissedBeforeunloadSince" => {
                let since = Timestamp::from_millisecond(argument(arguments, 0)).unwrap();
                self.note(std::future::ready(
                    driver.dismissed_beforeunload_since(since),
                ));
            }
            other => self.call_on_page(other, arguments),
        }
    }

    /// The calls that look something up in the page, or act on it.
    fn call_on_page(&self, name: &str, arguments: &Value) {
        let driver = &self.driver;
        let selector = arguments[0].as_str().unwrap_or_default();
        match name {
            "resolveSelectorPublic" => self.note_result(driver.resolve_selector(selector)),
            "getOuterHtml" => self.note_result(driver.outer_html(selector)),
            "getBoundingBox" => self.note_result(driver.bounding_box(selector)),
            "readTwice" => {
                let (driver, selector) = (driver.clone(), selector.to_owned());
                self.note_result(async move {
                    let node = driver.resolve_selector(&selector).await?.unwrap();
                    let html = driver.outer_html_of(node).await?;
                    Ok::<_, CommandError>(
                        json!({ "html": html, "box": driver.bounding_box_of(node).await }),
                    )
                });
            }
            "getComputedStyle" => self.note_result(driver.computed_style(selector)),
            "getAccessibilityTree" => self.note(driver.accessibility_tree()),
            "getLayoutMetrics" => self.note(driver.layout_metrics()),
            "queryAllElements" => {
                let found = driver.query_all(selector, &argument(arguments, 1));
                // Read and written again, so the types name every field as the page does.
                self.note(enveloped(async {
                    let found: QueryAllResult = serde_json::from_value(found.await?).unwrap();
                    Ok(json!(found))
                }));
            }
            "runtimeEvaluate" => {
                let options = arguments
                    .get(1)
                    .map(|_| argument(arguments, 1))
                    .unwrap_or_default();
                self.note(enveloped(driver.evaluate(selector, options)));
            }
            "boundedEvaluate" => self.note(enveloped(driver.bounded_evaluate(selector))),
            "clickAtCenterOfSelector" => {
                let button = arguments.get(2).map(|_| argument(arguments, 2));
                let button = button.unwrap_or(ClickButton::Left);
                self.note_result(driver.click(selector, which(&arguments[1]), button));
            }
            "pressAndRelease" => {
                let at = Point {
                    x: argument(&arguments[0], "x"),
                    y: argument(&arguments[0], "y"),
                };
                let button = arguments.get(1).map(|_| argument(arguments, 1));
                self.note_result(driver.press_and_release(at, button.unwrap_or_default()));
            }
            "hoverSelector" => self.note_result(driver.hover(selector, which(&arguments[1]))),
            "dispatchMouseEvent" => {
                let options = &arguments[0];
                assert_eq!(
                    options["type"], "mouseWheel",
                    "the only one with a caller outside the driver"
                );
                let number = |name: &str| options[name].as_f64().unwrap_or(0.0);
                let at = Point {
                    x: number("x"),
                    y: number("y"),
                };
                self.note_result(driver.turn_wheel(at, number("deltaX"), number("deltaY")));
            }
            "scrollBy" => {
                let options = &arguments[0];
                let delta = |name: &str| options[name].as_f64().unwrap_or(0.0);
                let panel = options["selector"].as_str();
                self.note_result(driver.scroll_by(
                    panel,
                    which(options),
                    delta("deltaX"),
                    delta("deltaY"),
                ));
            }
            "selectOptionOnSelector" => {
                let choosing =
                    driver.select_option(selector, argument(arguments, 1), which(&arguments[2]));
                self.note_result(async {
                    Ok::<_, DriverError>(match choosing.await? {
                        SelectOutcome::Chosen(value) => json!({ "ok": true, "value": value }),
                        SelectOutcome::NotFound => json!({ "ok": false, "reason": "not-found" }),
                        SelectOutcome::NotASelect => {
                            json!({ "ok": false, "reason": "not-a-select" })
                        }
                        SelectOutcome::NoMatch => json!({ "ok": false, "reason": "no-match" }),
                    })
                });
            }
            "dragFromTo" => {
                let options = &arguments[2];
                let steps = options.get("steps").map(|_| argument(options, "steps"));
                let onto = arguments[1].as_str().unwrap();
                self.note_result(driver.drag(selector, onto, steps, which(options)));
            }
            "dropFilesOnSelector" => {
                let files: Vec<PathBuf> = argument(arguments, 1);
                self.note_result(driver.drop_files(selector, &files, which(&arguments[2])));
            }
            "typeText" => self.note_result(driver.type_text(selector)),
            "dispatchKeypress" => self.note_result(driver.press_chord(selector)),
            "pressBackspace" => self.note_result(driver.press_key(KeyPress {
                key: "Backspace".into(),
                code: Some("Backspace".into()),
                windows_virtual_key_code: Some(8),
                ..KeyPress::default()
            })),
            "readPageCaptureState" => self.note(driver.page_capture_state()),
            "settledPageState" => {
                let deadline = (arguments[1] == true).then(ReadDeadline::from_now);
                let reading = driver.settled_page_state(argument(arguments, 0), deadline);
                self.note_result(async { reading.await.map_err(DriverError::from) });
            }
            "describeViewportCapture" => {
                self.note(driver.describe_viewport_capture(argument(arguments, 0)));
            }
            other => panic!("no such call: {other}"),
        }
    }

    fn read(&self, name: &str) -> Value {
        let driver = &self.driver;
        let reading = match name {
            "attached" => json!(driver.is_attached()),
            "console" => json!(driver.console_entries()),
            "dialogs" => json!(driver.dialog_entries()),
            "dialogResponse" => json!(driver.dialog_response()),
            "network" => json!(driver.network_entries()),
            "throttle" => json!(driver.throttle_state()),
            "metrics" => json!(driver.device_metrics()),
            "authenticator" => json!(driver.has_virtual_authenticator()),
            other => panic!("no such reading: {other}"),
        };
        json!({ "at": self.page.at(), name: reading })
    }
}

async fn play(scenario: &Value) -> Value {
    let rules: Vec<ReplyRule> = scenario
        .get("replies")
        .map(|rules| serde_json::from_value(rules.clone()).unwrap())
        .unwrap_or_default();
    let page = FakePage::new(rules);
    if let Some(zoom) = scenario.get("zoom") {
        page.change(|state| state.zoom = zoom.as_f64().unwrap());
    }
    let player = Player {
        driver: PageDriver::new(
            Arc::new(page.clone()),
            Arc::new(page.clone()),
            Handle::current(),
        ),
        settled: Settled::default(),
        page,
    };
    let mut readings = Vec::new();
    for step in scenario["steps"].as_array().unwrap() {
        let (kind, detail) = step.as_object().unwrap().iter().next().unwrap();
        match kind.as_str() {
            "call" => {
                let name = detail.as_str().unwrap();
                match step.get("tier") {
                    Some(tier) => {
                        let tier: DriveTier = serde_json::from_value(tier.clone()).unwrap();
                        run_with_drive_tier(tier, async { player.call(name, &step["args"]) }).await;
                    }
                    None => player.call(name, &step["args"]),
                }
            }
            "emit" => {
                let session = step["session"].as_str().unwrap_or_default();
                player
                    .page
                    .emit(session, detail.as_str().unwrap(), step["params"].clone());
            }
            "drop" => player.page.drop_connection(),
            "destroy" => player.page.change(|state| state.destroyed = true),
            "refuseAttach" => player
                .page
                .change(|state| state.refuses_attach = detail == true),
            "hostHasKeyboard" => player
                .page
                .change(|state| state.host_has_keyboard = detail == true),
            // Paused time stops at every timer on the way, and moves on once nothing can run.
            "advance" => sleep(Duration::from_millis(detail.as_u64().unwrap())).await,
            "read" => readings.extend(
                detail
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|name| player.read(name.as_str().unwrap())),
            ),
            other => panic!("no such step: {other}"),
        }
        drain().await;
    }
    let settled = player.settled.lock().unwrap().clone();
    json!({ "commands": player.page.commands(), "settled": settled, "readings": readings })
}
