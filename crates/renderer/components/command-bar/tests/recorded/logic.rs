//! What needs no page. `fixtures/record/logic.ts` has the inputs.

use std::rc::Rc;

use futures_util::FutureExt;
use kangentic_shared_types::{
    BoardConfigGetShortcutsResultItem, CommandTerminalHistoryEntry, Session,
};
use kangentic_ui_command_bar::command_terminal_browser::{
    drop_browser_of_failed_start, hydrate_command_terminal_browser,
    is_command_terminal_panel_detached, show_command_terminal_browser,
    toggle_command_terminal_browser, toggle_command_terminal_changes,
    toggle_command_terminal_shell, use_command_terminal_browser_alive,
    use_command_terminal_browser_bridge, use_command_terminal_browser_crash,
};
use kangentic_ui_command_bar::command_terminal_shortcuts::{
    run_command_terminal_shortcut, runnable_shortcuts,
};
use kangentic_ui_command_bar::history::earlier_search::match_earlier_entries;
use kangentic_ui_command_bar::layer::command_terminal_grid_fit::{
    COMMAND_TERMINAL_FLOOR, command_terminal_area_min_width, command_terminal_grid_minimum,
};
use kangentic_ui_command_bar::layer::command_window_reconcile::plan_command_window_reconciliation;
use kangentic_ui_command_bar::panel::reopen_panel::{
    clear_panel_enter_skip, is_panel_enter_skipped, reopen_command_terminal_panel_after_restart,
};
use kangentic_ui_command_bar::window::stop_command_terminal::kill_command_terminal_in_slot;
use kangentic_ui_stores::toasts::Toast;
use kangentic_ui_stores_board::{Running, Shared, Subscription};
use serde_json::{Value, json};

use crate::cases;
use crate::scene::{Given, Play, Step, read};
use crate::shared::Outside;
use crate::shared::world::Pair;

#[test]
fn which_windows_stand() {
    for case in cases("window-reconciliation") {
        let pairs = case.argument::<Vec<Pair>>(1).into_iter().map(Pair::keyed);
        let max_windows = case.raw_argument(3).map_or(4, |_| case.argument(3));
        case.assert_returns(&plan_command_window_reconciliation(
            &case.argument::<Vec<_>>(0),
            &pairs.collect(),
            &case.argument::<Vec<Session>>(2),
            "p",
            max_windows,
        ));
    }
}

#[test]
fn the_least_room_for_the_terminals() {
    for case in cases("grid-fit") {
        let least = command_terminal_grid_minimum(
            case.argument(0),
            case.argument(1),
            COMMAND_TERMINAL_FLOOR,
        );
        // A whole number has no `.0` in JavaScript.
        #[expect(clippy::cast_possible_truncation, reason = "whole pixels")]
        let (width, height) = (least.width as i64, least.height as i64);
        let min_width = command_terminal_area_min_width(least.width, case.argument(2));
        case.assert_returns(&json!([{ "width": width, "height": height }, min_width]));
    }
}

#[test]
fn what_a_search_finds() {
    for case in cases("earlier-matches") {
        let entries: Vec<Shared<CommandTerminalHistoryEntry>> = case
            .argument::<Vec<CommandTerminalHistoryEntry>>(0)
            .into_iter()
            .map(Shared::new)
            .collect();
        case.assert_returns(&match_earlier_entries(
            &entries,
            &case.argument::<String>(1),
        ));
    }
}

#[test]
fn shortcuts_that_have_something_to_run() {
    for case in cases("runnable-shortcuts") {
        let shortcuts: Vec<BoardConfigGetShortcutsResultItem> = case.argument(0);
        case.assert_returns(&runnable_shortcuts(&shortcuts));
    }
}

fn hooks(name: &str, values: &[Value], given: &Given) {
    let (first, second) = (
        read::<Option<String>>(values, 0),
        read::<Option<String>>(values, 1),
    );
    let slot = second.unwrap_or_default();
    let shows = match name {
        "bridge" => {
            use_command_terminal_browser_bridge(first.as_deref());
            Value::Null
        }
        "alive" => json!(use_command_terminal_browser_alive(first.as_deref(), &slot)),
        "crash" => json!(use_command_terminal_browser_crash(first.as_deref(), &slot)),
        name => panic!("no hook {name}"),
    };
    given.shows.replace(shows);
}

/// Writes each new toast down.
pub fn note_toasts(play: &Play) -> Subscription {
    let scene = Rc::clone(&play.scene);
    let is_new = move |toast: &Toast| {
        let variant = json!(toast.variant);
        scene.note(json!([
            "toast",
            variant,
            toast.title,
            toast.message,
            toast.reported
        ]));
    };
    let shown = std::cell::Cell::new(0);
    play.page.toasts.store().subscribe(move |state, _| {
        for toast in state.toasts.iter().skip(shown.replace(state.toasts.len())) {
            is_new(toast);
        }
    })
}

fn play_logic(fixture: &str) {
    for case in cases(fixture) {
        let play = Play::new(case.argument(0), hooks);
        let _toasts = note_toasts(&play);
        let page = &play.page;
        let over = |name: &str, work: Running<()>| {
            let (scene, line) = (Rc::clone(&play.scene), json!(["over", name]));
            play.scene
                .spawn(work.map(move |()| scene.note(line)).boxed_local());
        };
        let left = play.play(&case.argument::<Vec<Step>>(1), |name, values| match name {
            "call" => {
                let text = |index| read::<String>(values, index);
                let maybe = |index| read::<Option<String>>(values, index);
                match text(0).as_str() {
                    "browser" => toggle_command_terminal_browser(page, &text(1), &text(2)),
                    "changes" => toggle_command_terminal_changes(page, &text(1), &text(2)),
                    "shell" => toggle_command_terminal_shell(page, &text(1), &text(2)),
                    "show" => show_command_terminal_browser(page, &text(1), &text(2)),
                    "failed" => drop_browser_of_failed_start(page, &text(1), &text(2)),
                    "hydrate" => over(
                        "hydrate",
                        hydrate_command_terminal_browser(page, &text(1), &text(2)),
                    ),
                    "stop" => over("stop", kill_command_terminal_in_slot(page, &text(1))),
                    "reopen" => over(
                        "reopen",
                        reopen_command_terminal_panel_after_restart(page, &text(1)),
                    ),
                    "shortcut" => run_command_terminal_shortcut(
                        page,
                        &text(1),
                        maybe(2).as_deref(),
                        maybe(3).as_deref(),
                    ),
                    name => panic!("no function {name}"),
                }
            }
            "detached" => {
                let is_detached =
                    is_command_terminal_panel_detached(page, &read::<String>(values, 0));
                play.scene.note(json!(["detached", is_detached]));
            }
            "skipped" => play
                .scene
                .note(json!(["skipped", is_panel_enter_skipped(page)])),
            "clear" => clear_panel_enter_skip(page),
            name => panic!("no step {name}"),
        });
        case.assert_returns(&left);
    }
}

#[test]
fn the_panes_beside_a_terminal() {
    play_logic("terminal-panes");
}

#[test]
fn stopping_a_terminal_and_running_a_shortcut() {
    play_logic("terminal-stop");
}

#[test]
fn opening_the_panel_after_a_restart() {
    play_logic("panel-reopening");
}
