//! Who keeps the keyboard while an agent uses the page, beside what the original answers.

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::Session;
use kangentic_ui_browser::agent_input_focus_guard::*;
use kangentic_ui_utils_board::dictation::dictation_target::LastFocusedTerminal;
use kangentic_ui_utils_board::page::Page;
use serde::Serialize;
use serde_json::{Value, json};

use crate::fake_page::{FakeElement, FakePage};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in cases(fixture) {
        case.assert_returns(&port(&case));
    }
}

#[test]
fn guard_decisions() {
    check("arm-focus-guard", |case| {
        let input: Value = case.argument(0);
        let is = |key: &str| input[key].as_bool().unwrap();
        should_arm_focus_guard(is("hasActiveElement").then(|| ArmInput {
            active_is_body: is("activeIsBody"),
            active_inside_pane: is("activeInsidePane"),
            active_is_text_target: is("activeIsTextTarget"),
        }))
    });
    check("restore-stolen-focus", |case| {
        let input: Value = case.argument(0);
        let is = |key: &str| input[key].as_bool().unwrap();
        should_restore_stolen_focus(RestoreInput {
            restore_target_connected: is("restoreTargetConnected"),
            active_is_restore_target: is("activeIsRestoreTarget"),
            active_is_guest: is("activeIsGuest"),
            active_inside_pane: is("activeInsidePane"),
        })
    });
    check("agent-input-guard-tail", |_| AGENT_INPUT_GUARD_TAIL_MS);
}

fn guard_session(id: &str, status: &str) -> Session {
    serde_json::from_value(json!({
        "id": id, "taskId": "t", "projectId": "p", "pid": null, "status": status, "shell": "sh", "cwd": "/",
        "startedAt": "", "exitCode": null, "resuming": false, "agentSessionId": null,
    }))
    .unwrap()
}

/// A Browser pane's guard with a screen that runs its checks when they are due.
struct Pane {
    page: FakePage,
    element: Option<FakeElement>,
    guard: AgentInputFocusGuard<FakeElement>,
    last_focused: LastFocusedTerminal,
    sessions: [Session; 3],
    now: u64,
    waiting: Vec<(u64, bool, PendingChecks)>,
}

impl Pane {
    fn wait(&mut self, milliseconds: u64) {
        self.now += milliseconds;
        // The sort is stable, so of two that are due together the older one runs first.
        self.waiting.sort_by_key(|(at, ..)| *at);
        let still_waiting = self.waiting.partition_point(|(at, ..)| *at <= self.now);
        for (_, is_last, pending) in self.waiting.drain(..still_waiting) {
            if is_last {
                self.guard
                    .finish(pending, &self.page, self.element.as_ref());
            } else {
                self.guard.check(pending, &self.page, self.element.as_ref());
            }
        }
    }

    fn run(&mut self, step: &Value) {
        let text = step[1].as_str();
        match step[0].as_str().unwrap() {
            "agent" if step[1] == json!(true) => self.guard.agent_input_started(
                &self.page,
                self.element.as_ref(),
                self.last_focused.session_id(),
            ),
            "agent" => {
                let pending = self.guard.agent_input_ended();
                self.waiting.push((self.now, false, pending));
                let tail = u64::from(AGENT_INPUT_GUARD_TAIL_MS);
                self.waiting.push((self.now + tail, true, pending));
            }
            "wait" => self.wait(step[1].as_u64().unwrap()),
            "key" => {
                let bytes = text.unwrap();
                let session = self
                    .guard
                    .user_key_during_drive(&self.page, &self.sessions, bytes);
                if let Some(session_id) = session {
                    self.page.note(json!(["write", session_id, bytes]));
                }
            }
            "gesture" => {
                let target = self.page.find(step[2].as_str());
                self.guard
                    .user_gesture(step[1] == json!(true), target.as_ref());
            }
            "focus" => self.page.set_active(text),
            "leave" => self.page.disconnect(text.unwrap()),
            _ => self.last_focused.note_terminal_focus(text),
        }
    }
}

#[test]
fn giving_the_keyboard_back() {
    let mut focused = 0;
    for case in cases("agent-input-focus-guard") {
        let page = FakePage::new(case.argument(0));
        let mut pane = Pane {
            element: page.find(Some("pane")).filter(|_| case.argument(1)),
            page,
            guard: AgentInputFocusGuard::default(),
            last_focused: LastFocusedTerminal::default(),
            sessions: [
                guard_session("a", "running"),
                guard_session("b", "running"),
                guard_session("x", "exited"),
            ],
            now: 0,
            waiting: Vec::new(),
        };
        pane.last_focused.note_terminal_focus(Some("x"));
        let steps: Vec<Value> = case.argument(2);
        let step = |step: &Value| {
            let before = pane.page.log().len();
            pane.run(step);
            pane.page.log().split_off(before)
        };
        case.assert_returns(&steps.iter().map(step).collect::<Vec<_>>());
        focused += usize::from(
            pane.page
                .log()
                .iter()
                .any(|entry| entry[0] == json!("focus")),
        );
        assert!(pane.page.active_element().is_some());
    }
    assert!(focused > 20, "only {focused} cases give the keyboard back");
}
