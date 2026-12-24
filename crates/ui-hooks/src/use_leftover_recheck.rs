//! Asks from time to time whether the programs on screen still run, as long as something says that they do.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::queue_effect;
use dioxus::prelude::{use_context, use_hook};
use indexmap::IndexSet;
use kangentic_ui_helpers_board::page::{Clock, Spawn};
use kangentic_ui_helpers_text::page::{TimerId, Timers};
use kangentic_ui_stores::leftover_processes::{LeftoverProcesses, LeftoverProcessesState};
use kangentic_ui_stores::toasts::ToastsState;
use kangentic_ui_stores::{Store, Subscription};

use crate::leftover_processes::{Recheck, recheck_delay_ms, report_has_settled, rows_to_recheck};

/// What the questions work with. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct LeftoverRecheckPage {
    pub leftovers: LeftoverProcesses,
    pub toasts: Store<ToastsState>,
    pub timers: Rc<dyn Timers>,
    pub clock: Rc<dyn Clock>,
    pub spawn: Rc<dyn Spawn>,
}

struct Questions {
    page: LeftoverRecheckPage,
    /// The question that comes next, and when.
    next: Cell<Option<(TimerId, i64)>>,
    checks_in_flight: Cell<u32>,
    is_over: Cell<bool>,
    last_open_report_id: RefCell<Option<String>>,
}

impl Questions {
    fn watched(&self) -> Recheck {
        let toasts = self.page.toasts.get();
        let visible: IndexSet<String> = toasts.toasts.iter().map(|toast| toast.id.clone()).collect();
        rows_to_recheck(&self.page.leftovers.get(), &visible)
    }

    fn cancel_next(&self) {
        if let Some((timer, _)) = self.next.take() {
            self.page.timers.clear_timeout(timer);
        }
    }

    fn schedule_next(self: &Rc<Self>) {
        if self.is_over.get() || self.checks_in_flight.get() > 0 {
            return;
        }
        let Some(youngest_reported_at) = self.watched().youngest_reported_at else {
            return;
        };
        let now = self.page.clock.now();
        let delay = recheck_delay_ms(&youngest_reported_at, now);
        let due_at = now + i64::from(delay);
        if self.next.get().is_some_and(|(_, next)| next <= due_at) {
            return;
        }
        self.cancel_next();
        let this = Rc::clone(self);
        let run = Box::new(move || {
            this.next.set(None);
            this.check_now();
        });
        let timer = self.page.timers.set_timeout(f64::from(delay), run);
        self.next.set(Some((timer, due_at)));
    }

    fn check_now(self: &Rc<Self>) {
        let process_ids = self.watched().process_ids;
        if process_ids.is_empty() {
            return;
        }
        self.checks_in_flight.set(self.checks_in_flight.get() + 1);
        let answered = self.page.leftovers.recheck(process_ids);
        let this = Rc::clone(self);
        self.page.spawn.spawn(Box::pin(async move {
            answered.await;
            this.checks_in_flight.set(this.checks_in_flight.get() - 1);
            this.schedule_next();
        }));
    }

    /// Closes the toast of a report whose programs are all over.
    fn close_settled_toasts(&self) {
        let leftover = self.page.leftovers.get();
        for (report_id, toast_id) in leftover.report_toasts.iter() {
            let report = leftover.reports.get(report_id);
            if report.is_some_and(|report| report_has_settled(report, &leftover.stop_states)) {
                self.page.toasts.set(|toasts| toasts.dismiss_toast(toast_id));
                self.page.leftovers.set(|state| state.release_toast(report_id));
            }
        }
    }

    fn follow(self: &Rc<Self>, state: &LeftoverProcessesState) {
        self.close_settled_toasts();
        let open_report_id = state.open_report_id.clone();
        let before = self.last_open_report_id.replace(open_report_id.clone());
        if open_report_id.is_some() && open_report_id != before {
            // A list that just opened tells the truth at once.
            self.cancel_next();
            self.check_now();
        } else {
            self.schedule_next();
        }
    }
}

/// Asks until what comes back is dropped.
#[must_use = "dropping it ends the questions"]
pub fn recheck_leftovers(page: LeftoverRecheckPage) -> Subscription {
    let questions = Rc::new(Questions {
        next: Cell::default(),
        checks_in_flight: Cell::default(),
        is_over: Cell::default(),
        last_open_report_id: RefCell::new(page.leftovers.get().open_report_id.clone()),
        page,
    });
    let follows = Rc::clone(&questions);
    let of_leftovers = questions
        .page
        .leftovers
        .store()
        .subscribe(move |state, _| follows.follow(state));
    let follows = Rc::clone(&questions);
    let of_toasts = questions
        .page
        .toasts
        .subscribe(move |_, _| follows.schedule_next());
    questions.schedule_next();
    Subscription::new(move || {
        questions.is_over.set(true);
        drop((of_leftovers, of_toasts));
        questions.cancel_next();
    })
}

/// `useLeftoverRecheck`. One component calls it, the layout around every page.
pub fn use_leftover_recheck() {
    let running = use_hook(|| Rc::new(RefCell::new(None)));
    let page = use_context::<LeftoverRecheckPage>();
    if running.borrow().is_none() {
        queue_effect(move || {
            let questions = recheck_leftovers(page);
            running.replace(Some(questions));
        });
    }
}
