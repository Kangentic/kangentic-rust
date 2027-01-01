//! Gives the keyboard back when an agent's click in a Browser pane takes it from the user, and sends the keys
//! typed meanwhile where the user was typing.

use std::cell::{Cell, RefCell};

use kangentic_shared_types::Session;

use kangentic_ui_utils_board::dictation::dictation_target::is_running_session;
use kangentic_ui_utils_board::dictation::text_target::{
    XTERM_HELPER_CLASS, apply_bytes_to_text_target, is_text_target,
};
use kangentic_ui_utils_board::page::{Element, Page};

/// How long after an agent's input the guard still gives the keyboard back.
pub const AGENT_INPUT_GUARD_TAIL_MS: u32 = 150;

/// Where the keyboard was when an agent's input began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmInput {
    pub active_is_body: bool,
    pub active_inside_pane: bool,
    pub active_is_text_target: bool,
}

/// Whether there is something to give the keyboard back to. A move inside the pane is the user's own, unless
/// they were typing in a field there.
#[must_use]
pub fn should_arm_focus_guard(active: Option<ArmInput>) -> bool {
    active.is_some_and(|active| {
        !active.active_is_body && (active.active_is_text_target || !active.active_inside_pane)
    })
}

/// Where the keyboard is after an agent's input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoreInput {
    pub restore_target_connected: bool,
    pub active_is_restore_target: bool,
    pub active_is_guest: bool,
    pub active_inside_pane: bool,
}

#[must_use]
pub fn should_restore_stolen_focus(input: RestoreInput) -> bool {
    input.restore_target_connected
        && !input.active_is_restore_target
        && (input.active_is_guest || input.active_inside_pane)
}

/// The checks to run after an agent's input ended: [`AgentInputFocusGuard::check`] as soon as the page is
/// done with what it is doing, and [`AgentInputFocusGuard::finish`] after [`AGENT_INPUT_GUARD_TAIL_MS`].
///
/// One that comes after the guard was armed again or let go does nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingChecks(u64);

/// The guard of one Browser pane (`useAgentInputFocusGuard`).
///
/// The pane's screen calls it for what the main process says about its own guest page, and for every press of
/// the pointer or a key that the page's document sees first. It drops the guard when it closes.
pub struct AgentInputFocusGuard<PageElement> {
    /// What the user had the keyboard in, while the guard is armed.
    restore_target: RefCell<Option<PageElement>>,
    /// The last terminal that had the keyboard when it was armed.
    armed_session_id: RefCell<Option<String>>,
    /// Goes up when the checks that wait are called off.
    checks: Cell<u64>,
}

impl<PageElement> Default for AgentInputFocusGuard<PageElement> {
    fn default() -> Self {
        Self {
            restore_target: RefCell::default(),
            armed_session_id: RefCell::default(),
            checks: Cell::default(),
        }
    }
}

fn is_inside<PageElement: Element>(pane: Option<&PageElement>, element: &PageElement) -> bool {
    pane.is_some_and(|pane| pane.contains(element))
}

impl<PageElement: Element> AgentInputFocusGuard<PageElement> {
    fn call_off_checks(&self) {
        self.checks.set(self.checks.get() + 1);
    }

    fn disarm(&self) {
        self.call_off_checks();
        self.restore_target.replace(None);
        self.armed_session_id.replace(None);
    }

    /// An agent starts to use the page. Notes what the user has the keyboard in.
    pub fn agent_input_started(
        &self,
        page: &impl Page<Element = PageElement>,
        pane: Option<&PageElement>,
        last_focused_session_id: Option<String>,
    ) {
        self.call_off_checks();
        let active = page.active_element().filter(Element::is_html);
        let arm = active.as_ref().map(|active| ArmInput {
            active_is_body: page.is_body(active),
            active_inside_pane: is_inside(pane, active),
            active_is_text_target: is_text_target(Some(active)),
        });
        if !should_arm_focus_guard(arm) {
            self.disarm();
            return;
        }
        self.restore_target.replace(active);
        self.armed_session_id.replace(last_focused_session_id);
    }

    /// The agent has stopped using the page.
    #[must_use]
    pub fn agent_input_ended(&self) -> PendingChecks {
        PendingChecks(self.checks.get())
    }

    /// Gives the keyboard back when the pane took it.
    pub fn check(
        &self,
        pending: PendingChecks,
        page: &impl Page<Element = PageElement>,
        pane: Option<&PageElement>,
    ) {
        if pending.0 != self.checks.get() {
            return;
        }
        let Some(target) = self.restore_target.borrow().clone() else {
            return;
        };
        let active = page.active_element();
        let should_restore = should_restore_stolen_focus(RestoreInput {
            restore_target_connected: page.contains(&target),
            active_is_restore_target: active.as_ref() == Some(&target),
            active_is_guest: active
                .as_ref()
                .is_some_and(|active| active.tag_name() == "WEBVIEW"),
            active_inside_pane: active
                .as_ref()
                .is_some_and(|active| is_inside(pane, active)),
        });
        if should_restore {
            self.restore_target.replace(None);
            target.focus();
        }
    }

    /// Checks a last time and lets go.
    pub fn finish(
        &self,
        pending: PendingChecks,
        page: &impl Page<Element = PageElement>,
        pane: Option<&PageElement>,
    ) {
        if pending.0 == self.checks.get() {
            self.check(pending, page, pane);
            self.disarm();
        }
    }

    /// The user pressed a key while the agent had the keyboard. A field gets it here. For a terminal it gives
    /// the session to write the bytes to, and nobody waits for that write.
    #[must_use]
    pub fn user_key_during_drive(
        &self,
        page: &impl Page<Element = PageElement>,
        sessions: &[Session],
        bytes: &str,
    ) -> Option<String> {
        let target = self.restore_target.borrow().clone()?;
        if !page.contains(&target) {
            return None;
        }
        if target.has_class(XTERM_HELPER_CLASS) {
            let armed = self.armed_session_id.borrow().clone();
            return armed.filter(|session_id| is_running_session(sessions, Some(session_id)));
        }
        if is_text_target(Some(&target)) {
            apply_bytes_to_text_target(&target, bytes);
        }
        None
    }

    /// The user pressed the pointer or a key on `target`. Anywhere but where they were, that is their choice of
    /// a new place, and the guard lets go. A press that a script made does not count.
    pub fn user_gesture(&self, is_trusted: bool, target: Option<&PageElement>) {
        let restore_target = self.restore_target.borrow().clone();
        let moved_on = restore_target.is_some_and(|guarded| {
            // `contains` counts the element itself.
            !target.is_some_and(|target| guarded.contains(target))
        });
        if is_trusted && moved_on {
            self.disarm();
        }
    }
}
