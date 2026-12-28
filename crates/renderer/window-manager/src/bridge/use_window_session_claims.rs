//! Keeps the list of sessions whose terminal is in a window, for every layer of this page together.
//!
//! The bottom panel leaves those sessions alone, and two terminals for one session would each give it a size of
//! their own. Each window claims its session when it opens. This puts right what that missed.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores_board::sessions::{SessionField, find_session_for_task};
use kangentic_ui_stores_board::{Shared, Subscription};

use crate::app::WindowsApp;
use crate::store::types::WindowContentKind;

fn reconcile(app: &WindowsApp) {
    let sessions = app.sessions.get();
    let mut owned: Vec<String> = Vec::new();
    // A layer that is not on the page has no terminals, whatever its windows are.
    for layer in app
        .layers
        .all()
        .into_iter()
        .filter(|layer| app.layers.mounts.is_mounted(layer))
    {
        for window in layer.get().live_windows() {
            if window.kind != WindowContentKind::TaskDetail {
                continue;
            }
            // By its task: the session it was opened with can be another one by now.
            let session =
                find_session_for_task(&sessions.sessions, layer.task_id_of(&window.anchor));
            if let Some(session) = session
                && !owned.contains(&session.id)
            {
                owned.push(session.id.clone());
            }
        }
    }
    let known = &sessions.dialog_session_ids;
    let is_in_step = owned.len() == known.len() && owned.iter().all(|id| known.contains(id));
    if !is_in_step {
        app.sessions
            .set(|state| state.dialog_session_ids = Shared::new(owned));
    }
}

/// Which tasks each layer on the page shows, and which of them are hidden. Nothing else of a window matters here,
/// and a drag changes its place many times a second.
fn window_set(app: &WindowsApp) -> Vec<(&'static str, Vec<(String, bool)>)> {
    let layers = app.layers.all().into_iter();
    layers
        .filter(|layer| app.layers.mounts.is_mounted(layer))
        .map(|layer| {
            let state = layer.get();
            let tasks = state
                .windows
                .values()
                .filter(|window| window.kind == WindowContentKind::TaskDetail);
            let shown = tasks
                .map(|window| (window.anchor.clone(), window.is_dormant()))
                .collect();
            (layer.options().id_prefix, shown)
        })
        .collect()
}

/// Puts the list right now and after each change, until what comes back is dropped.
pub fn start_window_session_claims(app: &WindowsApp) -> Subscription {
    let last = Rc::new(RefCell::new(window_set(app)));
    reconcile(app);
    let mut follows: Vec<Subscription> = app
        .layers
        .all()
        .into_iter()
        .map(|layer| {
            let (app, last) = (app.clone(), Rc::clone(&last));
            layer.store().subscribe(move |_, _| {
                let now = window_set(&app);
                if *last.borrow() != now {
                    last.replace(now);
                    reconcile(&app);
                }
            })
        })
        .collect();
    let of_sessions = app.clone();
    follows.push(app.sessions.subscribe(move |_, fields| {
        if fields.contains(&SessionField::Sessions)
            || fields.contains(&SessionField::DialogSessionIds)
        {
            reconcile(&of_sessions);
        }
    }));
    let of_mounts = app.clone();
    follows.push(app.layers.mounts.subscribe(move || {
        last.replace(window_set(&of_mounts));
        reconcile(&of_mounts);
    }));
    Subscription::new(move || drop(follows))
}

pub fn use_window_session_claims(app: &WindowsApp) {
    let app = app.clone();
    use_effect_with((), move |()| Some(start_window_session_claims(&app)));
}
