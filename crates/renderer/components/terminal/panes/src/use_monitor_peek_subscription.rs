//! Asks for the last lines of the terminals whose cards show them, for as long as the monitor is on the page. The main
//! process reads no other terminal for it, and none at all without a monitor.

use kangentic_artifact_viewer::bridge::messages::monitor::{OnPeek, SetPeekSubscribed};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_window_manager::use_windows_app;

use crate::terminals_page::use_terminals_page;

/// `wanted` are the ids of the sessions, sorted by the caller, so the same ones are never asked for twice.
pub fn use_monitor_peek_subscription(wanted: Vec<String>) {
    let (page, app) = (use_terminals_page(), use_windows_app());
    // It hears before it asks: the first lines come right after the question, and an idle session sends no others.
    use_effect_on((), {
        let page = page.clone();
        move |()| {
            let monitor = page.monitor().clone();
            let heard = app.hear(move |push: OnPeek| {
                monitor.set(|state| state.apply_peeks(&push.peeks));
            });
            Subscription::new(move || {
                drop(heard);
                drop(page.ask(SetPeekSubscribed {
                    subscribed: false,
                    session_ids: None,
                }));
            })
        }
    });
    use_effect_on(wanted, move |wanted| {
        drop(page.ask(SetPeekSubscribed {
            subscribed: true,
            session_ids: Some(wanted.clone()),
        }));
    });
}
