//! What a change the monitor made does to the board under it: the cases of
//! `tests/unit/resync-board-after-monitor-write.test.ts`. Dropping what is kept of another project shows nothing on a
//! page, so no walk can tell.

#![expect(
    clippy::expect_used,
    reason = "a page that is not there fails its test"
)]

#[path = "../examples/pages/app.rs"]
#[expect(dead_code, reason = "the walks use the rest of it")]
mod app;

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::AppConfig;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::project_cache::{BoardSnapshot, ProjectSnapshot};
use kangentic_ui_terminal::resync_board_after_monitor_write::resync_board_after_monitor_write;
use kangentic_ui_terminal::terminals_page::TerminalsPage;
use serde_json::{Value, json};

use app::use_terminals_app;

const OPEN: &str = "proj-open";
const OTHER: &str = "proj-other";

#[derive(Clone, Default)]
struct Made(Rc<RefCell<Option<TerminalsPage>>>);

impl PartialEq for Made {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Both projects are kept as they were, and then the monitor changed a task of each named one.
#[component]
fn Changes(data: Value, changed: Vec<&'static str>, during_drag: bool, made: Made) -> Element {
    let main = use_hook(|| {
        let main = Rc::<app::board::main_process::MainProcess>::default();
        // Nothing it is asked gets an answer.
        main.answers.replace(Some(Default::default()));
        main
    });
    let page = use_terminals_app(&data, None, &main);
    use_hook(|| {
        for project in [OPEN, OTHER] {
            let cache = page.configs.project_cache();
            let snapshot = ProjectSnapshot {
                board: BoardSnapshot::default(),
                backlog: Shared::default(),
                config: Shared::new(AppConfig::default()),
                detail_task_id: None,
            };
            cache.save(project, snapshot);
            cache.mark_seen(project);
        }
        if during_drag {
            page.session_updates.begin_board_drag();
        }
        for project in &changed {
            resync_board_after_monitor_write(&page, project);
        }
        made.0.replace(Some(page.clone()));
    });
    rsx! {}
}

#[derive(Debug, PartialEq)]
struct After {
    board_loads: bool,
    backlog_loads: bool,
    /// The projects that would still show at once what was kept of them.
    kept: Vec<&'static str>,
}

fn after(open: Option<&str>, is_pop_out: bool, changed: &[&'static str]) -> After {
    let (drawn, page) = drawn(open, is_pop_out, changed, false);
    drawn.in_runtime(|| state_of(&page))
}

fn drawn(
    open: Option<&str>,
    is_pop_out: bool,
    changed: &[&'static str],
    during_drag: bool,
) -> (VirtualDom, TerminalsPage) {
    let project = |id: &str| {
        json!({
            "id": id, "name": id, "path": format!("C:/dev/{id}"), "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "group_id": null, "position": 0, "remote": null,
            "last_opened": "2026-01-02T12:00:00.000Z", "created_at": "2026-01-01T12:00:00.000Z",
        })
    };
    let data = json!({
        "projects": { "projects": [project(OPEN), project(OTHER)], "currentProject": open.map(project) },
        "isPopOutWindow": is_pop_out,
    });
    let made = Made::default();
    let props = ChangesProps {
        data,
        changed: changed.to_vec(),
        during_drag,
        made: made.clone(),
    };
    let mut drawn = VirtualDom::new_with_props(Changes, props);
    drawn.rebuild_in_place();
    let page = made.0.take().expect("the page");
    (drawn, page)
}

fn state_of(page: &TerminalsPage) -> After {
    let cache = page.configs.project_cache();
    let (board, backlog) = (page.board.get(), page.backlog.get());
    After {
        board_loads: board.loading || board.hydrated,
        backlog_loads: backlog.loading || backlog.hydrated,
        kept: [OPEN, OTHER]
            .into_iter()
            .filter(|project| cache.is_warm(project))
            .collect(),
    }
}

#[test]
fn a_change_in_the_open_project_loads_its_board_and_its_backlog() {
    let expected = After {
        board_loads: true,
        backlog_loads: true,
        kept: vec![OPEN, OTHER],
    };
    assert_eq!(after(Some(OPEN), false, &[OPEN]), expected);
}

#[test]
fn a_change_in_another_project_drops_what_is_kept_of_it_and_leaves_the_open_board_alone() {
    let expected = After {
        board_loads: false,
        backlog_loads: false,
        kept: vec![OPEN],
    };
    assert_eq!(after(Some(OPEN), false, &[OTHER]), expected);
}

#[test]
fn every_project_is_another_one_while_none_is_open() {
    let expected = After {
        board_loads: false,
        backlog_loads: false,
        kept: vec![OTHER],
    };
    assert_eq!(after(None, false, &[OPEN]), expected);
}

#[test]
fn a_window_of_the_monitors_own_leaves_both_to_the_main_process() {
    let expected = After {
        board_loads: false,
        backlog_loads: false,
        kept: vec![OPEN, OTHER],
    };
    assert_eq!(after(Some(OPEN), true, &[OPEN, OTHER]), expected);
}

/// The original's comment says so, and its test has no case for it.
#[test]
fn a_change_while_a_card_is_dragged_loads_both_once_the_drag_ends() {
    let (drawn, page) = drawn(Some(OPEN), false, &[OPEN], true);
    let state = |loads| After {
        board_loads: loads,
        backlog_loads: loads,
        kept: vec![OPEN, OTHER],
    };
    drawn.in_runtime(|| {
        assert_eq!(state_of(&page), state(false));
        page.session_updates.end_board_drag();
        assert_eq!(state_of(&page), state(true));
    });
}
