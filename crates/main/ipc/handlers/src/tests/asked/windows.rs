//! The messages of `pop-out.ts`: each does its own thing to the window the page named.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_ipc_task_handlers::pop_out::{Desk, OpenerWindow, PopOutMessages, PopOutWindows};
use kangentic_pop_out::Rect;
use kangentic_shared_types::{PopOutAdoption, PopOutDescriptor, PopOutKind, Session};
use serde_json::{Value, json};

use super::{PAGE, app, told};
use crate::app::Failure;
use crate::register_all::messages;
use crate::tests::bench::Bench;

/// Writes down what it is asked. No window is open.
struct Windows(Rc<Bench>);

impl PopOutWindows for Windows {
    fn open(
        &self,
        descriptor: PopOutDescriptor,
        seed: Option<Value>,
        opener: Rect,
    ) -> Result<bool, Failure> {
        let left = if opener == screen(1.0) {
            "clicked"
        } else {
            "other"
        };
        self.0.log(json!(["open", descriptor, seed, left]));
        Ok(true)
    }

    fn close(&self, descriptor: &PopOutDescriptor) {
        self.0.log(json!(["close", descriptor]));
    }

    fn focus(&self, descriptor: &PopOutDescriptor, _: Option<&Session>) -> bool {
        self.0.log(json!(["focus", descriptor]));
        true
    }

    fn has(&self, descriptor: &PopOutDescriptor) -> bool {
        self.0.log(json!(["has", descriptor]));
        true
    }

    fn list_open_keys(&self) -> Vec<String> {
        vec!["monitor".to_owned()]
    }

    fn await_adoption(&self, page_id: u32) -> LocalBoxFuture<'static, Option<PopOutAdoption>> {
        self.0.log(json!(["adopt", page_id]));
        Box::pin(async { None })
    }

    fn set_prewarm_demand(&self, page_id: u32, kind: PopOutKind, wanted: bool) {
        self.0.log(json!(["prewarm", page_id, kind, wanted]));
    }

    fn clear_prewarm_demand(&self, page_id: u32) {
        self.0.log(json!(["no-prewarm", page_id]));
    }
}

fn screen(x: f64) -> Rect {
    Rect {
        x,
        y: 0.0,
        width: 800.0,
        height: 600.0,
    }
}

/// The page that asks is in a window at 1.
struct Screens;

impl Desk for Screens {
    fn window_of(&self, page_id: u32) -> Option<OpenerWindow> {
        (page_id == PAGE).then(|| OpenerWindow::At(screen(1.0)))
    }

    fn primary_display(&self) -> Rect {
        screen(0.0)
    }
}

#[tokio::test]
async fn each_message_about_a_window_of_its_own_reaches_the_windows_with_what_the_page_named() {
    let monitor = json!({ "kind": "monitor", "params": {} });
    let asked = json!({ "descriptor": monitor });
    let rows: [(&str, Value, Value, Value); 7] = [
        (
            "popOut:open",
            json!({ "descriptor": monitor, "seed": { "tab": 2 } }),
            json!(true),
            json!([["open", monitor, { "tab": 2 }, "clicked"]]),
        ),
        (
            "popOut:close",
            asked.clone(),
            Value::Null,
            json!([["close", monitor]]),
        ),
        (
            "popOut:focus",
            asked.clone(),
            json!(true),
            json!([["focus", monitor]]),
        ),
        (
            "popOut:isOpen",
            asked,
            json!(true),
            json!([["has", monitor]]),
        ),
        ("popOut:listOpen", json!({}), json!(["monitor"]), json!([])),
        (
            "popOut:adopt",
            json!({}),
            Value::Null,
            json!([["adopt", PAGE]]),
        ),
        (
            "popOut:prewarm",
            json!({ "kind": "monitor", "wanted": true }),
            Value::Null,
            json!([["prewarm", PAGE, "monitor", true]]),
        ),
    ];
    for (name, params, answers, done) in rows {
        let bench = Bench::new();
        let fake = app(&bench);
        let part = Rc::new(PopOutMessages {
            windows: Rc::new(Windows(bench.clone())),
            desk: Rc::new(Screens),
            main_window: fake.clone(),
            open: fake.clone(),
            sessions: fake,
        });
        let register = |to: &mut crate::tests::ask::One| messages::pop_outs(to, &part);
        assert_eq!(told(register, name, params).await, Ok(answers), "{name}");
        assert_eq!(Value::Array(bench.events()), done, "{name}");
    }
}
