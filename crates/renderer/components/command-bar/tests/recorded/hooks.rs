//! The hooks behind the rail and a terminal's header. `fixtures/record/hooks.ts` has the inputs.

use std::rc::Rc;

use kangentic_shared_types::CommandTerminalHistoryEntry;
use kangentic_ui_command_bar::history::use_command_terminal_history::use_command_terminal_history;
use kangentic_ui_command_bar::history::use_earlier_search::use_earlier_search;
use kangentic_ui_command_bar::window::use_command_terminal_rename::use_command_terminal_rename;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::Screens;
use serde_json::{Value, json};

use crate::cases;
use crate::logic::note_toasts;
use crate::scene::{Given, Play, Step, read};

fn hooks(name: &str, values: &[Value], given: &Given) {
    let screens = Screens::here();
    let first = read::<Option<String>>(values, 0);
    let shows = match name {
        "history" => {
            let history = use_command_terminal_history(first.as_deref());
            given
                .uses
                .replace(Some(Rc::new(move |action: &str, values: &[Value]| {
                    assert_eq!(action, "hide");
                    let _screen = screens.enter();
                    history.hide.call(read(values, 0));
                })));
            json!({ "entries": *history.entries })
        }
        "search" => {
            let entries: Vec<CommandTerminalHistoryEntry> = read(values, 1);
            let entries = Shared::new(entries.into_iter().map(Shared::new).collect());
            json!(use_earlier_search(
                first.as_deref(),
                &entries,
                &read::<String>(values, 2)
            ))
        }
        "rename" => {
            let rename = use_command_terminal_rename(first.as_deref(), &read::<String>(values, 1));
            let shows = json!({
                "label": rename.label,
                "displayName": rename.display_name,
                "editing": rename.editing,
                "disabledReason": rename.disabled_reason,
            });
            given
                .uses
                .replace(Some(Rc::new(move |action: &str, values: &[Value]| {
                    let _screen = screens.enter();
                    match action {
                        "startEditing" => rename.start_editing.call(()),
                        "commit" => rename.commit.call((read(values, 0), read(values, 1))),
                        "cancel" => rename.cancel.call(()),
                        action => panic!("no {action}"),
                    }
                })));
            shows
        }
        name => panic!("no hook {name}"),
    };
    given.shows.replace(shows);
}

fn play_hooks(fixture: &str) {
    for case in cases(fixture) {
        let play = Play::new(case.argument(0), hooks);
        let _toasts = note_toasts(&play);
        let left = play.play(&case.argument::<Vec<Step>>(1), |name, _| {
            panic!("no step {name}")
        });
        case.assert_returns(&left);
    }
}

#[test]
fn the_ended_conversations_of_a_project() {
    play_hooks("earlier-conversations");
}

/// With a question that never gets an answer, the search waits as the original always does.
#[test]
fn the_search_in_ended_conversations() {
    for case in cases("earlier-search") {
        let play = Play::new(case.argument(0), hooks);
        play.mount_unanswered("search", &[json!("p"), json!([]), json!("?")]);
        let mut steps = case.argument::<Vec<Step>>(1);
        assert_eq!(steps[0][0], "mount");
        steps[0][0] = json!("update");
        let mut left = play.play(&steps, |name, _| panic!("no step {name}"));
        left[0].retain(|line| line[0] != "gives search");
        case.assert_returns(&left);
    }
}

/// The original asks 200 ms after the last key.
#[test]
fn the_first_key_searches_the_ended_conversations_at_once() {
    let typed = |query: &str| {
        vec![
            json!("update"),
            json!("search"),
            json!("p"),
            json!([]),
            json!(query),
        ]
    };
    let method = "sessions.searchCommandTerminalHistory";
    let nothing = json!({ "hits": [], "indexingOff": false });
    let answer = vec![json!("answer"), json!(method), nothing];
    let mut mount = typed("");
    mount[0] = json!("mount");
    let steps = [mount, typed("l"), typed("lo"), typed("loo"), answer];
    let play = Play::new(json!({ "project": "p", "sessions": [] }), hooks);
    let left = play.play(&steps, |name, _| panic!("no step {name}"));
    let asked = |step: usize| {
        let lines = left[1 + 2 * step].iter().chain(&left[2 + 2 * step]);
        let calls = lines.filter(|line| line[0] == "call");
        calls.map(|line| line[3].clone()).collect::<Vec<_>>()
    };
    let asked: Vec<_> = (0..steps.len()).map(asked).collect();
    // What was typed in between is never asked.
    assert_eq!(
        asked,
        [vec![], vec![json!("l")], vec![], vec![], vec![json!("loo")]]
    );
}

#[test]
fn a_new_name_for_a_terminal() {
    play_hooks("terminal-rename");
}
