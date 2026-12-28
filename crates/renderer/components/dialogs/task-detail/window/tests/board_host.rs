//! What a task's window over the board knows and does: `BoardTaskDetailHost.tsx`.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

#[path = "shared/mod.rs"]
mod shared;

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{Project, Swimlane, Task, TaskMoveInput};
use kangentic_ui_stores::{Shared, Subscription, rows};
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, show_store};
use kangentic_ui_task_detail::app::{TaskDetailApp, use_task_detail_app_provider};
use kangentic_ui_task_detail::{BoardTaskDetailHost, TaskDetailHost, use_task_detail_host};
use serde_json::{Value, json};
use shared::{FakeApp, Queue, asked};

type Seen = Rc<RefCell<Vec<(TaskDetailHost, Option<String>)>>>;

#[derive(Clone)]
struct Props {
    app: TaskDetailApp,
    seen: Seen,
}

fn root(props: Props) -> Element {
    use_task_detail_app_provider(|| props.app.clone());
    use_context_provider(|| props.seen.clone());
    rsx! {
        BoardTaskDetailHost { Reads {} }
    }
}

#[component]
fn Reads() -> Element {
    let host = use_task_detail_host();
    let title = host.actions.use_live_task_title("task-1");
    use_context::<Seen>().borrow_mut().push((host, title));
    rsx! {}
}

fn project(id: &str) -> Project {
    serde_json::from_value(json!({
        "id": id, "name": id, "path": format!("/work/{id}"), "github_url": null, "default_agent": "codex",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0,
        "last_opened": "2026-04-30T00:00:00Z", "created_at": "2026-04-30T00:00:00Z",
    }))
    .unwrap()
}

fn task(title: &str) -> Task {
    let cases = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "description-content");
    let mut task: Task = cases[0].argument(0);
    task.title = title.to_owned();
    task
}

struct Page {
    dom: VirtualDom,
    stage: FakeApp,
    queue: Rc<Queue>,
    seen: Seen,
    _shows: [Subscription; 2],
}

impl Page {
    fn open(project_id: Option<&str>) -> Self {
        let queue = Rc::new(Queue::default());
        let stage = FakeApp::new(queue.clone());
        let open = project_id.map(|id| Shared::new(project(id)));
        stage
            .app
            .projects
            .set(|projects| projects.current_project = open);
        let seen = Seen::default();
        let props = Props {
            app: stage.app.clone(),
            seen: seen.clone(),
        };
        let mut dom = VirtualDom::new_with_props(root, props);
        let shows = dom.in_scope(ScopeId::ROOT, || {
            [
                show_store(stage.app.board.store(), &BOARD),
                show_store(stage.app.replica.store(), &SESSIONS),
            ]
        });
        dom.rebuild_in_place();
        Self {
            dom,
            stage,
            queue,
            seen,
            _shows: shows,
        }
    }

    fn settle(&mut self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        while std::pin::pin!(self.dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            self.dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }

    fn host(&mut self) -> (TaskDetailHost, Option<String>) {
        self.settle();
        self.seen.borrow().last().cloned().unwrap()
    }
}

#[test]
fn it_shows_the_open_project() {
    let (host, title) = Page::open(None).host();
    assert_eq!(
        (host.project_id.as_str(), host.project_path.as_str()),
        ("", "")
    );
    assert_eq!((host.default_agent, title), (None, None));

    let mut page = Page::open(Some("p1"));
    let (host, _) = page.host();
    assert_eq!(
        (host.project_id.as_str(), host.project_path.as_str()),
        ("p1", "/work/p1")
    );
    assert_eq!(host.default_agent.as_deref(), Some("codex"));
    assert!(host.can_open_conversation && host.has_column_manager && !host.shortcuts_suppressed);
    assert!(
        host.config.browser_enabled,
        "a setting nobody made leaves the browser on"
    );

    page.stage
        .app
        .board
        .set(|board| board.tasks = Shared::new(vec![Shared::new(task("Fix the login"))]));
    assert_eq!(page.host().1.as_deref(), Some("Fix the login"));
}

#[test]
fn whatever_lies_over_the_window_takes_its_keys() {
    type Cover = fn(&TaskDetailApp, bool);
    let covers: [Cover; 4] = [
        |app, on| drop(app.board.set(|board| board.board_manager_open = on)),
        |app, on| {
            drop(
                app.configs
                    .store()
                    .set(|configs| configs.settings_open = on),
            )
        },
        |app, on| {
            drop(
                app.replica
                    .set(|sessions| sessions.command_bar_visible = on),
            )
        },
        |app, on| drop(app.pages.usage.set(|usage| usage.stats_open = on)),
    ];
    let mut page = Page::open(Some("p1"));
    for (index, cover) in covers.into_iter().enumerate() {
        cover(&page.stage.app, true);
        assert!(page.host().0.shortcuts_suppressed, "cover {index}");
        cover(&page.stage.app, false);
        assert!(!page.host().0.shortcuts_suppressed, "cover {index}");
    }
}

#[test]
fn what_it_does_goes_to_the_project_it_was_drawn_for() {
    let mut page = Page::open(Some("p1"));
    let (host, _) = page.host();
    let other = Some(Shared::new(project("p2")));
    page.stage
        .app
        .projects
        .set(|projects| projects.current_project = other);
    drop(host.actions.send_to_backlog("task-1"));
    page.queue.run();
    let sent = asked(&page.stage.core);
    assert_eq!(sent.last().unwrap()[2], json!({ "taskId": "task-1" }));
    assert_eq!(sent.last().unwrap()[3], json!("p1"));

    // Nobody can tell which project it was, so the core takes the open one.
    let mut page = Page::open(None);
    drop(page.host().0.actions.send_to_backlog("task-1"));
    page.queue.run();
    assert_eq!(
        asked(&page.stage.core).last().unwrap().get(3),
        None::<&Value>
    );
}

/// A task that leaves work behind when it goes back to To Do, and the columns it goes between.
fn put_work_on_board(app: &TaskDetailApp) {
    let cases = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "adjacent-swimlane");
    let lanes: Vec<Swimlane> = cases[0].argument(0);
    let mut work = task("Fix the login");
    work.swimlane_id = "executing".to_owned();
    work.worktree_path = Some("/work/tree".to_owned());
    app.board.set(|board| {
        board.swimlanes = rows(lanes).into();
        board.tasks = Shared::new(vec![Shared::new(work)]);
    });
}

#[test]
fn a_move_says_its_project_and_whether_the_board_may_ask_first() {
    let input = |lane: &str| TaskMoveInput {
        task_id: "task-1".to_owned(),
        target_swimlane_id: lane.to_owned(),
        target_position: None,
    };
    let first_of = |lane: &str, skips: bool| {
        let mut page = Page::open(Some("p1"));
        put_work_on_board(&page.stage.app);
        let (host, _) = page.host();
        let other = Some(Shared::new(project("p2")));
        page.stage
            .app
            .projects
            .set(|projects| projects.current_project = other);
        drop(host.actions.move_task(input(lane), skips));
        page.queue.run();
        asked(&page.stage.core).first().cloned().unwrap()
    };
    let moved = |lane: &str| json!(["call", "tasks.move", { "targetSwimlaneId": lane, "taskId": "task-1" }, "p1"]);
    assert_eq!(first_of("planning", false), moved("planning"));
    assert_eq!(first_of("todo", true), moved("todo"));
    assert_ne!(
        first_of("todo", false)[1],
        json!("tasks.move"),
        "it asks first"
    );
}

#[test]
fn the_window_gets_the_settings_of_the_board() {
    let mut page = Page::open(Some("p1"));
    page.host();
    page.stage.app.configs.store().set(|state| {
        let mut config = serde_json::to_value(&*state.config).unwrap();
        config["backlog"]["labelColors"] = json!({ "bug": "#ff0000" });
        config["git"]["defaultBaseBranch"] = json!("trunk");
        config["git"]["worktreesEnabled"] = json!(false);
        config["browser"] = json!({ "enabled": false });
        state.config = Shared::new(serde_json::from_value(config).unwrap());
    });
    let config = page.host().0.config;
    assert_eq!(config.label_colors["bug"], "#ff0000");
    assert_eq!(config.default_base_branch, "trunk");
    assert!(!config.worktrees_enabled && !config.browser_enabled);
}

#[test]
fn the_column_manager_opens_on_the_column() {
    let mut page = Page::open(Some("p1"));
    page.host().0.actions.open_column_manager("review");
    let board = page.stage.app.board.get();
    assert!(board.board_manager_open);
    assert_eq!(board.board_manager_initial_id.as_deref(), Some("review"));
}
