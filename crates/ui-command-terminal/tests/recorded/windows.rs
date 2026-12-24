//! The terminal of a window, and which windows there are. `fixtures/record/windows.ts` has the inputs.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_command_terminal::command_terminal_context::CommandTerminalLayerContext;
use kangentic_ui_command_terminal::command_terminal_layer::{
    close_command_terminal_window_in_slot, open_command_terminal_window_in_slot,
    reconcile_command_terminal_windows, restore_command_windows, resume_command_terminal_beside,
    resume_command_terminal_conversation, show_landed_start, spawn_additional_command_terminal,
    use_close_command_window_on_removal, use_command_bridges,
};
use kangentic_ui_command_terminal::command_terminal_page::use_command_terminal_page;
use kangentic_ui_command_terminal::window_terminal::{use_shown_terminal, use_window_terminal};
use kangentic_ui_hooks::input::{Handler, InputKind, InputPage, InputTarget};
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::Screens;
use serde_json::{Value, json};

use crate::cases;
use crate::logic::note_toasts;
use crate::scene::{Given, Play, Step, read};

/// Hears no key. The walks press the ones of the panel.
struct NoKeys;
impl InputPage for NoKeys {
    fn listen(&self, _: InputTarget, _: InputKind, _: bool, _: Handler) -> Subscription {
        Subscription::new(|| ())
    }
}

fn hooks(name: &str, values: &[Value], given: &Given) {
    let page = use_command_terminal_page();
    let scene = Rc::clone(&given.scene);
    let says = move |line: &'static str| {
        let scene = Rc::clone(&scene);
        move |()| scene.note(json!([line]))
    };
    match name {
        "window" => {
            let hide_layer = use_callback(says("hides"));
            use_context_provider(|| CommandTerminalLayerContext::without_panel(&page, hide_layer));
            let terminal = use_window_terminal(&page, &read::<String>(values, 0), &read::<String>(values, 1));
            let shown = use_shown_terminal(&page, &terminal);
            given.shows.replace(json!({
                "sessionId": shown.session_id,
                "isReady": shown.session_id.is_some() && shown.is_ready,
                "isResuming": shown.is_resuming,
                "isStopping": shown.is_stopping,
            }));
            let screens = Screens::here();
            let uses = move |action: &str, values: &[Value]| {
                let _screen = screens.enter();
                match action {
                    "changeBranch" => {
                        let branch = Some(read::<String>(values, 0)).filter(|branch| !branch.is_empty());
                        let base = || page.configs.get().config.git.default_base_branch.clone();
                        terminal.change_branch(branch.unwrap_or_else(base));
                    }
                    "terminate" => terminal.terminate(),
                    action => panic!("no {action}"),
                }
            };
            given.uses.replace(Some(Rc::new(uses)));
        }
        "removal" => use_close_command_window_on_removal(&page),
        "bridges" => {
            let onhide = use_callback(says("hides"));
            let onready = use_callback(says("ready"));
            let onemptied = use_callback(says("emptied"));
            use_context_provider(|| Shortcuts {
                config: page.configs.store().clone(),
                rebind: Rc::default(),
                page: Rc::new(NoKeys),
                is_mac: false,
            });
            use_command_bridges(&page, onhide, onready, onemptied);
        }
        name => panic!("no hook {name}"),
    }
}

fn play_windows(fixture: &str) {
    for case in cases(fixture) {
        let play = Play::new(case.argument(0), hooks);
        let _toasts = note_toasts(&play);
        let page = &play.page;
        let windows = &page.windows.layers.command;
        let mut left = play.play(&case.argument::<Vec<Step>>(1), |name, values| {
            assert_eq!(name, "call");
            let text = |index| read::<String>(values, index);
            match text(0).as_str() {
                "open" => drop(open_command_terminal_window_in_slot(page, &text(1))),
                "spawn" => spawn_additional_command_terminal(page),
                "resume" => resume_command_terminal_conversation(page, &text(1)),
                "beside" => resume_command_terminal_beside(page, &text(1)),
                "reconcile" => reconcile_command_terminal_windows(page, read(values, 1)),
                "restore" => restore_command_windows(page),
                "landed" => show_landed_start(page, &text(1), &text(2)),
                "close" => close_command_terminal_window_in_slot(page, &text(1)),
                "focus" => windows.focus_window(&text(1)),
                "expand" => windows.set_expanded_window(read::<Option<String>>(values, 1).as_deref()),
                "askResume" => drop(
                    page.sessions
                        .set(|state| state.request_command_terminal_resume("p", &text(1), &text(2))),
                ),
                "askPrompt" => drop(
                    page.sessions
                        .set(|state| state.request_command_terminal_prompt("p", &text(1), &text(2))),
                ),
                name => panic!("no function {name}"),
            }
        });
        for lines in &mut left {
            lines.retain(|line| line[1] != "browser.getCommandTerminalState");
        }
        case.assert_returns(&left);
    }
}

#[test]
fn the_terminal_of_a_window() {
    play_windows("window-terminal");
}

#[test]
fn a_prompt_in_a_new_window() {
    play_windows("window-prompt");
}

#[test]
fn a_terminal_that_another_one_replaces() {
    play_windows("window-changes");
}

#[test]
fn the_windows_of_the_panel() {
    play_windows("layer-windows");
}

#[test]
fn what_the_panel_does_while_it_shows() {
    play_windows("layer-bridges");
}
