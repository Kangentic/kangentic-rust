//! What is left on a page when the driver gives it back to its user: nothing.

use std::sync::Arc;
use std::time::Duration;

use kangentic_browser_cdp::{
    DeviceMetrics, DialogResponse, NO_NETWORK_CONDITIONS, NetworkConditions, PageDriver,
    RequestHoldRule,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::time::sleep;

use super::fake_page::{FakePage, ReplyRule};

type Command = (String, String, Value);

fn driven(rules: Vec<ReplyRule>) -> (FakePage, PageDriver) {
    let page = FakePage::new(rules);
    let driver = PageDriver::new(
        Arc::new(page.clone()),
        Arc::new(page.clone()),
        Handle::current(),
    );
    assert!(driver.attach());
    (page, driver)
}

/// The commands that `act` sends, each as its session, its method and what it says.
fn sent_by(page: &FakePage, act: impl FnOnce()) -> Vec<Command> {
    let before = page.commands().len();
    act();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    page.commands()[before..]
        .iter()
        .map(|sent| {
            let params = sent.get("params").cloned().unwrap_or(Value::Null);
            (text(&sent["session"]), text(&sent["method"]), params)
        })
        .collect()
}

fn command(session: &str, method: &str, params: Value) -> Command {
    (session.to_owned(), method.to_owned(), params)
}

/// All that a page which was only watched has on. `Page` stays, because the pane listens to it.
fn domains_off() -> Vec<Command> {
    ["CSS", "DOM", "Console", "Network", "Runtime"]
        .map(|domain| command("", &format!("{domain}.disable"), Value::Null))
        .to_vec()
}

#[tokio::test(start_paused = true)]
async fn a_page_only_watched_has_its_domains_switched_off() {
    let (page, driver) = driven(Vec::new());
    assert_eq!(sent_by(&page, || driver.let_go()), domains_off());
    assert!(!driver.is_attached());
    // A second time there is nothing to let go of, and the next call connects again.
    assert_eq!(sent_by(&page, || driver.let_go()), []);
    assert!(driver.attach());
    assert_eq!(page.sent("Runtime.enable").len(), 2);
}

/// Each of these would go on under the user's hands: a slow page, a request held for a minute, a false size,
/// and their passkeys sent to nobody.
#[tokio::test(start_paused = true)]
async fn everything_an_agent_switched_on_is_switched_off() {
    let (page, driver) = driven(Vec::new());
    driver.ensure_focus_emulation();
    assert!(driver.ensure_virtual_authenticator().await);
    let slow = NetworkConditions {
        latency_ms: 400.0,
        ..NO_NETWORK_CONDITIONS
    };
    assert!(driver.set_network_conditions(Some(slow)).await);
    assert!(driver.set_cpu_throttling_rate(4.0).await);
    let rule = RequestHoldRule {
        url_contains: "/api".to_owned(),
        delay_ms: 60_000.0,
    };
    assert!(driver.set_request_holds(vec![rule]).await);
    let metrics = DeviceMetrics {
        width: 400.0,
        height: 300.0,
        device_scale_factor: 0.0,
    };
    assert!(driver.set_device_metrics(metrics).await);
    for (around, frame) in [("", "frame"), ("frame", "inner")] {
        let frame = json!({ "sessionId": frame });
        page.emit(around, "Target.attachedToTarget", frame);
    }
    let held = json!({ "requestId": "held", "request": { "url": "http://localhost/api" } });
    page.emit("frame", "Fetch.requestPaused", held);
    let line = json!({ "message": { "text": "a line" } });
    page.emit("", "Console.messageAdded", line);
    assert!(driver.set_dialog_response(DialogResponse {
        accept: true,
        ..DialogResponse::default()
    }));

    let sent = sent_by(&page, || driver.let_go());
    let no_limit = json!({
        "offline": false, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1,
    });
    let no_frames =
        json!({ "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true });
    let (held, frame) = (
        json!({ "requestId": "held" }),
        json!({ "sessionId": "frame" }),
    );
    let (full_speed, unfocused) = (json!({ "rate": 1 }), json!({ "enabled": false }));
    let mut wanted = vec![
        command("frame", "Fetch.continueRequest", held),
        command("", "Fetch.disable", Value::Null),
        command("", "Network.emulateNetworkConditions", no_limit),
        command("", "Emulation.setCPUThrottlingRate", full_speed),
        command("", "Target.setAutoAttach", no_frames),
        command("frame", "Runtime.runIfWaitingForDebugger", json!({})),
        command("", "Target.detachFromTarget", frame),
        command("inner", "Runtime.runIfWaitingForDebugger", json!({})),
        command("", "WebAuthn.disable", Value::Null),
        command("", "Emulation.setFocusEmulationEnabled", unfocused),
        command("", "Emulation.clearDeviceMetricsOverride", Value::Null),
    ];
    wanted.extend(domains_off());
    assert_eq!(sent, wanted);

    // Neither the request's own timer nor the setup of the new frames comes after it.
    let after = page.commands().len();
    sleep(Duration::from_secs(120)).await;
    assert_eq!(page.commands().len(), after);

    // The next call starts with nothing of it.
    assert!(driver.attach());
    assert!(driver.console_entries().is_empty());
    assert!(!driver.has_virtual_authenticator());
    assert!(driver.device_metrics().is_none());
    assert_eq!(driver.dialog_response(), Some(DialogResponse::default()));
    let throttles = driver.throttle_state().unwrap();
    assert!(throttles.network.is_none() && throttles.request_hold_rules.is_empty());
}

/// An install that lands after the user took the page would send their passkeys to nobody.
#[tokio::test(start_paused = true)]
async fn an_authenticator_on_its_way_does_not_come_after_it() {
    let (page, driver) = driven(vec![ReplyRule {
        on: "WebAuthn.enable".to_owned(),
        after_ms: Some(50),
        ..ReplyRule::default()
    }]);
    let install = driver.ensure_virtual_authenticator();
    driver.let_go();
    assert!(!install.await);
    assert_eq!(page.sent("WebAuthn.disable").len(), 1);
    assert!(page.sent("WebAuthn.addVirtualAuthenticator").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_page_that_is_gone_is_told_nothing() {
    let (page, driver) = driven(Vec::new());
    page.change(|page| page.destroyed = true);
    assert_eq!(sent_by(&page, || driver.let_go()), []);
}
