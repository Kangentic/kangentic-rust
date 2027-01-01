//! The monitor over the board, beside the rail.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::Runtime;
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::PopOutDescriptor;
use kangentic_ui_common::layout::app_chrome::{BESIDE_RAIL_CLASS, PAGE_HEADER_CLASS};
use kangentic_ui_common::page::{self, is_key, use_document_bubble};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::SQUARE_ACTIVITY;
use kangentic_ui_pop_out::detachable_surface_header::DetachableSurfaceHeader;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_window_manager::use_windows_app;

use crate::monitor::lazy_monitor::LazyMonitor;
use crate::monitor::monitor_detail_layer::MonitorDetailLayer;
use crate::monitor::resync_board_after_monitor_write::resync_board_after_monitor_write;
use crate::terminals_page::{TerminalsPage, use_terminals_page};

/// How long changes of the board are gathered before the rows are read again.
const BOARD_REFETCH_DEBOUNCE_MS: f64 = 300.0;

/// A timer rings in the component that set it. The monitor or the card that set this one can be gone by then, and a
/// signal cannot be written from there, so it is the root's.
fn set_root_timeout(timers: &dyn Timers, delay_ms: f64, ring: impl FnOnce() + 'static) -> TimerId {
    let set = || timers.set_timeout(delay_ms, Box::new(ring));
    match Runtime::try_current() {
        Some(runtime) => runtime.in_scope(ScopeId::ROOT, set),
        None => set(),
    }
}

/// Reads the rows again after the tasks of the board change, until what comes back is dropped.
fn follow_board(page: &TerminalsPage, timers: Rc<dyn Timers>) -> Subscription {
    let waits = Rc::new(Cell::new(None::<TimerId>));
    let last = Cell::new(Some(page.board.get().tasks.clone()));
    let follows = page.board.store().subscribe({
        let (page, timers, waits) = (page.clone(), Rc::clone(&timers), Rc::clone(&waits));
        move |state, _| {
            let is_same = last.replace(Some(state.tasks.clone())).as_ref() == Some(&state.tasks);
            if is_same || waits.get().is_some() {
                return;
            }
            let (monitor, rings) = (page.monitor().clone(), Rc::clone(&waits));
            let ring = move || {
                rings.set(None);
                drop(monitor.load_snapshot());
            };
            let timer = set_root_timeout(&*timers, BOARD_REFETCH_DEBOUNCE_MS, ring);
            waits.set(Some(timer));
        }
    });
    Subscription::new(move || {
        if let Some(timer) = waits.take() {
            timers.clear_timeout(timer);
        }
        drop(follows);
    })
}

/// Whether something in front of the monitor takes Escape.
fn is_covered() -> bool {
    page::document()
        .and_then(|document| document.query_selector("[data-dismissable-layer]").ok()?)
        .is_some()
}

#[component]
pub fn MonitorPage() -> Element {
    let (page, app) = (use_terminals_page(), use_windows_app());
    let status_bar_visible = use_store(page.configs.store(), |state| {
        state.config.status_bar_visible
    });
    use_document_bubble(true, "keydown", {
        let (page, windows) = (page.clone(), app.layers.monitor.clone());
        move |event| {
            let closes = is_key(&event, "Escape")
                && !page.configs.get().settings_open
                && !is_covered()
                && windows.get().windows.is_empty();
            if closes {
                page.monitor().close();
            }
        }
    });
    use_effect_on((), {
        let (page, timers) = (page.clone(), Rc::clone(&app.timers));
        move |()| follow_board(&page, timers)
    });
    use_effect_on((), {
        let timers = Rc::clone(&app.timers);
        move |()| {
            Subscription::new(move || {
                // After everything that goes with the page has written what it had to.
                let resync = move || {
                    if let Some(project_id) = page.project_id() {
                        resync_board_after_monitor_write(&page, &project_id);
                    }
                };
                set_root_timeout(&*timers, 0.0, resync);
            })
        }
    });
    let bottom = if status_bar_visible {
        "bottom-9"
    } else {
        "bottom-0"
    };
    rsx! {
        div {
            class: "fixed {BESIDE_RAIL_CLASS} right-0 top-10 {bottom} z-[42]",
            "data-testid": "monitor-page",
            "data-dismiss-layer": "monitor",
            div { class: "h-full bg-surface flex flex-col",
                DetachableSurfaceHeader {
                    descriptor: PopOutDescriptor::Monitor {},
                    class: PAGE_HEADER_CLASS,
                    pop_out_labeled: true,
                    Icon {
                        icon: SQUARE_ACTIVITY,
                        size: 18.0,
                        class: "text-fg-muted flex-shrink-0",
                        "aria-hidden": "true",
                    }
                    h1 { class: "text-sm font-semibold text-fg", {t!("Agent Monitor")} }
                }
                LazyMonitor {}
            }
            MonitorDetailLayer { left_inset_class: BESIDE_RAIL_CLASS }
        }
    }
}
