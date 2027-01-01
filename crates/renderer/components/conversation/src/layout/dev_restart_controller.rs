//! Asks before a development build restarts while an agent works: `DevRestartController.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Session;
use kangentic_ui_common::dialogs::confirm_dialog::ConfirmDialog;
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ROTATE_CW;
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_board::dev_restart::count_working_agents;

use crate::app::{RestartRequests, use_layout_app};

fn working_agents(state: &SessionState) -> usize {
    let sessions: Vec<Session> = state
        .sessions
        .iter()
        .map(|session| (**session).clone())
        .collect();
    count_working_agents(&sessions, |id| state.session_activity.get(id).copied())
}

/// `restart` is that of the app's [`DevBuild`](crate::app::DevBuild).
#[component]
pub fn DevRestartController() -> Element {
    let app = use_layout_app();
    let Some(restart) = app.dev.as_ref().map(|dev| Rc::clone(&dev.restart)) else {
        return VNode::empty();
    };
    rsx! {
        Controller { restart: Restart(restart) }
    }
}

#[derive(Clone)]
struct Restart(Rc<dyn RestartRequests>);

impl PartialEq for Restart {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Controller(restart: Restart) -> Element {
    let app = use_layout_app();
    let screens = use_hook(Screens::here);
    let mut working_agent_count = use_signal(|| None::<usize>);
    let restart_now = {
        let (restart, screens) = (restart.0.clone(), screens.clone());
        use_callback(move |()| screens.spawn(restart.perform()))
    };
    let start_restart = use_callback(move |()| {
        if working_agent_count.peek().is_some() {
            return;
        }
        let working = working_agents(&app.sessions.get());
        if working > 0 {
            working_agent_count.set(Some(working));
        } else {
            restart_now(());
        }
    });
    // A toast and a key call it from outside the screens.
    let request = move || {
        let _screens = screens.enter();
        start_restart(());
    };
    use_effect_on((), {
        let request = request.clone();
        move |()| restart.0.set_requester(Box::new(request))
    });
    let options = KeybindingOptions {
        capture: true,
        ..KeybindingOptions::default()
    };
    use_keybinding("app.restart", move |_| request(), options);
    let Some(count) = working_agent_count() else {
        return VNode::empty();
    };
    let message = t!(
        "{workingAgentCount, plural, one {# agent is working. It pauses for the restart and resumes after, but its current turn stops.} other {# agents are working. They pause for the restart and resume after, but their current turns stop.}}",
        workingAgentCount = count
    );
    rsx! {
        ConfirmDialog {
            title: t!("Restart Kangentic?"),
            // An element, as in the original, so it gets no paragraph of its own.
            message: rsx! { {message} },
            confirm_label: t!("Restart", context: "Action"),
            icon: rsx! {
                Icon { icon: ROTATE_CW, size: 16.0, class: "text-accent-fg" }
            },
            test_id: "dev-restart-confirm",
            onconfirm: move |_| {
                working_agent_count.set(None);
                restart_now(());
            },
            oncancel: move |()| working_agent_count.set(None),
        }
    }
}
