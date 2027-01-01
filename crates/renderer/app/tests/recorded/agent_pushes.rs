//! The lists an agent's changes load again, and when.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_ui_app::hooks::use_agent_driven_invalidation::{
    AgentChange, AgentPush, AgentPushPage, AgentPushWindow, follow_agent_pushes,
    use_agent_driven_invalidation,
};
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::project_cache::ProjectCache;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_utils_board::page::Spawn;
use serde_json::{Value, json};

use crate::auto_names::warm_projects;
use crate::check;
use crate::drawing::draw_twice;
use crate::play::{FakeWindow, maybe_text, play};
use crate::updates::updates_of;

type HearsPush = Rc<dyn Fn(AgentPush)>;

/// The window an agent's changes come to.
struct PushWindow {
    window: Rc<FakeWindow>,
    hears: Rc<RefCell<Option<HearsPush>>>,
}

impl Spawn for PushWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }
}

impl HooksWindow for PushWindow {
    fn current_project_id(&self) -> Option<String> {
        self.window.current_project_id()
    }
    fn add_toast(&self, toast: NewToast) {
        self.window.add_toast(toast);
    }
    fn open_task(&self, project_id: &str, task_id: &str) {
        self.window.open_task(project_id, task_id);
    }
    fn local_time(&self) -> kangentic_ui_hooks::format::datetime::LocalTime {
        self.window.local_time()
    }
}

impl AgentPushWindow for PushWindow {
    fn on_agent_push(&self, hear: Rc<dyn Fn(AgentPush)>) -> Subscription {
        self.hears.replace(Some(hear));
        let hears = Rc::clone(&self.hears);
        Subscription::new(move || drop(hears.take()))
    }
    fn load_board(&self) {
        self.window.note(json!(["board"]));
    }
    fn load_backlog(&self) {
        self.window.note(json!(["backlog"]));
    }
    fn load_config(&self) {
        self.window.note(json!(["config"]));
    }
}

/// A message by the method that hears it, with its arguments in the order of the original.
fn agent_push(values: &[Value]) -> AgentPush {
    let text = |place: usize| maybe_text(&values[place]).unwrap();
    let (change, project_at) = match values[0].as_str().unwrap() {
        "tasks.onCreatedByAgent" => {
            let (task_id, title, column_name) = (text(1), text(2), text(3));
            let created = AgentChange::TaskCreated {
                task_id,
                title,
                column_name,
            };
            (created, 4)
        }
        "tasks.onUpdatedByAgent" => {
            let (task_id, title) = (text(1), text(2));
            (AgentChange::TaskUpdated { task_id, title }, 3)
        }
        "tasks.onDeletedByAgent" => (AgentChange::TaskDeleted { title: text(2) }, 3),
        "tasks.onSessionResync" => (AgentChange::SessionResync, 1),
        "tasks.onPrLinkChanged" => (AgentChange::PrLinkChanged, 1),
        "tasks.onMovedByMobile" => (AgentChange::MovedByMobile, 1),
        "tasks.onMovedByAutomation" => (AgentChange::MovedByAutomation, 1),
        "tasks.onChangedInOtherWindow" => (AgentChange::ChangedInOtherWindow, 1),
        "swimlanes.onUpdatedByAgent" => (AgentChange::ColumnChanged { name: text(2) }, 3),
        "backlog.onChangedByAgent" => (AgentChange::BacklogChanged, 1),
        "backlog.onLabelColorsChanged" => (AgentChange::LabelColorsChanged, 1),
        other => unreachable!("no message {other}"),
    };
    AgentPush {
        change,
        project_id: values.get(project_at).and_then(maybe_text),
    }
}

/// Right after another change, the lists wait as they always do in the original.
#[test]
fn an_agents_changes_load_the_board_again() {
    check("agent-pushes", |case| {
        let window = Rc::new(FakeWindow::default());
        window.project.replace(case.argument(0));
        let hears = Rc::default();
        let projects: ProjectCache = warm_projects(&["a", "b", "c"]);
        let updates: SessionUpdates = updates_of(&window);
        let mounted = RefCell::new(Some(follow_agent_pushes(AgentPushPage {
            window: Rc::new(PushWindow {
                window: Rc::clone(&window),
                hears: Rc::clone(&hears),
            }),
            timers: Rc::clone(&window) as _,
            updates: updates.clone(),
            projects: projects.clone(),
        })));
        let before = AgentPush {
            change: AgentChange::ChangedInOtherWindow,
            project_id: None,
        };
        let hear = hears.borrow().clone();
        hear.unwrap()(before);
        assert_eq!(window.take_lines(), [json!(["board"]), json!(["backlog"])]);
        let steps: Vec<Vec<Value>> = case.argument(1);
        play(&window, &steps, |name, values| match name {
            "push" => {
                let hear = hears.borrow().clone();
                if let Some(hear) = hear {
                    hear(agent_push(values));
                }
            }
            "click" => window.click_toast(),
            "project" => drop(window.project.replace(maybe_text(&values[0]))),
            "begin" => updates.begin_board_drag(),
            "end" => updates.end_board_drag(),
            "stale" => {
                let is_stale = |id: &&str| !projects.is_warm(id);
                let stale: Vec<_> = ["a", "b", "c"].into_iter().filter(is_stale).collect();
                window.note(json!(["out of date", stale]));
            }
            "unmount" => drop(mounted.take()),
            other => panic!("no step {other}"),
        })
    });
}

#[test]
fn a_burst_of_changes_loads_at_once_and_when_it_is_over() {
    let window = Rc::new(FakeWindow::default());
    window.project.replace(Some("a".into()));
    let hears = Rc::default();
    let _following = follow_agent_pushes(AgentPushPage {
        window: Rc::new(PushWindow {
            window: Rc::clone(&window),
            hears: Rc::clone(&hears),
        }),
        timers: Rc::clone(&window) as _,
        updates: updates_of(&window),
        projects: warm_projects(&["a"]),
    });
    let mut steps: Vec<Vec<Value>> = vec![vec![json!("push")]; 50];
    steps.extend([249, 1, 1000].map(|time| vec![json!("wait"), json!(time)]));
    steps.push(vec![json!("push")]);
    let lines = play(&window, &steps, |_, _| {
        let hear: HearsPush = hears.borrow().clone().unwrap();
        hear(AgentPush {
            change: AgentChange::MovedByAutomation,
            project_id: Some("a".into()),
        });
    });
    let loads: Vec<usize> = lines.iter().map(Vec::len).collect();
    let mut expected = [vec![1], vec![0; 49]].concat();
    expected.extend([0, 1, 0, 1]);
    assert_eq!(loads, expected);
}

#[test]
fn the_hook_that_hears_agents_is_drawn() {
    let window = Rc::new(FakeWindow::default());
    let pushes = AgentPushPage {
        window: Rc::new(PushWindow {
            window: Rc::clone(&window),
            hears: Rc::default(),
        }),
        timers: Rc::clone(&window) as _,
        updates: updates_of(&window),
        projects: ProjectCache::default(),
    };
    draw_twice(
        |dom| dom.with_root_context(pushes),
        use_agent_driven_invalidation,
    );
}
