//! Plays a recorded scenario on the port. `fixtures/scenario.ts` plays the same one on the original.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_browser_driver::{DriveTier, PageDriver, run_with_drive_tier};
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

fn argument<T: DeserializeOwned>(arguments: &Value, index: usize) -> T {
    serde_json::from_value(arguments[index].clone()).unwrap_or_else(|error| panic!("{arguments}: {error}"))
}

impl Player {
    /// Notes the end of a call, now or whenever it comes.
    fn note<Answer>(&self, work: Answer)
    where
        Answer: Future<Output: Serialize> + Send + 'static,
    {
        self.note_result(async { Ok::<_, String>(work.await) });
    }

    fn note_result<Answer, Success, Failure>(&self, work: Answer)
    where
        Answer: Future<Output = Result<Success, Failure>> + Send + 'static,
        Success: Serialize,
        Failure: ToString,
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
            settled.lock().unwrap()[index] = match outcome {
                Ok(value) => json!({ "at": at, "value": value }),
                Err(error) => json!({ "at": at, "error": error.to_string() }),
            };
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
            "setNetworkConditions" => self.note(driver.set_network_conditions(argument(arguments, 0))),
            "setCpuThrottlingRate" => self.note(driver.set_cpu_throttling_rate(argument(arguments, 0))),
            "setRequestHolds" => self.note(driver.set_request_holds(argument(arguments, 0))),
            "setDialogResponse" => {
                self.note(std::future::ready(
                    driver.set_dialog_response(argument(arguments, 0)),
                ));
            }
            "dismissedBeforeunloadSince" => {
                let since = Timestamp::from_millisecond(argument(arguments, 0)).unwrap();
                self.note(std::future::ready(driver.dismissed_beforeunload_since(since)));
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
    let player = Player {
        driver: PageDriver::new(Arc::new(page.clone()), Arc::new(page.clone()), Handle::current()),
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
            "destroy" => player.page.destroy(),
            "refuseAttach" => player.page.refuse_attach(detail == true),
            "hostHasKeyboard" => player.page.give_host_the_keyboard(detail == true),
            "advance" => {
                for _ in 0..detail.as_u64().unwrap() {
                    drain().await;
                    sleep(Duration::from_millis(1)).await;
                }
            }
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
