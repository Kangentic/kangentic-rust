//! Whether a Browser pane shows that an agent works in it.
//!
//! An agent works in short calls, a quarter of a second each, with a second or more of thinking between them. The
//! mark opens with the first call and stays across the gaps, so a whole run is one mark that comes and goes once.

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::use_hook;
use dioxus::prelude::use_context;
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::SessionStatus;
use kangentic_ui_stores::agent_drive::AgentDriveState;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{Store, Subscription};
use kangentic_ui_utils_text::page::{TimerId, Timers};
use serde::Serialize;

use crate::reactive::{Effect, Live, use_live, use_store};

/// How far apart two calls may be and still be one run. The widest gap that was measured is 4.4 seconds.
pub const AGENT_DRIVE_VEIL_LINK_MS: f64 = 5000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AgentDriveVeilState {
    /// Whether the mark shows.
    pub visible: bool,
    /// Whether the page takes no clicks. It is the same as `visible`, and a field of its own because the mark
    /// fades and this does not.
    pub blocking: bool,
    /// The agent stopped, so the mark goes fast. A run that just ends fades slowly.
    pub stopped: bool,
}

/// The root makes one and gives it as a context.
#[derive(Clone)]
pub struct AgentDriveVeilPage {
    pub timers: Rc<dyn Timers>,
    pub sessions: Store<SessionState>,
    pub drives: Store<AgentDriveState>,
}

/// What the mark was last drawn with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentDriveVeilDrawn {
    session_id: Option<String>,
    is_driving: bool,
    is_released: bool,
    interrupts: u32,
}

/// Whether the agent of a session has stopped. An activity that is not known yet does not count, so it never ends
/// the mark of an agent that works.
fn is_released(state: &SessionState, session_id: Option<&str>) -> bool {
    let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
        return false;
    };
    let mut sessions = state.sessions.iter();
    let session = sessions.find(|session| session.id == session_id);
    session.is_some_and(|session| session.status != SessionStatus::Running)
        || requires_user_interaction(state.session_activity.get(session_id).copied())
}

fn is_driving(state: &AgentDriveState, session_id: Option<&str>) -> bool {
    state.is_driving(session_id.filter(|id| !id.is_empty()))
}

fn interrupts_of(state: &AgentDriveState, session_id: Option<&str>) -> u32 {
    let session_id = session_id.filter(|id| !id.is_empty());
    let count = session_id.and_then(|id| state.user_interrupts.get(id));
    count.copied().unwrap_or_default()
}

impl AgentDriveVeilDrawn {
    /// `is_offscreen_driving` says that an agent works in the page of this session where no pane shows it.
    #[must_use]
    pub fn read(
        page: &AgentDriveVeilPage,
        session_id: Option<&str>,
        is_offscreen_driving: bool,
    ) -> Self {
        let drives = page.drives.get();
        Self {
            session_id: session_id.map(str::to_owned),
            is_driving: is_driving(&drives, session_id) || is_offscreen_driving,
            is_released: is_released(&page.sessions.get(), session_id),
            interrupts: interrupts_of(&drives, session_id),
        }
    }
}

struct Run {
    timers: Rc<dyn Timers>,
    is_visible: Live<bool>,
    was_driving: Cell<bool>,
    next_change: Cell<Option<TimerId>>,
}

impl Run {
    fn cancel(&self) {
        if let Some(timer) = self.next_change.take() {
            self.timers.clear_timeout(timer);
        }
    }

    /// Shows or hides the mark later. A change that waits already does not happen.
    fn change_in(self: &Rc<Self>, delay_ms: f64, is_visible: bool) {
        self.cancel();
        let this = Rc::clone(self);
        let change = Box::new(move || {
            this.next_change.set(None);
            this.is_visible.set(|visible| visible.0 = is_visible);
        });
        self.next_change
            .set(Some(self.timers.set_timeout(delay_ms, change)));
    }

    /// The session changed, or the pane goes. Nothing will ever say that the old session's run is over.
    fn forget(&self) {
        self.cancel();
        self.was_driving.set(false);
        self.is_visible.set(|visible| visible.0 = false);
    }
}

/// The mark of one place that shows it.
pub struct AgentDriveVeil {
    run: Rc<Run>,
    interrupts: Effect<u32>,
    released: Effect<bool>,
    /// The last one, so that its end comes after the others when the pane goes.
    session: RefCell<Option<Option<String>>>,
}

impl AgentDriveVeil {
    #[must_use]
    pub fn new(timers: Rc<dyn Timers>) -> Self {
        Self {
            run: Rc::new(Run {
                timers,
                is_visible: Live::default(),
                was_driving: Cell::default(),
                next_change: Cell::default(),
            }),
            interrupts: Effect::default(),
            released: Effect::default(),
            session: RefCell::default(),
        }
    }

    /// Whether the run shows. A component reads it to be drawn again.
    #[must_use]
    pub fn is_visible(&self) -> &Live<bool> {
        &self.run.is_visible
    }

    /// What to show. A stop counts at once, with no timer between.
    #[must_use]
    pub fn state(&self, drawn: &AgentDriveVeilDrawn) -> AgentDriveVeilState {
        let is_shown = self.run.is_visible.get().0 && !drawn.is_released;
        AgentDriveVeilState {
            visible: is_shown,
            blocking: is_shown,
            stopped: drawn.is_released,
        }
    }

    /// Does what follows from a drawing: the effects of the original, in their order.
    pub fn after_draw(&self, drawn: &AgentDriveVeilDrawn) {
        let run = &self.run;
        let before = self.session.replace(Some(drawn.session_id.clone()));
        if before.is_some_and(|before| before != drawn.session_id) {
            run.forget();
        }
        // It opens at once, and closes when no call came for a while.
        if run.was_driving.replace(drawn.is_driving) != drawn.is_driving {
            let delay_ms = if drawn.is_driving {
                0.0
            } else {
                AGENT_DRIVE_VEIL_LINK_MS
            };
            run.change_in(delay_ms, drawn.is_driving);
        }
        // Ctrl+C is an event. What the agent does may never say so, or only seconds later.
        self.interrupts.update(drawn.interrupts, |interrupts| {
            if *interrupts > 0 {
                run.change_in(0.0, false);
            }
            None::<Subscription>
        });
        self.released.update(drawn.is_released, |is_released| {
            if *is_released {
                run.change_in(0.0, false);
            }
            None::<Subscription>
        });
    }
}

impl Drop for AgentDriveVeil {
    fn drop(&mut self) {
        self.run.cancel();
    }
}

/// `useAgentDriveVeil`. Every mark of a pane reads it, so that they come and go together. `is_offscreen_driving` is
/// for the Browser button of a window, and a pane itself gives `false`.
#[must_use]
pub fn use_agent_drive_veil(
    session_id: Option<&str>,
    is_offscreen_driving: bool,
) -> AgentDriveVeilState {
    let page = use_context::<AgentDriveVeilPage>();
    let veil = use_hook(|| Rc::new(AgentDriveVeil::new(Rc::clone(&page.timers))));
    let _ = use_live(veil.is_visible());
    let of_session = session_id.map(str::to_owned);
    let _ = use_store(&page.sessions, move |state| {
        is_released(state, of_session.as_deref())
    });
    let of_drives = session_id.map(str::to_owned);
    let _ = use_store(&page.drives, move |state| {
        let id = of_drives.as_deref();
        (is_driving(state, id), interrupts_of(state, id))
    });
    let drawn = AgentDriveVeilDrawn::read(&page, session_id, is_offscreen_driving);
    let state = veil.state(&drawn);
    use_effect_each_drawing(move || veil.after_draw(&drawn));
    state
}
