//! The cases of `tests/unit/project-cache.test.ts` and `tests/unit/session-lifecycle-hooks.test.ts`.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::AppConfig;
use kangentic_ui_stores::project_cache::{BoardSnapshot, ProjectCache, ProjectSnapshot};
use kangentic_ui_stores::session_lifecycle_hooks::SessionLifecycleHooks;
use kangentic_ui_stores::window::Window;
use kangentic_ui_stores::{Rows, Shared, start};
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;

const PROJECT: &str = "project-1";

fn showing(task_id: &str) -> ProjectSnapshot {
    ProjectSnapshot {
        board: BoardSnapshot::default(),
        backlog: Rows::default(),
        config: Shared::new(AppConfig::default()),
        detail_task_id: Some(task_id.to_owned()),
    }
}

fn shown_task(cache: &ProjectCache, project_id: &str) -> Option<String> {
    cache.snapshot(project_id)?.detail_task_id.clone()
}

#[test]
fn a_project_is_warm_when_it_is_loaded_saved_and_unchanged() {
    let cache = ProjectCache::default();
    assert!(!cache.is_warm(PROJECT), "never seen");
    cache.mark_seen(PROJECT);
    assert!(!cache.is_warm(PROJECT), "seen, with no snapshot");
    cache.save("other", showing("task-1"));
    assert!(
        !cache.is_warm("other"),
        "a snapshot of a project never loaded"
    );
    cache.save(PROJECT, showing("task-1"));
    assert!(cache.is_warm(PROJECT));

    cache.invalidate(PROJECT);
    cache.invalidate(PROJECT);
    assert!(!cache.is_warm(PROJECT), "changed since");
    assert_eq!(
        shown_task(&cache, PROJECT).as_deref(),
        Some("task-1"),
        "still there to read"
    );
    cache.mark_seen(PROJECT);
    cache.mark_seen(PROJECT);
    assert!(cache.is_warm(PROJECT), "loaded again");
}

#[test]
fn only_seen_projects_go_out_of_date_together() {
    let cache = ProjectCache::default();
    for project_id in ["a", "b", "unseen"] {
        cache.save(project_id, showing(project_id));
    }
    cache.mark_seen("a");
    cache.mark_seen("b");
    cache.invalidate_all();
    assert!(!cache.is_warm("a"));
    assert!(!cache.is_warm("b"));
    cache.mark_seen("unseen");
    assert!(cache.is_warm("unseen"));
}

#[test]
fn a_forgotten_project_starts_over() {
    let cache = ProjectCache::default();
    cache.forget(PROJECT);
    cache.save(PROJECT, showing("first"));
    cache.save(PROJECT, showing("second"));
    cache.save("other", showing("third"));
    assert_eq!(shown_task(&cache, PROJECT).as_deref(), Some("second"));
    cache.mark_seen(PROJECT);
    cache.invalidate(PROJECT);
    cache.forget(PROJECT);
    cache.forget(PROJECT);
    assert!(cache.snapshot(PROJECT).is_none());
    assert_eq!(shown_task(&cache, "other").as_deref(), Some("third"));

    cache.save(PROJECT, showing("again"));
    assert!(!cache.is_warm(PROJECT));
    cache.mark_seen(PROJECT);
    assert!(cache.is_warm(PROJECT));
}

#[test]
fn a_deleted_project_ends_its_terminals_through_the_hooks() {
    let fake = Rc::new(FakeWindow::new(Value::Null));
    let window: Rc<dyn Window> = fake.clone();
    let hooks = SessionLifecycleHooks::default();
    hooks.kill_transient_session_for_project(&window, "before anything registered");

    let killed: Rc<RefCell<Vec<String>>> = Rc::default();
    let (kills, spawner) = (Rc::clone(&killed), fake.clone());
    hooks.register(move |project_id| {
        kills.borrow_mut().push(project_id.to_owned());
        let outcome = if project_id == "stuck" {
            Err(CaughtError::default())
        } else {
            Ok(())
        };
        start(|rest| spawner.spawn(rest), async { outcome })
    });
    hooks.kill_transient_session_for_project(&window, "project-a");
    hooks.kill_transient_session_for_project(&window, "stuck");
    fake.run();
    assert_eq!(*killed.borrow(), ["project-a", "stuck"]);
    assert_eq!(
        *fake.log.borrow(),
        [json!(["report", "command_terminal", "project_cleanup"])]
    );
}
