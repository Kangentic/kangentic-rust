//! The root of the main window. It loads what every screen reads, and hears everything the main process tells the
//! window that no single screen owns.
//!
//! What it hears stands in one module for each subject. A handler there takes the [`MainWindow`] and the message.

pub mod account_toasts;
pub mod auto_focus;
mod automations;
pub mod conversation_expired;
pub mod conversation_expired_toast;
pub mod crash_notice;
pub mod gpu_notice;
pub mod idle_toast;
mod launch;
mod notices;
mod notifier;
mod projects;
mod sessions;
mod spawn_stall;
pub mod stop_script_toast;
mod tasks;
mod toasts;
mod workflows;

use std::rc::Rc;

use crate::hooks::use_agent_driven_invalidation::follow_agent_pushes;
use dioxus::prelude::*;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::board::BoardField;
use kangentic_ui_stores_board::screen::use_effect_after_children;

use crate::hooks::use_project_switch_effect::use_project_switch_effect;
use crate::hooks::use_update_toasts::use_update_toasts;
use crate::main_window::MainWindow;
use notifier::Notifier;

/// Reads how each task's window was laid out, when the board changes. Not when the root starts: a board that is
/// still there from before a live update holds older layouts than the ones on screen.
fn follow_task_layouts(app: &MainWindow) -> Subscription {
    let sessions = app.stores.sessions.clone();
    let board = app.stores.board.store();
    board.subscribe(move |state, _: &[BoardField]| {
        sessions.hydrate_detail_view_state_for_tasks(&state.tasks);
    })
}

/// Hears what the main process tells the window, until what comes back is dropped.
fn follow_pushes(app: &MainWindow) -> Vec<Subscription> {
    let notifier = Rc::new(Notifier::new(app));
    [
        sessions::follow_rows(app),
        vec![spawn_stall::watch(app, &notifier)],
        sessions::follow_agents(app),
        notices::follow_notifications(app),
        projects::follow(app),
        tasks::follow(app, &notifier),
        notices::follow(app),
        automations::follow(app),
        workflows::follow(app, &notifier),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// `App`. Its context holds the [`MainWindow`] and a [`crate::Frame`].
#[component]
pub fn App() -> Element {
    let app = use_context::<MainWindow>();

    use_update_toasts();
    // However the window closes, it unloads before the pages inside it end, so nothing reacts to those.
    let main = app.clone();
    use_effect_after_children((), move |&()| {
        let closing = Rc::clone(&main.windows.closing);
        main.page.on_before_unload(Box::new(move || closing.mark()))
    });
    let main = app.clone();
    use_effect_after_children((), move |&()| launch::launch(&main));
    let main = app.clone();
    use_effect_after_children((), move |&()| follow_task_layouts(&main));
    use_project_switch_effect(&app);
    let main = app.clone();
    use_effect_after_children((), move |&()| follow_agent_pushes(main.agent_pushes()));
    let main = app.clone();
    use_effect_after_children((), move |&()| follow_pushes(&main));

    let outside = &app.outside;
    rsx! {
        {outside.app_layout()}
        {outside.activity_debug_overlay()}
        // The app gives nothing for these two in a build for users.
        {outside.devtools_bootstrap()}
        if app.is_ephemeral_preview {
            {outside.test_harness()}
        }
    }
}
