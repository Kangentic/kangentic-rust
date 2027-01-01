//! Whether a terminal that comes on the screen may take the keyboard.
//!
//! Several can come at once, in any order, so none decides for itself. What the user did last decides.

use std::cell::RefCell;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::dictation::dictation_target::{
    FocusedWindowTerminal, TerminalView, TerminalWindowLayers, resolve_focused_window_terminal,
};
use crate::page::{Clock, Element, Page};
use crate::terminal::terminal_grid_registry::TerminalTrace;

/// A claim ends after this long, for the terminal that never comes. The focus moving to another window ends it
/// first.
pub const ARRIVAL_CLAIM_TTL_MS: i64 = 30_000;
/// After one terminal took the keyboard, no other does for this long.
pub const ARRIVAL_BURST_MS: i64 = 500;

/// The user asked for a terminal that is not on the screen yet.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArrivalFocusClaim {
    pub session_id: String,
    /// [`TerminalWindowLayers::focus_fingerprint`] at the time.
    pub fingerprint: String,
    pub at: i64,
}

impl ArrivalFocusClaim {
    fn is_live(&self, fingerprint: &str, now: i64) -> bool {
        self.fingerprint == fingerprint && now - self.at <= ARRIVAL_CLAIM_TTL_MS
    }
}

/// The last terminal that took the keyboard with nothing to say it should.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrivalGrant {
    pub session_id: String,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArrivalFocusReason {
    /// Something covers the terminal.
    Hidden,
    Claim,
    ClaimMismatch,
    /// It is the focused window's terminal.
    Window,
    WindowMismatch,
    /// The user is typing somewhere.
    Occupied,
    /// Another terminal has just taken the keyboard.
    BurstTaken,
    Unclaimed,
}

/// What a terminal's arrival is judged by.
#[derive(Debug, Clone, Copy)]
pub struct ArrivalFocusInput<'a> {
    pub session_id: &'a str,
    pub terminal_visible: bool,
    pub claim: Option<&'a ArrivalFocusClaim>,
    pub now: i64,
    pub window_focus_fingerprint: &'a str,
    pub focused_window_terminal: Option<&'a FocusedWindowTerminal>,
    pub focus_is_in_typing_surface: bool,
    pub last_grant: Option<&'a ArrivalGrant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ArrivalFocusDecision {
    pub allow: bool,
    pub reason: ArrivalFocusReason,
}

/// What brought the terminal here, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArrivalFocusSite {
    TabInit,
    DeferredInit,
    MountReplay,
    Reload,
    ReplayWatchdog,
    ReplayError,
}

/// Each step that has something to say decides, and never leaves it to the next. Two terminals that come at
/// once would both get through otherwise.
#[must_use]
pub fn resolve_arrival_focus(input: ArrivalFocusInput<'_>) -> ArrivalFocusDecision {
    use ArrivalFocusReason as Reason;
    let decide = |allow, reason| ArrivalFocusDecision { allow, reason };
    if !input.terminal_visible {
        return decide(false, Reason::Hidden);
    }
    let claim = input
        .claim
        .filter(|claim| claim.is_live(input.window_focus_fingerprint, input.now));
    if let Some(claim) = claim {
        return if claim.session_id == input.session_id {
            decide(true, Reason::Claim)
        } else {
            decide(false, Reason::ClaimMismatch)
        };
    }
    if let Some(terminal) = input.focused_window_terminal {
        return if terminal.session_id.as_deref() == Some(input.session_id) {
            decide(true, Reason::Window)
        } else {
            decide(false, Reason::WindowMismatch)
        };
    }
    if input.focus_is_in_typing_surface {
        return decide(false, Reason::Occupied);
    }
    let was_just_taken = input.last_grant.is_some_and(|grant| {
        grant.session_id != input.session_id && input.now - grant.at <= ARRIVAL_BURST_MS
    });
    if was_just_taken {
        return decide(false, Reason::BurstTaken);
    }
    decide(true, Reason::Unclaimed)
}

#[must_use]
pub fn focus_is_in_typing_surface(page: &impl Page) -> bool {
    page.active_element().is_some_and(|active| {
        !page.is_body(&active)
            && active.matches("input, textarea, select, [contenteditable=\"true\"]")
    })
}

/// Whether the user can see the terminal: at one of five places in it, nothing else is on top. What its own
/// pane draws over it counts as the terminal.
#[must_use]
pub fn is_arriving_terminal_visible<CurrentPage: Page>(
    page: &CurrentPage,
    element: &CurrentPage::Element,
) -> bool {
    const PLACES: [(f64, f64); 5] = [
        (0.5, 0.5),
        (0.25, 0.25),
        (0.75, 0.25),
        (0.25, 0.75),
        (0.75, 0.75),
    ];
    let rect = element.rect();
    if !rect.has_area() {
        return false;
    }
    let host = element.closest("[data-terminal-host]");
    let pane = host.as_ref().unwrap_or(element);
    PLACES.iter().any(|(x, y)| {
        page.element_from_point(rect.left + rect.width * x, rect.top + rect.height * y)
            .is_some_and(|hit| pane.contains(&hit))
    })
}

/// Decides for every terminal of the window. The window keeps one.
pub struct ArrivalFocus {
    claim: RefCell<Option<ArrivalFocusClaim>>,
    last_grant: RefCell<Option<ArrivalGrant>>,
    clock: Rc<dyn Clock>,
    trace: Rc<TerminalTrace>,
}

impl ArrivalFocus {
    #[must_use]
    pub fn new(clock: Rc<dyn Clock>, trace: Rc<TerminalTrace>) -> Self {
        Self {
            claim: RefCell::default(),
            last_grant: RefCell::default(),
            clock,
            trace,
        }
    }

    /// The user asked for this session's terminal, which may not be on the screen yet. `None` takes an earlier
    /// claim back.
    pub fn claim_arrival_focus(&self, session_id: Option<&str>, layers: &TerminalWindowLayers<'_>) {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            self.claim.replace(None);
            self.trace
                .trace_with(None, "arrival-claim-clear", || json!({}));
            return;
        };
        let fingerprint = layers.focus_fingerprint();
        self.claim.replace(Some(ArrivalFocusClaim {
            session_id: session_id.to_owned(),
            fingerprint: fingerprint.clone(),
            at: self.clock.now(),
        }));
        self.trace.trace_with(
            Some(session_id),
            "arrival-claim",
            || json!({ "fingerprint": fingerprint }),
        );
    }

    #[must_use]
    pub fn is_arrival_claimed(&self, session_id: &str, layers: &TerminalWindowLayers<'_>) -> bool {
        self.claim.borrow().as_ref().is_some_and(|claim| {
            claim.session_id == session_id
                && claim.is_live(&layers.focus_fingerprint(), self.clock.now())
        })
    }

    /// Whether the session's terminal, which has just come on the screen, may take the keyboard. One with no
    /// session always may, and one whose element is not given counts as visible.
    pub fn may_take_arrival_focus<CurrentPage: Page>(
        &self,
        page: &CurrentPage,
        view: &TerminalView<'_>,
        session_id: Option<&str>,
        site: ArrivalFocusSite,
        terminal_element: Option<&CurrentPage::Element>,
    ) -> bool {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return true;
        };
        let now = self.clock.now();
        let claim = self.claim.borrow().clone();
        let fingerprint = view.layers.focus_fingerprint();
        let window_terminal = resolve_focused_window_terminal(view);
        let terminal_visible =
            terminal_element.is_none_or(|element| is_arriving_terminal_visible(page, element));
        let decision = resolve_arrival_focus(ArrivalFocusInput {
            session_id,
            terminal_visible,
            claim: claim.as_ref(),
            now,
            window_focus_fingerprint: &fingerprint,
            focused_window_terminal: window_terminal.as_ref(),
            focus_is_in_typing_surface: focus_is_in_typing_surface(page),
            last_grant: self.last_grant.borrow().as_ref(),
        });
        self.trace.trace_with(Some(session_id), "arrival-focus", || {
            json!({
                "allow": decision.allow,
                "reason": decision.reason,
                "site": site,
                "terminalVisible": terminal_visible,
                "claimSessionId": claim.as_ref().map(|claim| &claim.session_id),
                "claimFingerprint": claim.as_ref().map(|claim| &claim.fingerprint),
                "claimAgeMs": claim.as_ref().map(|claim| now - claim.at),
                "liveFingerprint": fingerprint,
                "focusedWindowSessionId": window_terminal.as_ref().map(|terminal| &terminal.session_id),
            })
        });
        if decision.reason == ArrivalFocusReason::Unclaimed {
            self.last_grant.replace(Some(ArrivalGrant {
                session_id: session_id.to_owned(),
                at: now,
            }));
        }
        decision.allow
    }
}
