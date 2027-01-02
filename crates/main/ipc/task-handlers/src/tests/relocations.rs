//! `fixtures/record/relocations.ts`

use std::cell::RefCell;
use std::rc::Rc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_ipc_task_lifecycle::projects::hide_project::ProjectWork;
use kangentic_shared_types::{
    Project, ProjectMoveProgress, ProjectRelocateMode, ProjectRelocateOptions,
};
use kangentic_workflows::app::Projects;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::sessions::{FakeTasks, Signals};
use super::world::FakeApp;
use crate::app::{Failure, OpenProject};
use crate::projects::directory_move::{CopyProgress, MovedBy};
use crate::projects::project_relocate::{
    ProjectRelocation, RelocatedAgents, RelocatedFolders, RelocatingApp,
};
use crate::sessions::session_resume_controllers::{ResumeInFlight, ResumesInFlight};

impl ProjectWork for FakeApp {
    fn pause_workflows<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, ()> {
        unreachable!()
    }

    fn end_workflow_agents<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, ()> {
        unreachable!()
    }

    fn end_design_agents<'a>(
        &'a self,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let ended = self.later("end-design-agents", json!([project_id]));
        Box::pin(async move { ended.await.map(drop) })
    }

    fn pause_task<'a>(&'a self, _: &'a str, _: &'a str) -> LocalBoxFuture<'a, Result<(), Failure>> {
        unreachable!()
    }

    fn stop_fetches(&self, _: &str) {
        unreachable!()
    }

    fn stop_retrieval(&self, _: &str) {
        unreachable!()
    }

    fn reconcile_embed_worker(&self) {
        unreachable!()
    }

    fn detach_board_config(&self) {
        self.tell("detach-board-config", json!([]))
    }

    fn forget_that_it_was_opened(&self, _: &str) {
        unreachable!()
    }

    fn forget_command_terminal_restore(&self, _: &str) {
        unreachable!()
    }
}

#[async_trait(?Send)]
impl RelocatedFolders for FakeApp {
    async fn exists(&self, path: &str) -> bool {
        self.quiet::<String>("at", path).is_some()
    }

    async fn is_folder(&self, path: &str) -> bool {
        self.quiet::<String>("at", path).as_deref() == Some("folder")
    }

    async fn settle_deletion(&self, project_path: &str) {
        self.later("settle-deletion", json!([project_path]))
            .await
            .unwrap();
    }

    fn release_diffs_under(&self, folder: &str) {
        self.tell("release-diffs", json!([folder]))
    }

    async fn stop_worktree_deletion(&self, project_path: &str) {
        self.later("stop-deletion", json!([project_path]))
            .await
            .unwrap();
    }

    async fn stop_spares(&self, project_path: &str) {
        self.later("stop-spares", json!([project_path]))
            .await
            .unwrap();
    }

    async fn move_folder(
        &self,
        from: &str,
        to: &str,
        on_copy_progress: &dyn Fn(CopyProgress),
    ) -> Result<MovedBy, Failure> {
        let copied = self.later("move-folder", json!([from, to])).await?;
        let Some(total_entries) = copied.as_u64() else {
            return Ok(MovedBy::Rename);
        };
        on_copy_progress(CopyProgress {
            copied_entries: 1,
            total_entries,
        });
        Ok(MovedBy::Copy { total_entries })
    }

    async fn remove_folder(&self, folder: &str) -> Result<(), Failure> {
        self.later("remove-folder", json!([folder])).await.map(drop)
    }

    async fn is_git_repo(&self, _: &str) -> bool {
        self.quiet("is-git", "").unwrap_or(false)
    }

    async fn repair_worktrees(
        &self,
        project_path: &str,
        worktrees: &[String],
    ) -> Result<(), Failure> {
        let args = ["worktree", "repair"]
            .into_iter()
            .chain(worktrees.iter().map(String::as_str));
        let asked = json!([project_path, args.collect::<Vec<_>>(), { "timeoutMs": 30_000 }]);
        self.later("git", asked).await.map(drop)
    }

    async fn discard_spares(&self, _: &str, project_path: &str) -> Result<(), Failure> {
        self.later("discard-spares", json!([project_path]))
            .await
            .map(drop)
    }

    fn clear_git_queue(&self, project_path: &str) {
        self.tell("clear-queue", json!([project_path]))
    }
}

struct FakeRelocation {
    fake: Rc<FakeApp>,
    open_path: RefCell<Option<String>>,
}

impl OpenProject for FakeRelocation {
    fn id(&self) -> Option<String> {
        self.fake.id()
    }

    fn path(&self) -> Option<String> {
        self.open_path.borrow().clone()
    }

    fn close(&self) {
        unreachable!()
    }
}

impl RelocatedAgents for FakeApp {
    fn names(&self) -> Vec<String> {
        self.quiet("agent-names", "").unwrap_or_default()
    }

    fn tell(
        &self,
        agent: &str,
        old_path: &str,
        new_path: &str,
    ) -> Option<LocalBoxFuture<'static, Result<(), Failure>>> {
        (agent != "plain").then(|| {
            let told = self.later("tell-agent", json!([agent, old_path, new_path]));
            Box::pin(async move { told.await.map(drop) }) as _
        })
    }
}

impl RelocatingApp for FakeRelocation {
    fn update_path(&self, project_id: &str, new_path: &str) -> Result<Project, Failure> {
        self.fake
            .ask("update-path", json!([project_id, new_path]))?;
        let mut project = Projects::get(&*self.fake, project_id)?.unwrap();
        new_path.clone_into(&mut project.path);
        Ok(project)
    }

    fn set_open_path(&self, new_path: &str) {
        self.open_path.replace(Some(new_path.to_owned()));
    }

    fn forget_recovery(&self, project_id: &str) {
        self.fake.tell("forget-recovery", json!([project_id]))
    }

    fn move_progress(&self, progress: &ProjectMoveProgress) {
        self.fake
            .tell("send", json!(["project:moveProgress", progress]))
    }

    fn count_relocation(&self, mode: ProjectRelocateMode) {
        self.fake
            .tell("track-event", json!(["project_relocate", { "mode": mode }]))
    }
}

struct App {
    fake: Rc<FakeApp>,
    signals: Rc<Signals>,
    resuming: RefCell<IndexMap<String, ResumeInFlight>>,
    relocation: ProjectRelocation,
}

pub(super) fn relocation(
    fake: &Rc<FakeApp>,
    signals: &Rc<Signals>,
    platform: Platform,
) -> ProjectRelocation {
    let relocating = Rc::new(FakeRelocation {
        open_path: RefCell::new(OpenProject::path(&**fake)),
        fake: fake.clone(),
    });
    ProjectRelocation {
        platform,
        open: relocating.clone(),
        window: fake.clone(),
        sessions: fake.clone(),
        tasks: Rc::new(FakeTasks {
            fake: fake.clone(),
            signals: signals.clone(),
        }),
        resumes: ResumesInFlight::default(),
        repos: fake.repos(),
        work: fake.clone(),
        folders: fake.clone(),
        app: relocating,
        agents: fake.clone(),
        reports: fake.clone(),
        background: fake.bench.clone(),
    }
}

fn app(bench: &Rc<Bench>, world: Value) -> App {
    let platform = if world["windows"] == true {
        Platform::Windows
    } else {
        Platform::Linux
    };
    let fake = FakeApp::new(bench, serde_json::from_value(world).unwrap());
    let signals = Rc::new(Signals::default());
    App {
        relocation: relocation(&fake, &signals, platform),
        resuming: RefCell::default(),
        signals,
        fake,
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "resume" => {
            let task_id = values.text(0);
            let controller = app.signals.start(&task_id);
            let resume = app.relocation.resumes.register(&task_id, controller);
            app.resuming.borrow_mut().insert(task_id, resume);
            Answer::Nothing
        }
        "relocate" => {
            let relocation = app.relocation.clone();
            let (project_id, new_path) = (values.text(0), values.text(1));
            let options: Option<ProjectRelocateOptions> = values.get(2);
            Answer::later(async move {
                let options = options.unwrap_or(ProjectRelocateOptions { mode: None });
                let answer = relocation.relocate(&project_id, &new_path, options).await?;
                Ok(json!([answer, relocation.open.path()]))
            })
        }
        "rows" => Answer::Now(Ok(app.fake.rows(&values.text(0), &values.text(1)))),
        other => panic!("no method {other}"),
    }
}

#[test]
fn gives_a_project_another_folder() {
    replay("relocations", app, call);
}

#[test]
fn a_repair_that_waits_for_the_license_of_xcode_is_not_reported() {
    replay("newer/relocations-refused", app, call);
}

/// Windows moves no folder that a shell works in, also one that has no session yet.
#[test]
fn a_shell_that_is_ready_has_ended_before_the_folder_moves() {
    let bench = Bench::new();
    let world = json!({
        "open": { "id": "p", "path": "/p" }, "projects": [{ "id": "p", "path": "/p" }], "sql": { "p": [] },
        "answers": {
            "at": { "$by": { "/p": "folder", "/": "folder" } },
            "ready-shell": true, "end-ready-shells": { "$after": 500 },
        },
    });
    let app = app(&bench, world);
    let relocation = app.relocation.clone();
    let options = ProjectRelocateOptions {
        mode: Some(ProjectRelocateMode::Move),
    };
    let moving = async move { drop(relocation.relocate("p", "/p2", options).await.unwrap()) };
    kangentic_workflows::agent::agent_app::Background::spawn(&*bench, Box::pin(moving));
    bench.settle();
    let has = |events: &[Value], name: &str| events.iter().any(|event| event[0] == name);
    let before = bench.events();
    assert!(has(&before, "end-ready-shells"), "{before:?}");
    assert!(!has(&before, "move-folder"), "{before:?}");
    bench.tick(500.0);
    bench.settle();
    assert!(has(&bench.events(), "move-folder"));
}

#[test]
fn takes_windows_paths_as_the_same_in_any_case() {
    replay("relocations-windows", app, call);
}
