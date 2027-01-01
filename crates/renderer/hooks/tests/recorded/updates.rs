//! What a page does with the reports of its sessions: each one is written down.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_types::{SessionEvent, SessionUsage};
use kangentic_ui_hooks::session_update_coalescer::{SessionBatches, SessionUpdates};
use kangentic_ui_hooks::window::WindowFocus;
use kangentic_ui_utils_text::page::{Microtasks, Timers};
use serde_json::{Value, json};

use crate::play::FakeWindow;

impl SessionBatches for FakeWindow {
    fn batch_update_usage(&self, reports: IndexMap<String, SessionUsage>) {
        let reports: Vec<Value> = reports
            .iter()
            .map(|(id, usage)| json!([id, usage.context_window.used_tokens]))
            .collect();
        self.note(json!(["usage", reports]));
    }

    fn batch_add_events(&self, events: Vec<(String, SessionEvent)>) {
        let events: Vec<Value> = events
            .iter()
            .map(|(session_id, event)| json!([session_id, event.ts]))
            .collect();
        self.note(json!(["events", events]));
    }
}

pub fn updates_of(window: &Rc<FakeWindow>) -> SessionUpdates {
    SessionUpdates::new(
        Rc::clone(window) as Rc<dyn SessionBatches>,
        Rc::clone(window) as Rc<dyn Timers>,
        Rc::clone(window) as Rc<dyn Microtasks>,
        Rc::clone(window) as Rc<dyn WindowFocus>,
    )
}
