//! The messages of `mobile-bridge.ts`: which phone is renamed, cut off or given more rights.

use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Clock;
use kangentic_ipc_task_handlers::mobile_bridge::{
    MobileBridge, MobileBridgeMessages, RelayAnswer, Relays,
};
use kangentic_shared_types::{
    MobileBridgeStatus, MobileCapabilityVerb, MobilePairedDevice, MobileStartPairingResult,
    OrUnknown,
};
use serde_json::{Value, json};

use super::{app, told};
use crate::app::Failure;
use crate::register_all::messages;
use crate::tests::bench::Bench;

/// Writes down what it is asked. What answers with something fails with its own name.
struct Service(Rc<Bench>);

impl Service {
    fn note(&self, asked: Value) -> Result<(), Failure> {
        self.0.log(asked);
        Ok(())
    }
}

impl MobileBridge for Service {
    fn when_storage_ready(&self) -> LocalBoxFuture<'static, ()> {
        self.0.log(json!(["ready"]));
        Box::pin(async {})
    }

    fn status(&self) -> Result<MobileBridgeStatus, Failure> {
        self.0.log(json!(["status"]));
        Err("status".into())
    }

    fn start_pairing(&self) -> LocalBoxFuture<'static, Result<MobileStartPairingResult, Failure>> {
        self.0.log(json!(["start-pairing"]));
        Box::pin(async { Err("start-pairing".into()) })
    }

    fn cancel_pairing(&self) -> Result<(), Failure> {
        self.note(json!(["cancel-pairing"]))
    }

    fn devices(&self) -> Result<Vec<MobilePairedDevice>, Failure> {
        self.0.log(json!(["devices"]));
        Err("devices".into())
    }

    fn streamed_terminals(&self) -> Vec<String> {
        self.0.log(json!(["streamed"]));
        vec!["session-9".to_owned()]
    }

    fn revoke_device(&self, device_id: &str) -> Result<(), Failure> {
        self.note(json!(["revoke", device_id]))
    }

    fn rename_device(&self, device_id: &str, name: &str) -> Result<(), Failure> {
        self.note(json!(["rename", device_id, name]))
    }

    fn set_device_capabilities(
        &self,
        device_id: &str,
        capabilities: &[OrUnknown<MobileCapabilityVerb>],
    ) -> Result<(), Failure> {
        self.note(json!(["capabilities", device_id, capabilities]))
    }
}

/// A relay that nothing reaches.
struct NoRelay(Rc<Bench>);

impl Relays for NoRelay {
    fn get(
        &self,
        url: &str,
        _timeout: Duration,
    ) -> LocalBoxFuture<'static, Result<RelayAnswer, Failure>> {
        self.0.log(json!(["get", url]));
        Box::pin(async { Err("no relay".into()) })
    }
}

struct Still;

impl Clock for Still {
    fn now_ms(&self) -> f64 {
        0.0
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

fn phones(bench: &Rc<Bench>) -> Rc<MobileBridgeMessages> {
    Rc::new(MobileBridgeMessages {
        service: Rc::new(Service(bench.clone())),
        relays: Rc::new(NoRelay(bench.clone())),
        clock: Rc::new(Still),
        window: app(bench),
        send: Rc::new(|_| {}),
    })
}

#[tokio::test]
async fn each_phone_setting_reaches_the_bridge_with_what_the_page_named() {
    let verbs = json!(["read-board", "move-task"]);
    let rows: [(&str, Value, Result<Value, String>, Value); 8] = [
        (
            "mobile:getStatus",
            json!({}),
            Err("status".to_owned()),
            json!([["ready"], ["status"]]),
        ),
        (
            "mobile:startPairing",
            json!({}),
            Err("start-pairing".to_owned()),
            json!([["start-pairing"]]),
        ),
        (
            "mobile:cancelPairing",
            json!({}),
            Ok(Value::Null),
            json!([["cancel-pairing"]]),
        ),
        (
            "mobile:listDevices",
            json!({}),
            Err("devices".to_owned()),
            json!([["ready"], ["devices"]]),
        ),
        (
            "mobile:revokeDevice",
            json!({ "deviceId": "phone-1" }),
            Ok(Value::Null),
            json!([["revoke", "phone-1"]]),
        ),
        (
            "mobile:renameDevice",
            json!({ "deviceId": "phone-1", "displayName": "Kitchen" }),
            Ok(Value::Null),
            json!([["rename", "phone-1", "Kitchen"]]),
        ),
        (
            "mobile:setDeviceCapabilities",
            json!({ "deviceId": "phone-1", "capabilities": verbs }),
            Ok(Value::Null),
            json!([["capabilities", "phone-1", verbs]]),
        ),
        (
            "mobile:getTerminalStreams",
            json!({}),
            Ok(json!(["session-9"])),
            json!([["streamed"]]),
        ),
    ];
    for (name, params, answers, asked) in rows {
        let bench = Bench::new();
        let part = phones(&bench);
        let answer = told(|to| messages::phone_settings(to, &part), name, params).await;
        assert_eq!(answer, answers, "{name}");
        assert_eq!(Value::Array(bench.events()), asked, "{name}");
    }
}

#[tokio::test]
async fn a_relay_is_tried_at_the_address_that_was_typed() {
    let bench = Bench::new();
    let part = phones(&bench);
    let params = json!({ "relayUrl": "wss://relay.example.com" });
    let register = |to: &mut crate::tests::ask::One| messages::phone_settings(to, &part);
    let answer = told(register, "mobile:testRelay", params).await.unwrap();
    assert_eq!(answer["reachable"], false);
    let asked = json!(["get", "https://relay.example.com/healthz"]);
    assert_eq!(bench.events(), [asked]);
}
