//! `fixtures/record/projects.ts`

use std::collections::HashSet;
use std::io::{self, ErrorKind};
use std::pin::pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, CliStopMode, ExitStatus, NodeError, Signal, SpawnOptions,
    SystemProcesses,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::disk::Disk;
use kangentic_analytics::analytics::usage::OnboardingMilestone;
use kangentic_config::config::Values as SettingValues;
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_git_worktrees::removal::removal_block::RemovalBlock;
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Project, ProjectCreateInput, ProjectOpenByPathOverrides, ProjectSearchEntriesInput,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Projects;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::bench::{Answer, Bench, Values, replay};
use super::fake_disk::FakeDisk;
use super::terminals::FakeAgents;
use super::world::{FakeApp, World, project};
use crate::app::{Failure, FixedTags, McpConnection, Reports, ToolServer};
use crate::projects::project_create::{
    FirstDesignAgent, NewProjects, ProjectCreation, ProjectMcpConfig, ProjectOverrides,
    RemoteProjects, UsageCounts, find_project_at_path, last_project_agent_defaults,
    last_project_overrides, resolve_default_agent,
};
use crate::projects::project_entry_search::{
    EntrySearchParts, FolderEntries, GitAnswer, OffMainGit, ProjectEntrySearch, WorkspaceFolders,
    WorkspaceGit,
};
use crate::projects::project_folder_removal::{
    ProjectDeletions, ProjectFolderRemoval, ProjectFolderRemover, ProjectFolders, SentReports,
};
use kangentic_port_fixtures::Log;

#[derive(Deserialize)]
struct ProjectWorld {
    #[serde(default)]
    files: Map<String, Value>,
    #[serde(flatten)]
    world: World,
}

impl ProjectOverrides for FakeApp {
    fn load(&self, project_path: &str) -> Option<SettingValues> {
        self.tell("load-overrides", json!([project_path]))
    }

    fn save(&self, project_path: &str, settings: SettingValues) {
        self.tell("save-overrides", json!([project_path, settings]))
    }

    fn defaults(&self) -> SettingValues {
        let given = self.quiet("override-defaults", "");
        given.unwrap_or_else(|| Map::from_iter([("theme".to_owned(), json!("moon"))]))
    }
}

impl NewProjects for FakeApp {
    fn create(&self, input: &ProjectCreateInput) -> Result<Project, Failure> {
        self.ask("create", json!([input]))?;
        Ok(project("nowhere", &input.path))
    }
}

impl RemoteProjects for FakeApp {
    fn prepare<'a>(
        &'a self,
        requested: &'a ProjectCreateInput,
    ) -> LocalBoxFuture<'a, Result<ProjectCreateInput, Failure>> {
        let prepared = self.later("prepare-remote", json!([requested]));
        Box::pin(async { Ok(serde_json::from_value(prepared.await?)?) })
    }

    fn remove_shell_folder<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(self.later("remove-shell-folder", json!([folder])).map(drop))
    }
}

impl FirstDesignAgent for FakeApp {
    fn choose<'a>(&'a self, host_id: Option<&'a str>) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let chosen = self.later("first-design-agent", json!([host_id]));
        Box::pin(async { chosen.await.map(drop) })
    }
}

impl UsageCounts for FakeApp {
    fn event(&self, name: &str) {
        self.tell("track-event", json!([name]))
    }

    fn milestone(&self, step: OnboardingMilestone) {
        self.tell("track-milestone", json!([step.as_str()]))
    }
}

impl ToolServer for FakeApp {
    fn connection(&self, project_id: &str) -> Option<McpConnection> {
        let url: String = self.quiet("tools", "")?;
        Some(McpConnection {
            url: format!("{url}/{project_id}"),
            token: "secret".to_owned().into(),
        })
    }
}

/// The folders of a removal: the disk says what is there, and the app how the removal goes.
struct FakeFolders(Rc<FakeApp>, Arc<FakeDisk>);

impl ProjectFolders for FakeFolders {
    fn delete_removed_worktrees<'a>(&'a self, project_path: &'a str) -> LocalBoxFuture<'a, bool> {
        let deleted = self.0.later("delete-removed", json!([project_path]));
        Box::pin(async { deleted.await.unwrap() == json!(true) })
    }

    fn clear_links<'a>(
        &'a self,
        worktree_path: &'a str,
        tries: &'a RemoveWithRetryOptions,
    ) -> LocalBoxFuture<'a, bool> {
        let delays: Vec<_> = tries.delays.iter().map(Duration::as_millis).collect();
        let cleared = self.0.later(
            "clear-links",
            json!([worktree_path, delays, tries.inner_max_retries]),
        );
        Box::pin(async { cleared.await.unwrap() != json!(false) })
    }

    fn exists(&self, path: &str) -> bool {
        self.1.exists(path)
    }

    fn remove<'a>(
        &'a self,
        folder: &'a str,
        signal: Option<&'a CancellationToken>,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let removed = self.0.later("remove-folder", json!([folder]));
        Box::pin(async move {
            let removed = removed.await;
            let is_off = signal.map(CancellationToken::is_cancelled);
            self.0.bench.log(json!(["over", is_off]));
            removed.map(drop)
        })
    }

    fn holder_tree<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, &'static str> {
        let holders = self.0.later("holders", json!([folder]));
        Box::pin(async {
            assert_eq!(holders.await.unwrap(), json!("own_tree"));
            "own_tree"
        })
    }

    /// The recorded failures have no code.
    fn blocked_by<'a>(&'a self, _: &'a Failure) -> LocalBoxFuture<'a, RemovalBlock> {
        Box::pin(std::future::ready(RemovalBlock::Other))
    }
}

impl SentReports for FakeApp {
    fn report_and_tell(
        &self,
        source: &'static str,
        error: &Failure,
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) -> bool {
        self.report(source, &**error, tags, detail_tags);
        self.quiet("was-sent", "").unwrap_or_default()
    }
}

/// What a git run answers.
#[derive(Deserialize, Default)]
#[serde(default)]
struct GitRun {
    #[serde(deserialize_with = "present")]
    code: Option<Option<i64>>,
    out: String,
    many: usize,
    bytes: usize,
    after: u64,
    error: Option<String>,
    silent: bool,
}

/// Tells `null` from a value that is not there.
fn present<'de, From: serde::Deserializer<'de>>(
    from: From,
) -> Result<Option<Option<i64>>, From::Error> {
    Option::deserialize(from).map(Some)
}

impl GitRun {
    fn tell(self, events: &mpsc::UnboundedSender<ChildEvent>) {
        // Nobody listens any more once a run has ended.
        let tell = |event| _ = events.send(event);
        if let Some(message) = self.error {
            tell(ChildEvent::Failed(NodeError {
                message,
                code: None,
            }));
        }
        let files = (0..self.many).map(|index| format!("H {index:f>40}\0"));
        let out: String = files.chain([self.out]).collect();
        for chunk in [vec![0; self.bytes], out.into_bytes()] {
            if !chunk.is_empty() {
                tell(ChildEvent::Stdout(chunk));
            }
        }
        if !self.silent {
            let code = self.code.unwrap_or(Some(0));
            tell(ChildEvent::Close(ExitStatus { code, signal: None }));
        }
    }
}

/// A git the terminals' host runs, which is how a run is told from outside.
#[derive(Default)]
struct HostedGit {
    stdin: Mutex<Option<String>>,
    stops: Mutex<Vec<CliStopMode>>,
}

impl ChildHandle for HostedGit {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        ExitStatus::default()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        *self.stdin.lock().unwrap() = Some(String::from_utf8(chunk.to_vec()).unwrap());
    }

    fn end_stdin(&self) {}

    fn kill(&self, _: Signal) -> bool {
        unreachable!()
    }

    fn is_hosted(&self) -> bool {
        true
    }

    fn stop_tree(&self, mode: CliStopMode) {
        self.stops.lock().unwrap().push(mode);
    }
}

struct Started {
    line: Value,
    git: Arc<HostedGit>,
    events: mpsc::UnboundedSender<ChildEvent>,
}

/// The port's own runs of git, in a host that is made up.
struct FakeGit {
    fake: Rc<FakeApp>,
    real: OffMainGit,
    started: Arc<Mutex<Option<Started>>>,
}

impl FakeGit {
    fn new(fake: &Rc<FakeApp>) -> Self {
        let started: Arc<Mutex<Option<Started>>> = Arc::default();
        let off_main = OffMain::new(Arc::new(SystemProcesses), Platform::Linux, None);
        let starting = started.clone();
        off_main.set_cli_spawner(Some(Arc::new(
            move |command: &str, arguments: &[String], options: &SpawnOptions| {
                let git = Arc::new(HostedGit::default());
                let (events, heard) = mpsc::unbounded_channel();
                *starting.lock().unwrap() = Some(Started {
                    line: json!([command, arguments, options.cwd]),
                    git: git.clone(),
                    events,
                });
                Child {
                    handle: git,
                    events: heard,
                }
            },
        )));
        Self {
            fake: fake.clone(),
            real: OffMainGit {
                off_main: Arc::new(off_main),
                timers: fake.bench.timers.clone(),
            },
            started,
        }
    }
}

impl WorkspaceGit for FakeGit {
    fn run(
        &self,
        folder: &str,
        arguments: &[&str],
        stdin: Option<String>,
    ) -> LocalBoxFuture<'static, Option<GitAnswer>> {
        let running = self.real.run(folder, arguments, stdin);
        let Started {
            mut line,
            git,
            events,
        } = self.started.lock().unwrap().take().unwrap();
        let written = git.stdin.lock().unwrap().take();
        let written = written.map(|text| match js::length(&text) {
            length if length > 200 => json!(length),
            _ => json!(text),
        });
        line.as_array_mut().unwrap().push(json!(written));
        let bench = self.fake.bench.clone();
        bench.log(line);
        let answer: GitRun = self.fake.quiet("git", arguments[0]).unwrap_or_default();
        if answer.after > 0 {
            let after = Duration::from_millis(answer.after);
            bench.timers.after(after, move || answer.tell(&events));
        } else if answer.silent {
            // It is over when its events end, and this one does not end.
            answer.tell(&events);
            std::mem::forget(events);
        } else {
            answer.tell(&events);
        }
        Box::pin(async move {
            let answer = running.await;
            for mode in git.stops.lock().unwrap().drain(..) {
                bench.log(json!(["stop", mode.as_str()]));
            }
            answer
        })
    }
}

struct App {
    fake: Rc<FakeApp>,
    disk: Arc<FakeDisk>,
    creation: Rc<ProjectCreation>,
    tools: ProjectMcpConfig,
    remover: Rc<ProjectFolderRemover>,
    search: ProjectEntrySearch,
}

fn app(bench: &Rc<Bench>, given: ProjectWorld) -> App {
    let fake = FakeApp::new(bench, given.world);
    let disk = Arc::new(FakeDisk::default());
    for (path, text) in &given.files {
        disk.put(path, text.as_str().unwrap());
        if path.ends_with("/.kangentic") {
            // A folder cannot be made where a file is.
            disk.fail("write", path, ErrorKind::AlreadyExists);
        }
    }
    let has_remote = ["no-hosting", "no-admin"]
        .iter()
        .all(|name| fake.quiet::<bool>(name, "").is_none());
    App {
        creation: Rc::new(ProjectCreation {
            projects: fake.clone(),
            new_projects: fake.clone(),
            databases: fake.clone(),
            settings: fake.clone(),
            overrides: fake.clone(),
            agents: Rc::new(FakeAgents(fake.clone())),
            first_design_agent: fake.clone(),
            remote: has_remote.then(|| fake.clone() as Rc<dyn RemoteProjects>),
            deletions: ProjectDeletions::new(Platform::Linux),
            counts: fake.clone(),
            files: disk.clone(),
            platform: Platform::Linux,
        }),
        tools: ProjectMcpConfig {
            settings: fake.clone(),
            tools: fake.clone(),
            files: disk.clone(),
            reports: fake.clone(),
            platform: Platform::Linux,
        },
        remover: Rc::new(ProjectFolderRemover {
            folders: Rc::new(FakeFolders(fake.clone(), disk.clone())),
            reports: fake.clone(),
            app: fake.clone(),
            timers: bench.timers.clone(),
            platform: Platform::Linux,
        }),
        search: ProjectEntrySearch::new(EntrySearchParts {
            git: Rc::new(FakeGit::new(&fake)),
            folders: Rc::new(DiskAtOnce(disk.clone())),
            timers: bench.timers.clone(),
            platform: Platform::Linux,
        }),
        fake,
        disk,
    }
}

/// Answers at once, where the real one reads on another thread.
struct DiskAtOnce(Arc<FakeDisk>);

impl WorkspaceFolders for DiskAtOnce {
    fn entries_in(&self, folder: String) -> LocalBoxFuture<'static, io::Result<FolderEntries>> {
        Box::pin(std::future::ready(self.0.entries_in(&folder)))
    }

    fn missing(&self, paths: Vec<String>) -> LocalBoxFuture<'static, HashSet<String>> {
        let missing = paths.into_iter().filter(|path| !self.0.exists(path));
        Box::pin(std::future::ready(missing.collect()))
    }
}

fn removal_of(given: &Value) -> ProjectFolderRemoval {
    ProjectFolderRemoval {
        project_path: given["projectPath"].as_str().unwrap().to_owned(),
        worktree_paths: serde_json::from_value(given["worktreePaths"].clone()).unwrap(),
        worktree_paths_listed: given["worktreePathsListed"] == json!(true),
        reap_left_running: given["reapLeftRunning"] == json!(true),
    }
}

impl App {
    fn call(&self, method: &str, values: &Values<'_>) -> Answer {
        let (fake, creation) = (self.fake.clone(), self.creation.clone());
        let exclude = || values.get::<Option<String>>(0);
        match method {
            "now" => {
                fake.now_answers(&values.text(0), values.get(1));
                Answer::Nothing
            }
            "files" => Answer::Now(Ok(json!(self.disk.files()))),
            "register" => {
                let (path, overrides) = (
                    values.text(0),
                    values.get::<Option<ProjectOpenByPathOverrides>>(1),
                );
                Answer::later(async move {
                    let project = creation.register_local(&path, overrides.as_ref()).await?;
                    Ok(json!(project.path))
                })
            }
            "create" => {
                let input: ProjectCreateInput = values.get(0);
                Answer::later(async move { Ok(json!(creation.create(&input).await?.path)) })
            }
            "sync-tools" => {
                self.tools.sync(&values.text(0), &values.text(1));
                Answer::Nothing
            }
            "overrides" => {
                let found = last_project_overrides(&*fake, &*fake, exclude().as_deref());
                Answer::Now(found.map(Value::Object))
            }
            "defaults" => {
                let found = last_project_agent_defaults(&*fake, exclude().as_deref()).unwrap();
                Answer::Now(Ok(json!({
                    "default_model": found.default_model, "default_effort": found.default_effort,
                })))
            }
            "default-agent" => Answer::later(async move {
                let agents = FakeAgents(fake.clone());
                Ok(json!(resolve_default_agent(&*fake, &agents).await))
            }),
            "at-path" => {
                let projects = Projects::list(&*fake).unwrap();
                let found = find_project_at_path(&projects, &values.text(0), Platform::Linux);
                Answer::Now(Ok(json!(found.map(|project| &project.id))))
            }
            "remove" => {
                let (remover, given) = (self.remover.clone(), removal_of(&values.get(0)));
                Answer::later(async move { Ok(json!(remover.remove(&given, None).await)) })
            }
            "delete" => {
                let (path, given) = (values.text(0), removal_of(&values.get(1)));
                let remover = self.remover.clone();
                Answer::later(async move {
                    let deleting = creation.deletions.track(&path, async |signal| {
                        remover.remove(&given, Some(&signal)).await
                    });
                    Ok(json!(deleting.await))
                })
            }
            "settle" => {
                let path = values.text(0);
                Answer::later(async move {
                    creation.deletions.settle(&path).await;
                    Ok(Value::Null)
                })
            }
            "search" => {
                let input = ProjectSearchEntriesInput {
                    cwd: values.text(0),
                    query: values.text(1),
                    limit: values.get(2),
                };
                let search = self.search.clone();
                Answer::later(async move { Ok(json!(search.search(&input).await?)) })
            }
            "clear" => {
                self.search.clear(exclude().as_deref());
                Answer::Nothing
            }
            other => panic!("no method {other}"),
        }
    }
}

#[test]
fn a_new_project_gets_what_the_last_one_had() {
    replay("projects-made", app, App::call);
}

#[test]
fn an_agent_started_by_hand_finds_the_tools() {
    replay("project-tools", app, App::call);
}

#[test]
fn the_folder_of_a_deleted_project_goes() {
    replay("project-folders-removed", app, App::call);
    replay("newer/project-folders-left", app, App::call);
}

// runs-here: git is made up, in a host that starts nothing.
#[test]
fn finds_the_files_of_a_project() {
    replay("project-entries", app, App::call);
}

/// The recorder's disk has no links and fails no single call. What the original does with both is in its code: only
/// folders and files are kept, and a folder below the first that cannot be read is empty.
#[test]
fn leaves_out_links_and_what_it_cannot_read() {
    let bench = Bench::new();
    let files = json!({ "/app/a.txt": "", "/app/held/b.txt": "", "/app/open/c.txt": "", "/elsewhere/d.txt": "" });
    let git = json!({ "git": { "code": 128 } });
    let app = app(
        &bench,
        serde_json::from_value(json!({ "files": files, "answers": git })).unwrap(),
    );
    app.disk.put_link("/app/linked", "/elsewhere");
    app.disk
        .fail("list", "/app/held", ErrorKind::PermissionDenied);
    app.disk.list_backwards();
    let input = ProjectSearchEntriesInput {
        cwd: "/app".to_owned(),
        query: String::new(),
        limit: 50.into(),
    };
    let found = app.search.search(&input).now_or_never().unwrap().unwrap();
    let paths: Vec<&str> = found
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(paths, ["held", "open", "a.txt", "open/c.txt"]);
}

/// Git is asked about many paths in pieces. What it ignores in an earlier piece is left out too.
// runs-here: git is made up, in a host that starts nothing.
#[test]
fn leaves_out_what_git_ignores_in_each_piece_it_is_asked_about() {
    let bench = Bench::new();
    // 2000 names of this length are more than the 256 KiB that git takes at once.
    let name = |number: usize| format!("{number:04}{}.txt", "x".repeat(200));
    let files: Map<String, Value> = (0..2_000)
        .map(|number| (format!("/app/{}", name(number)), json!("")))
        .collect();
    let git = json!({ "git": { "$by": {
        "rev-parse": { "out": "true\n" },
        "ls-files": { "code": 128 },
        // The second piece has nothing that is ignored.
        "check-ignore": { "$each": [{ "out": format!("{}\0", name(0)) }, { "code": 1 }] },
    } } });
    let app = app(
        &bench,
        serde_json::from_value(json!({ "files": files, "answers": git })).unwrap(),
    );
    let input = ProjectSearchEntriesInput {
        cwd: "/app".to_owned(),
        query: String::new(),
        limit: 1.into(),
    };
    let found = app.search.search(&input).now_or_never().unwrap().unwrap();
    let paths: Vec<&str> = found
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(paths, [name(1)]);
    let events = bench.events();
    let asked = events
        .iter()
        .filter(|event| event.to_string().contains("check-ignore"));
    assert_eq!(asked.count(), 2);
}

/// A folder with more in it than the index holds says that the list is cut, also when what was found fits.
// runs-here: git is made up, in a host that starts nothing.
#[test]
fn says_that_a_folder_with_too_much_in_it_was_not_all_read() {
    let bench = Bench::new();
    // One more than the 25000 that are kept.
    let files: Map<String, Value> = (0..25_001)
        .map(|number| (format!("/app/{number:05}.txt"), json!("")))
        .collect();
    let git = json!({ "git": { "code": 128 } });
    let app = app(
        &bench,
        serde_json::from_value(json!({ "files": files, "answers": git })).unwrap(),
    );
    let input = ProjectSearchEntriesInput {
        cwd: "/app".to_owned(),
        query: "00007".to_owned(),
        limit: 50.into(),
    };
    let found = app.search.search(&input).now_or_never().unwrap().unwrap();
    assert_eq!(found.entries.len(), 1);
    assert!(found.truncated);
}

/// As in `tests/unit/error-reporting-ipc-misc-behavior.test.ts`: only a file that is gone already is no failure.
#[test]
fn reports_a_tool_file_that_stays() {
    let bench = Bench::new();
    let file = "/app/.kangentic/mcp-config.json";
    let app = app(
        &bench,
        serde_json::from_value(json!({ "files": { file: "{}" } })).unwrap(),
    );
    app.disk.fail("remove", file, ErrorKind::ResourceBusy);
    app.tools.sync("p", "/app");
    let tags = json!({ "area": "projects", "step": "mcp_config_remove" });
    let message = format!("EBUSY: resource busy or locked, unlink '{file}'");
    assert_eq!(
        bench.events(),
        [
            json!(["effective-config", "/app"]),
            json!(["report", "handler_step", message, tags, {}]),
        ]
    );
}

/// `checkWritable` of `project-create.ts`: a folder is tried with a file of its own, and one that then stays
/// behind is written to the log. The folder still counts as one that can be written.
#[test]
fn a_write_probe_that_stays_behind_is_logged() {
    let log = Log::listen();
    let bench = Bench::new();
    let app = app(
        &bench,
        serde_json::from_value(json!({ "files": { "/app/a.txt": "" } })).unwrap(),
    );
    let probe = format!("/app/.kangentic/.write-probe.{}", std::process::id());
    app.disk.fail("remove", &probe, ErrorKind::ResourceBusy);
    let overrides: ProjectOpenByPathOverrides =
        serde_json::from_value(json!({ "defaultAgent": "claude" })).unwrap();
    // What comes of the project itself is for the recordings. Only the probe is looked at.
    let registering = app.creation.register_local("/app", Some(&overrides));
    let registered = registering.now_or_never();
    assert!(matches!(registered, Some(Ok(_))), "{registered:?}");
    log.assert_says(&["[PROJECT_OPEN] Could not remove the write probe:"], &[]);
}

/// A project that is added again at its old place waits for the deletion there. Another deletion that ends meanwhile must not
/// make the app forget that one, or it would delete under the new project.
#[test]
fn a_deletion_that_ends_leaves_the_others_to_be_called_off() {
    let deletions = ProjectDeletions::new(Platform::Linux);
    let long = std::pin::pin!(deletions.track("/long", async |signal| signal.cancelled().await));
    let other = std::pin::pin!(async {
        deletions.track("/short", async |_| ()).await;
        deletions.settle("/long").await;
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let first = runtime.block_on(futures_util::future::select(long, other));
    assert!(
        matches!(first, futures_util::future::Either::Left(_)),
        "nobody called the long one off"
    );
}

/// An error cannot be copied. Its class says whether the user can put it right, so each of them needs it, or the failure would be
/// reported as a defect.
#[test]
fn a_deletion_that_fails_is_the_same_failure_for_all_who_wait_and_can_be_tried_again() {
    let deletions = ProjectDeletions::new(Platform::Linux);
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let failing = async move {
        released.await.unwrap();
        Err(Failure::from(UserConfigurationError::new("No.")))
    };
    let mut first = pin!(deletions.once("p", failing));
    let mut second = pin!(deletions.once("p", async { unreachable!("one is under way") }));
    assert!(first.as_mut().now_or_never().is_none());
    assert!(second.as_mut().now_or_never().is_none());
    assert!(deletions.is_deleting("p") && !deletions.is_deleting("other"));

    release.send(()).unwrap();
    for waits in [first.now_or_never(), second.now_or_never()] {
        let error = waits.unwrap().unwrap_err();
        assert_eq!(error.to_string(), "No.");
        let Some(WorkflowError::Shared(shared)) = error.downcast_ref() else {
            panic!("{error:?}");
        };
        let is_the_users =
            matches!(&**shared, WorkflowError::App(error) if error.is::<UserConfigurationError>());
        assert!(is_the_users, "{shared:?}");
    }
    assert!(!deletions.is_deleting("p"));
}

/// Else nobody could open the project again.
#[test]
fn a_deletion_that_nobody_waits_for_any_more_is_over() {
    let deletions = ProjectDeletions::new(Platform::Linux);
    let mut waits = Box::pin(deletions.once("p", std::future::pending()));
    assert!(waits.as_mut().now_or_never().is_none());
    assert!(deletions.is_deleting("p"));
    drop(waits);
    assert!(!deletions.is_deleting("p"));
}
