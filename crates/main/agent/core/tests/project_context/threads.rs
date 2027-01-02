//! The server asks from its own threads, and the app answers on one.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{JoinHandle, ThreadId};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_core::project_context::{
    AppThreadWork, ContextApp, ProjectContext, ToolCommands, ToolContexts, app_thread,
};
use kangentic_agent_launch::running_work::{
    ApprovalDeed, DeedVerb, NamedInQuestion, OwnerApproval, ProjectInQuestion,
};
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::request::board_changes::BoardAsked;
use kangentic_agent_mcp_http::request::context::{
    Answering, CallFacts, CommandContext, CommandResponse, ProjectMove, ProjectMoveAsker,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_app_traits::{PartError, Projects};
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{BoardRepository, SwimlaneRepository};
use kangentic_shared_types::{Number, Project, ProjectBoard};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;
use tokio::task::LocalSet;

use super::bench::Log;
use super::world::World;

/// Commands that say what they were given, and on which thread. How many started is read from another.
#[derive(Clone, Default)]
struct Echo {
    started: Arc<AtomicUsize>,
}

/// The command that never answers here.
const HANGS: &str = "list_tasks";
/// The one that holds the thread for 15 ms.
const HOLDS: &str = "board_summary";
/// The one that breaks.
const PANICS: &str = "list_columns";

fn told(data: Value) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
    let thread = format!("{:?}", std::thread::current().id());
    Box::pin(async move {
        tokio::task::yield_now().await;
        Ok(CommandResponse {
            success: true,
            data,
            message: Some(thread),
            ..CommandResponse::default()
        })
    })
}

impl ToolCommands for Echo {
    fn run(
        &self,
        project: ProjectContext,
        command: String,
        params: Map<String, Value>,
        facts: CallFacts,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
        self.started.fetch_add(1, Ordering::SeqCst);
        if command == HANGS {
            return Box::pin(std::future::pending());
        }
        if command == HOLDS {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_ne!(command, PANICS);
        told(json!([
            project.project_path(),
            command,
            params,
            facts.task_id
        ]))
    }

    fn describe_project_move(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        asked: ProjectMove,
        asker: ProjectMoveAsker,
    ) -> LocalBoxFuture<'static, Result<Option<ApprovalDeed>, ToolError>> {
        let question = format!(
            "{} as {} to {} as {}: {} for {}",
            source.project_path(),
            asker.source.in_words(),
            target.project_path(),
            asker.target.in_words(),
            asked.task,
            asker.task_id.unwrap_or_default()
        );
        Box::pin(async move { Ok(Some(deed_that_asks(&question))) })
    }

    fn move_task_to_project(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        asked: ProjectMove,
        may_end_work: bool,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
        told(json!([
            source.project_path(),
            target.project_path(),
            asked.task,
            asked.column,
            asked.board,
            may_end_work
        ]))
    }

    fn find_board(
        &self,
        project: ProjectContext,
        asked: BoardAsked,
    ) -> LocalBoxFuture<'static, Result<ProjectBoard, ToolError>> {
        let told = format!("{} {asked:?}", project.project_path());
        Box::pin(async move { Err(ToolError::refused(told)) })
    }
}

fn deed_that_asks(question: &str) -> ApprovalDeed {
    ApprovalDeed {
        verb: DeedVerb::Move,
        subject: String::new(),
        key: String::new(),
        done_to: NamedInQuestion::Task {
            display_id: Number::new(4.0),
        },
        also_named: Vec::new(),
        question: question.to_owned(),
    }
}

fn move_to(target_project_id: &str, column: Option<&str>) -> ProjectMove {
    ProjectMove {
        task: "#4".to_owned(),
        column: column.map(str::to_owned),
        board: Some("Bugfix".to_owned()),
        target_project_id: target_project_id.to_owned(),
    }
}

/// The app's thread. It ends when it is told to, or when nobody can hand it work any more.
fn serve_on_a_thread(
    work: AppThreadWork,
    commands: &Echo,
) -> (oneshot::Sender<()>, JoinHandle<ThreadId>) {
    let (stop, stopped) = oneshot::channel::<()>();
    let commands = commands.clone();
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        LocalSet::new().block_on(&runtime, async {
            let app = ContextApp {
                commands: Rc::new(commands),
                ..World::new(&json!({}), Log::default()).app()
            };
            tokio::select! {
                () = work.serve(app) => {}
                _ = stopped => {}
            }
        });
        std::thread::current().id()
    });
    (stop, thread)
}

struct Setup {
    context: Arc<dyn CommandContext>,
    commands: Echo,
    work: AppThreadWork,
    _root: tempfile::TempDir,
}

/// Contexts over databases of their own, in a folder that goes with the last value.
pub fn contexts_of(
    projects: Arc<dyn Projects>,
) -> (ToolContexts, AppThreadWork, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let text = |name: &str| root.path().join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        data_dir: Some(text("data")),
        app_data: Some(text("settings")),
        ..LaunchEnvironment::default()
    })
    .unwrap();
    std::fs::create_dir_all(paths.projects_dir()).unwrap();
    let databases = Databases::new(
        paths,
        Arc::new(LocalDisk),
        Arc::new(SystemStamps),
        ProjectAccess::Owner,
    );
    let (thread, work) = app_thread();
    let contexts = ToolContexts {
        platform: Platform::Windows,
        projects,
        databases: Arc::new(databases),
        thread,
    };
    (contexts, work, root)
}

fn setup() -> Setup {
    let projects = World::new(&json!({}), Log::default());
    let (contexts, work, root) = contexts_of(Arc::new(projects));
    assert!(contexts.of("gone").unwrap().is_none());
    Setup {
        context: contexts.of("p1").unwrap().unwrap(),
        commands: Echo::default(),
        work,
        _root: root,
    }
}

fn call_tool(context: &dyn CommandContext, command: &str) -> Answering {
    let params = json!({ "title": "One" }).as_object().unwrap().clone();
    let facts = CallFacts {
        task_id: Some("t1".to_owned()),
        ..CallFacts::default()
    };
    context.run(command, params, facts).unwrap()
}

async fn in_time<T>(answer: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), answer)
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_runs_on_the_thread_of_the_app() {
    let Setup {
        context,
        commands,
        work,
        ..
    } = setup();
    let (stop, app) = serve_on_a_thread(work, &commands);
    assert!(
        context
            .run("unknown", Map::new(), CallFacts::default())
            .is_none()
    );

    let ran = in_time(call_tool(&*context, "create_task")).await.unwrap();
    assert_eq!(
        ran.data,
        json!(["/work/p1", "create_task", { "title": "One" }, "t1"])
    );
    let moved = context.move_task_to_project(&move_to("p2", Some("Review")), true);
    assert_eq!(
        in_time(moved).await.unwrap().data,
        json!(["/work/p1", "/work/p2", "#4", "Review", "Bugfix", true])
    );
    let gone = in_time(context.move_task_to_project(&move_to("p9", None), false)).await;
    assert!(gone.unwrap_err().to_string().contains("p9"));

    let project = |name: &str, folder: Option<&str>| ProjectInQuestion {
        name: name.to_owned(),
        folder_if_name_shared: folder.map(str::to_owned),
    };
    let asker = ProjectMoveAsker {
        source: project("One", None),
        target: project("Two", Some("/work/p2")),
        task_id: Some("t1".to_owned()),
    };
    let described = context.describe_project_move(&move_to("p2", None), asker.clone());
    let described = in_time(described).await.unwrap().unwrap();
    assert_eq!(
        described.question,
        "/work/p1 as the project \"One\" to /work/p2 as the project \"Two\" at /work/p2: #4 for t1"
    );
    let gone = in_time(context.describe_project_move(&move_to("p9", None), asker)).await;
    assert!(gone.unwrap_err().to_string().contains("p9"));
    let approval = context.deed_approval("s1", &deed_that_asks("May it go?"));
    let asked = OwnerApproval::Unapproved {
        reply: "s1: May it go?".to_owned(),
    };
    assert_eq!(in_time(approval).await.unwrap(), asked);

    stop.send(()).unwrap();
    assert_eq!(ran.message.unwrap(), format!("{:?}", app.join().unwrap()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_goes_on_when_nobody_waits_for_it() {
    let Setup {
        context,
        commands,
        work,
        ..
    } = setup();
    drop(call_tool(&*context, "create_task"));
    let (stop, app) = serve_on_a_thread(work, &commands);
    in_time(call_tool(&*context, "move_task")).await.unwrap();
    assert_eq!(commands.started.load(Ordering::SeqCst), 2);
    stop.send(()).unwrap();
    app.join().unwrap();
}

/// All of them wait when the app begins to serve, and so does what the page asks.
#[tokio::test]
async fn many_commands_let_other_work_of_the_thread_go_in_between() {
    let Setup {
        context,
        commands,
        work,
        ..
    } = setup();
    let answers: Vec<_> = (0..6).map(|_| call_tool(&*context, HOLDS)).collect();
    let app = ContextApp {
        commands: Rc::new(commands.clone()),
        ..World::new(&json!({}), Log::default()).app()
    };
    let started = commands.started;
    LocalSet::new()
        .run_until(async {
            tokio::task::spawn_local(work.serve(app));
            let message = tokio::task::spawn_local(async move { started.load(Ordering::SeqCst) });
            assert!(message.await.unwrap() <= 2);
            for answer in answers {
                in_time(answer).await.unwrap();
            }
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_breaks_takes_no_other_with_it() {
    let Setup {
        context,
        commands,
        work,
        ..
    } = setup();
    let [broken, after] = [PANICS, "create_task"].map(|name| call_tool(&*context, name));
    let (stop, app) = serve_on_a_thread(work, &commands);
    assert!(in_time(broken).await.is_err());
    in_time(after).await.unwrap();
    stop.send(()).unwrap();
    app.join().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_ends_answers_every_call_with_an_error() {
    let Setup {
        context,
        commands,
        work,
        ..
    } = setup();
    let (stop, app) = serve_on_a_thread(work, &commands);
    let waits = call_tool(&*context, HANGS);
    in_time(async {
        while commands.started.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await;
    stop.send(()).unwrap();
    app.join().unwrap();
    let after = call_tool(&*context, "create_task");
    for answer in [waits, after] {
        let error = in_time(answer).await.unwrap_err();
        assert_eq!(error.to_string(), "Kangentic is closing.");
    }
}

/// Which board is meant is settled where the sessions are, as it is for every command.
#[tokio::test(flavor = "multi_thread")]
async fn a_board_is_looked_for_on_the_apps_thread_in_the_contexts_own_project() {
    let Setup {
        context,
        commands,
        work,
        ..
    } = setup();
    let (stop, app) = serve_on_a_thread(work, &commands);
    let asked = BoardAsked {
        project_id: "p1".to_owned(),
        board: Some("Bugfix".to_owned()),
        own_task_id: None,
        consequence: "No task was created.",
    };
    let answer = in_time(context.board(asked.clone())).await;
    let told = format!("{} {asked:?}", context.agent_paths().shell_folder);
    assert_eq!(answer.unwrap_err().to_string(), told);
    stop.send(()).unwrap();
    app.join().unwrap();
}

fn home_board(context: &dyn CommandContext) -> String {
    let mut id = None;
    let read = context.with_database(&mut |database| {
        let boards = BoardRepository::new(database, &SystemStamps)
            .list()
            .unwrap();
        id = boards.into_iter().next().map(|board| board.id);
    });
    read.unwrap();
    id.unwrap()
}

/// Nothing serves the app's thread here, so an answer that went through it would never come.
#[test]
fn what_answers_at_once_never_waits_for_the_app() {
    let Setup {
        context,
        work: _work,
        ..
    } = setup();
    let mut names = Vec::new();
    context
        .with_database(&mut |database| {
            let columns = SwimlaneRepository::new(database, &SystemStamps);
            names = columns
                .list_home()
                .unwrap()
                .into_iter()
                .map(|column| column.name)
                .collect();
        })
        .unwrap();
    let home = home_board(&*context);
    let to_do = context.column(&home, None).unwrap().unwrap();
    assert_eq!(Some(&to_do.name), names.first());
    let named = context.column(&home, Some("to do")).unwrap().unwrap();
    assert_eq!(named.id, to_do.id);
    assert!(context.column(&home, Some("Nowhere")).unwrap().is_none());
    assert!(
        context
            .column("another-board", Some("to do"))
            .unwrap()
            .is_none()
    );
    assert!(context.task("#4").unwrap().is_none());
    // As `column_with_agent_state` of the commands puts each.
    for (state, shown) in [
        (Some("running"), "Review, agent running"),
        (Some("starting"), "Review, agent starting"),
        (Some("queued"), "Review, agent queued"),
        (Some("suspended"), "Review, agent paused"),
        (Some("none"), "Review, no agent"),
        (None, "Review"),
    ] {
        assert_eq!(context.column_with_agent_state("Review", state), shown);
    }
    assert_eq!(
        context.agent_paths().to_agent("/work/p1/src"),
        "/work/p1/src"
    );
}

#[test]
fn a_board_that_cannot_be_read_is_an_error_and_not_a_missing_column_or_task() {
    let projects = World::new(&json!({}), Log::default());
    let (contexts, _work, _root) = contexts_of(Arc::new(projects));
    let context = contexts.of("p1").unwrap().unwrap();
    let home = home_board(&*context);
    assert!(context.column(&home, Some("Nowhere")).unwrap().is_none());
    assert!(context.task("#1").unwrap().is_none());

    let database = contexts.databases.project("p1").unwrap();
    database
        .execute_batch(
            "ALTER TABLE swimlanes RENAME TO gone_columns; ALTER TABLE tasks RENAME TO gone_tasks;",
        )
        .unwrap();
    drop(database);

    assert!(context.column(&home, Some("Nowhere")).is_err());
    assert!(context.task("#1").is_err());
}

#[test]
fn a_column_is_named_with_what_its_agent_does() {
    let projects = World::new(&json!({}), Log::default());
    let (contexts, _work, _root) = contexts_of(Arc::new(projects));
    let context = contexts.of("p1").unwrap().unwrap();
    for (state, said) in [
        (Some("running"), "Review, agent running"),
        (Some("starting"), "Review, agent starting"),
        (Some("queued"), "Review, agent queued"),
        (Some("suspended"), "Review, agent paused"),
        (Some("none"), "Review, no agent"),
        (Some("thinking"), "Review"),
        (None, "Review"),
    ] {
        assert_eq!(context.column_with_agent_state("Review", state), said);
    }
}

/// Projects whose second one cannot be read.
struct Unreadable(World);

impl Projects for Unreadable {
    fn get(&self, project_id: &str) -> Result<Option<Project>, PartError> {
        if project_id == "p2" {
            let caught = Caught::named("Error", "The projects cannot be read.");
            return Err(PartError::Failed(caught));
        }
        self.0.get(project_id)
    }

    fn has_any(&self) -> Result<bool, PartError> {
        self.0.has_any()
    }

    fn current(&self) -> Option<String> {
        self.0.current()
    }
}

#[tokio::test]
async fn a_task_is_not_moved_when_the_other_project_cannot_be_read() {
    let projects = Unreadable(World::new(&json!({}), Log::default()));
    let (contexts, _work, _root) = contexts_of(Arc::new(projects));
    let context = contexts.of("p1").unwrap().unwrap();

    let moved = in_time(context.move_task_to_project(&move_to("p2", None), false)).await;

    let error = moved.unwrap_err().to_string();
    assert!(error.contains("The projects cannot be read."), "{error}");
}

#[tokio::test]
async fn the_apps_thread_is_done_when_nobody_can_hand_it_work_any_more() {
    let projects = World::new(&json!({}), Log::default());
    let (contexts, work, _root) = contexts_of(Arc::new(projects));
    let app = World::new(&json!({}), Log::default()).app();
    drop(contexts);

    LocalSet::new().run_until(in_time(work.serve(app))).await;
}
