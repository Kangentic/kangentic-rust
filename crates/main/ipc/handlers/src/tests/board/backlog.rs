//! `fixtures/record/backlog.ts`

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::error::Error;
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, LocalBoxFuture};
use indexmap::IndexMap;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_automations::AbortSignal;
use kangentic_boards_registry::board_registry::BoardRegistry;
use kangentic_boards_registry::boards::own_url_parsers;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::Clock;
use kangentic_boards_shared::shared::adapter::{
    AdapterStatus, BoardAdapter, DownloadedAttachment, Downloads, FindImported, PreparedSource,
    PrerequisiteResult, SourceProject, Supported,
};
use kangentic_boards_shared::shared::source_store::ProjectOverrides;
use kangentic_database::{Stamps, SystemStamps, global_in_memory};
use kangentic_db_repositories::{
    BacklogRepository, DevPortListeners, DevPortRepository, TaskRepository, WorkflowHomeLinks,
};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::SpawnRequest;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::app::OpenProject;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    ExternalSource, FileAttachmentRef, ImportCheckCliResult, ImportExecuteInputIssue,
    ImportFetchInput, ImportFetchResult, OrUnknown, Task, ipc,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Databases;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{announcer_of, quiet_when_nothing, said, sender, soon};
use crate::app::Failure;
use crate::backlog::outside::{
    ImportedIds, IssueServers, OnProgress, PendingDeliveries, PromotedPullRequests, PromotedStart,
    PromotedStarts, TaskEnds, WorkflowOfTask,
};
use crate::backlog::{BacklogMessages, ImportParts, Promotions, with_source_task_label};
use crate::register_all::messages as handlers;
use crate::tasks::task_lifecycle_lock::TaskLifecycleLocks;
use crate::tests::ask::{One, Said, ask, named};
use crate::tests::bench::{Answer, Bench, Values, replay};
use crate::tests::cases;
use crate::tests::disk::Disk;
use crate::tests::settings::{self, call as settings_call};
use crate::tests::world::{FakeApp, World};
use kangentic_port_fixtures::Log;

type Waiting = LocalBoxFuture<'static, Result<Value, Failure>>;

thread_local! {
    /// The app of the case that this thread replays, for the parts that have to be `Send`.
    static APP: RefCell<Option<Rc<FakeApp>>> = const { RefCell::new(None) };
    static WAITING: RefCell<Vec<Waiting>> = const { RefCell::new(Vec::new()) };
}

fn fake() -> Rc<FakeApp> {
    APP.with_borrow(|app| app.clone().unwrap())
}

/// Asks the app when it is first waited for, and not before.
fn asked(name: &'static str, values: Value) -> BoxFuture<'static, Result<Value, BoardError>> {
    let (mut values, mut place) = (Some(values), 0);
    Box::pin(poll_fn(move |context| {
        if let Some(values) = values.take() {
            let answer = fake().later(name, values);
            place = WAITING.with_borrow_mut(|waiting| {
                waiting.push(answer);
                waiting.len() - 1
            });
        }
        let answer = WAITING.with_borrow_mut(|waiting| waiting[place].poll_unpin(context));
        answer.map_err(|error| BoardError::Other(error.to_string()))
    }))
}

/// What a board of a recording can do.
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Able {
    stub: bool,
    typed: bool,
    hydrates: bool,
    lists: bool,
    files: bool,
    prepares: bool,
    resolves: bool,
}

struct FakeBoard {
    source: ExternalSource,
    able: Able,
}

fn downloads(answer: &Value) -> Downloads {
    let files = answer["attachments"].as_array().into_iter().flatten();
    let text = |file: &Value, name: &str| file[name].as_str().unwrap().to_owned();
    Downloads {
        attachments: files
            .map(|file| DownloadedAttachment {
                filename: text(file, "filename"),
                data: text(file, "data"),
                media_type: text(file, "mediaType"),
                size_bytes: serde_json::from_value(file["sizeBytes"].clone()).unwrap(),
                source_url: text(file, "sourceUrl"),
            })
            .collect(),
        skipped_count: serde_json::from_value::<Option<_>>(answer["skippedCount"].clone())
            .unwrap()
            .unwrap_or_default(),
    }
}

fn path_of(project: Option<&SourceProject>) -> Option<&str> {
    project.map(|project| &*project.path)
}

#[async_trait]
impl BoardAdapter for FakeBoard {
    fn id(&self) -> ExternalSource {
        self.source
    }

    fn display_name(&self) -> &'static str {
        "Sample"
    }

    fn icon(&self) -> &'static str {
        "box"
    }

    fn status(&self) -> AdapterStatus {
        if self.able.stub {
            AdapterStatus::Stub
        } else {
            AdapterStatus::Stable
        }
    }

    fn work_item_type_is_item_type(&self) -> bool {
        self.able.typed
    }

    async fn check_prerequisites(&self, _: Option<&str>) -> Result<PrerequisiteResult, BoardError> {
        unreachable!()
    }

    async fn check_cli(
        &self,
        repository: Option<&str>,
        _: Option<&SourceProject>,
    ) -> Result<ImportCheckCliResult, BoardError> {
        let checked = asked("check", json!([self.source, repository])).await?;
        Ok(serde_json::from_value(checked).unwrap())
    }

    fn prepare_source<'call>(
        &'call self,
        repository: &'call str,
        project: Option<&'call SourceProject>,
    ) -> Supported<'call, PreparedSource> {
        let preparing = asked("prepare", json!([repository, path_of(project)]));
        let prepared = async move {
            let prepared = preparing.await?;
            let text = |name: &str| prepared[name].as_str().map(str::to_owned);
            Ok(PreparedSource {
                label: text("label").unwrap(),
                repository: text("repository"),
                scope_kind: serde_json::from_value(prepared["scopeKind"].clone()).unwrap(),
                host: text("host"),
            })
        };
        self.able.prepares.then(|| prepared.boxed())
    }

    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        let page = asked("fetch", json!([input.repository, input, path_of(project)])).await?;
        if let Some(finds) = page.get("finds") {
            let ids: Vec<String> = serde_json::from_value(finds.clone()).unwrap();
            let found = find_already_imported(input.source.known().unwrap(), &ids)?;
            let mut found: Vec<String> = found.into_iter().collect();
            found.sort();
            fake().bench.log(json!(["found", found]));
        }
        Ok(serde_json::from_value(page).unwrap())
    }

    fn hydrate_for_import<'call>(
        &'call self,
        repository: &'call str,
        mut issues: Vec<ImportExecuteInputIssue>,
    ) -> Supported<'call, Vec<ImportExecuteInputIssue>> {
        let ids: Vec<&str> = issues.iter().map(|issue| &*issue.external_id).collect();
        let completing = asked("hydrate", json!([repository, ids]));
        let completed = async move {
            let more = completing.await?;
            for issue in &mut issues {
                issue.body.push_str(more.as_str().unwrap());
            }
            Ok(issues)
        };
        self.able.hydrates.then(|| completed.boxed())
    }

    fn list_external_ids<'call>(
        &'call self,
        source: ExternalSource,
        repository: &'call str,
        project: Option<&'call SourceProject>,
    ) -> Supported<'call, Vec<String>> {
        let listing = asked("list-ids", json!([repository, source, path_of(project)]));
        let listed = async move { Ok(serde_json::from_value(listing.await?).unwrap()) };
        self.able.lists.then(|| listed.boxed())
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        Ok(downloads(&asked("images", json!([markdown_body])).await?))
    }

    fn download_file_attachments<'call>(
        &'call self,
        attachments: &'call [FileAttachmentRef],
    ) -> Supported<'call, Downloads> {
        let urls: Vec<&str> = attachments.iter().map(|file| &*file.url).collect();
        let downloading = asked("files", json!([urls.join(" ")]));
        let downloaded = async move { Ok(downloads(&downloading.await?)) };
        self.able.files.then(|| downloaded.boxed())
    }

    fn resolve_label<'call>(
        &'call self,
        repository: &'call str,
    ) -> Supported<'call, Option<String>> {
        let resolving = asked("resolve", json!([repository]));
        let resolved = async move { Ok(serde_json::from_value(resolving.await?).unwrap()) };
        self.able.resolves.then(|| resolved.boxed())
    }
}

/// The app of this thread, where a part has to be `Send` and `Sync`.
struct OfThisThread;

impl Clock for OfThisThread {
    fn now_ms(&self) -> i64 {
        let now: Timestamp = fake().bench.now().parse().unwrap();
        now.as_millisecond()
    }

    fn zone(&self) -> TimeZone {
        TimeZone::UTC
    }
}

impl ImportedIds for OfThisThread {
    fn find(
        &self,
        project_id: &str,
        source: ExternalSource,
        ids: &[String],
        repository: &str,
    ) -> Result<HashSet<String>, BoardError> {
        let fake = fake();
        let closed = || BoardError::Other(WorkflowError::DatabaseClosed.to_string());
        let database = Databases::open(&*fake, project_id).ok_or_else(closed)?;
        let backlog = BacklogRepository::new(&database, &*fake.bench);
        let found = backlog.find_by_external_ids(source.as_str(), ids, Some(repository));
        Ok(found.unwrap().into_iter().collect())
    }
}

/// The port gives a source an id that nobody can guess, so a new one is only called new.
fn tidy(mut source: Value) -> Value {
    if source["id"].as_str().is_some_and(|id| id.len() == 36) {
        source["id"] = json!("new");
    }
    source
}

fn tidy_all(sources: &Value) -> Value {
    let sources = sources.as_array().into_iter().flatten();
    sources.cloned().map(tidy).collect()
}

impl ProjectOverrides for OfThisThread {
    fn load(&self, project_path: &str) -> Option<Map<String, Value>> {
        let all: Map<String, Value> = fake().quiet("overrides", "")?;
        all.get(project_path)?.as_object().cloned()
    }

    fn save(&self, project_path: &str, overrides: Map<String, Value>) -> bool {
        let fake = fake();
        let mut shown = overrides.clone();
        if let Some(sources) = shown.get_mut("importSources") {
            *sources = tidy_all(sources);
        }
        fake.tell::<()>("save-overrides", json!([project_path, shown]));
        let mut all: Map<String, Value> = fake.quiet("overrides", "").unwrap_or_default();
        all.insert(project_path.to_owned(), overrides.into());
        fake.now_answers("overrides", all.into());
        true
    }
}

impl IssueServers for FakeApp {
    fn known(&self) -> IssueLinkServers {
        IssueLinkServers {
            gitlab: self.quiet("servers", "").unwrap_or_default(),
        }
    }

    fn ready(&self) -> LocalBoxFuture<'static, IssueLinkServers> {
        let (ready, servers) = (self.later("ready-servers", json!([])), self.known());
        Box::pin(async move {
            ready.await.unwrap();
            servers
        })
    }
}

/// A step that is told to stop does so when it would have ended.
async fn step(done: Waiting, signal: AbortSignal) -> Result<(), Failure> {
    match done.await {
        Err(error) if error.to_string() != "aborted" => Err(error),
        Ok(_) if !signal.is_aborted() => Ok(()),
        _ => Err(AbortError.into()),
    }
}

/// The steps of a start write to the log and to their task, so they have the app itself.
struct Starts(Rc<FakeApp>);

impl PromotedStarts for Starts {
    fn progress(&self, task_id: &str) -> OnProgress {
        let (fake, task_id) = (self.0.clone(), task_id.to_owned());
        Rc::new(move |phase| fake.tell("progress", json!([task_id, phase])))
    }

    fn clear_progress(&self, task_id: &str) {
        self.0.tell("clear-progress", json!([task_id]))
    }

    fn worktree(&self, start: &PromotedStart) -> LocalBoxFuture<'static, Result<(), Failure>> {
        (start.on_progress)("worktree...");
        let asked = json!([start.task.borrow().id, start.project_path, start.project_id]);
        let made = step(self.0.later("worktree", asked), start.signal.clone());
        let task = start.task.clone();
        Box::pin(async move {
            made.await?;
            let folder = format!("/w/{}", task.borrow().display_id);
            task.borrow_mut().worktree_path = Some(folder);
            Ok(())
        })
    }

    fn checkout(&self, start: &PromotedStart) -> LocalBoxFuture<'static, Result<(), Failure>> {
        (start.on_progress)("checkout...");
        let task = start.task.borrow();
        let asked = json!([
            task.id,
            task.worktree_path,
            start.project_path,
            start.project_id
        ]);
        let checked_out = self.0.later("checkout", asked);
        Box::pin(step(checked_out, start.signal.clone()))
    }

    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let task = &request.task;
        let asked = json!([
            task.id,
            task.worktree_path,
            request.from_swimlane_id.as_deref().unwrap_or("*"),
            request.to_lane.id,
            request.project_path,
            request.project_id
        ]);
        Box::pin(step(self.0.later("spawn", asked), request.signal))
    }

    fn blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
    ) {
        let asked = json!([task.id, step.as_str(), error.to_string(), project_id]);
        self.0.tell("blocked", asked)
    }
}

impl PromotedPullRequests for FakeApp {
    fn link(
        &self,
        _: &str,
        task_id: &str,
        external_url: &str,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let linked = self.later("link", json!([task_id, external_url, project_path]));
        Box::pin(async move { Ok(!linked.await?.is_null()) })
    }

    fn read(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let read = self.later("read-pr", json!([project_id, task_id]));
        Box::pin(async move { read.await.map(drop) })
    }
}

impl TaskEnds for FakeApp {
    fn end_sessions(&self, task_id: &str) -> LocalBoxFuture<'static, ()> {
        let ended = self.later("end-sessions", json!([task_id]));
        Box::pin(async move { ended.await.map(drop).unwrap() })
    }

    fn clean_up(
        &self,
        task: &Task,
        project_id: &str,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let cleaned = self.later("clean-up", json!([task.id, project_id, project_path]));
        Box::pin(async move { cleaned.await.map(drop) })
    }

    /// No task of a recording has a dev port or a home in another project.
    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<(), Failure> {
        let (listeners, global) = (
            DevPortListeners::default(),
            global_in_memory(&SystemStamps).unwrap(),
        );
        let ports = DevPortRepository::new(&global, &*self.bench, &listeners, self);
        let tasks = TaskRepository::new(database, &*self.bench);
        Ok(tasks.delete(task_id, ports, &WorkflowHomeLinks::default())?)
    }

    fn remove_artifacts(&self, project_path: &str, task_id: &str) -> LocalBoxFuture<'static, ()> {
        let removed = self.later("remove-artifacts", json!([project_path, task_id]));
        Box::pin(async move { removed.await.map(drop).unwrap() })
    }
}

impl WorkflowOfTask for FakeApp {
    fn title(&self, task: &Task, _: &str) -> Option<String> {
        self.quiet("workflow", &task.id)
    }
}

impl PendingDeliveries for FakeApp {
    fn supersede(&self, task_id: &str) {
        self.tell("supersede", json!([task_id]))
    }
}

/// The project of the main window, until the user opens another.
struct Shown {
    first: Rc<FakeApp>,
    is_left: Cell<bool>,
}

impl OpenProject for Shown {
    fn id(&self) -> Option<String> {
        if self.is_left.get() {
            Some("q".to_owned())
        } else {
            self.first.id()
        }
    }

    fn path(&self) -> Option<String> {
        if self.is_left.get() {
            Some("/q".to_owned())
        } else {
            self.first.path()
        }
    }

    fn close(&self) {
        OpenProject::close(&*self.first);
    }
}

struct App {
    settings: settings::App,
    shown: Rc<Shown>,
    disk: Rc<Disk>,
    messages: BacklogMessages,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let settings = settings::app(bench, world);
    let fake = &settings.fake;
    WAITING.with_borrow_mut(Vec::clear);
    APP.set(Some(fake.clone()));
    let disk = Rc::new(Disk::default());
    let mut repos = fake.repos();
    repos.attachment_files = disk.clone();
    let shown = Rc::new(Shown {
        first: fake.clone(),
        is_left: Cell::new(false),
    });
    repos.open = shown.clone();
    let mut boards = BoardRegistry::new(Box::new(|feature| {
        self::fake().tell("feature", json!([feature]))
    }));
    let listed: IndexMap<ExternalSource, Able> = fake.quiet("boards", "").unwrap_or_default();
    for (source, able) in listed {
        boards
            .register(Arc::new(FakeBoard { source, able }))
            .unwrap();
    }
    let messages = BacklogMessages {
        repos,
        announcer: announcer_of(fake),
        opener: fake.clone(),
        locks: settings.locks.clone(),
        promotions: Promotions::default(),
        starts: Rc::new(Starts(fake.clone())),
        ends: fake.clone(),
        pull_requests: fake.clone(),
        window: fake.clone(),
        push_log: fake.clone(),
        workflows: fake.clone(),
        typed_messages: fake.clone(),
        deliveries: fake.clone(),
        servers: fake.clone(),
        background: bench.clone(),
        import: ImportParts {
            boards: Arc::new(boards),
            parsers: Arc::new(own_url_parsers()),
            overrides: Arc::new(OfThisThread),
            clock: Arc::new(OfThisThread),
            imported: Arc::new(OfThisThread),
            settings: fake.clone(),
        },
        reconciles: TaskLifecycleLocks::default(),
    };
    App {
        disk,
        shown,
        messages,
        settings,
    }
}

/// The message through its handler. `None` for what a window cannot send, and for one that no page is named for.
fn sent(messages: &BacklogMessages, values: &Values<'_>) -> Option<Answer> {
    let id: &[(&str, usize)] = &[("id", 2)];
    let input: &[(&str, usize)] = &[("input", 2)];
    let name = values.text(0);
    let names = match &*name {
        ipc::BACKLOG_LIST | ipc::BACKLOG_IMPORT_SOURCES_LIST => &[][..],
        ipc::BACKLOG_CREATE
        | ipc::BACKLOG_UPDATE
        | ipc::BACKLOG_PROMOTE
        | ipc::BACKLOG_ATTACHMENT_ADD
        | ipc::BACKLOG_IMPORT_GET_CACHED
        | ipc::BACKLOG_IMPORT_RECONCILE
        | ipc::BACKLOG_IMPORT_EXECUTE
        | ipc::BACKLOG_IMPORT_SOURCES_ADD
        | ipc::BACKLOG_IMPORT_SOURCES_UPDATE => input,
        ipc::BACKLOG_DELETE
        | ipc::BACKLOG_ATTACHMENT_REMOVE
        | ipc::BACKLOG_ATTACHMENT_GET_DATA_URL
        | ipc::BACKLOG_ATTACHMENT_OPEN
        | ipc::BACKLOG_IMPORT_SOURCES_REMOVE => id,
        ipc::BACKLOG_REORDER => &[("ids", 2), ("movedId", 3)][..],
        ipc::BACKLOG_BULK_DELETE => &[("ids", 2)][..],
        ipc::BACKLOG_DEMOTE => &[("input", 2), ("projectId", 3)][..],
        ipc::BACKLOG_RENAME_LABEL => &[("oldName", 2), ("newName", 3)][..],
        ipc::BACKLOG_DELETE_LABEL => &[("name", 2)][..],
        ipc::BACKLOG_REMAP_PRIORITIES => &[("mapping", 2)][..],
        ipc::BACKLOG_ATTACHMENT_LIST => &[("backlogTaskId", 2)][..],
        ipc::BACKLOG_IMPORT_CHECK_CLI => &[("source", 2), ("repository", 3)][..],
        _ => return None,
    };
    let page = match &*name {
        ipc::BACKLOG_DEMOTE => values.get::<Option<u32>>(1)?,
        _ => 1,
    };
    let part = Rc::new(messages.clone());
    let register = |to: &mut One| handlers::backlog(to, &part);
    let said = ask(register, page, &name, named(values, names))?;
    let now = |said: Said| said.now_or_never().unwrap();
    Some(match &*name {
        ipc::BACKLOG_DEMOTE
        | ipc::BACKLOG_ATTACHMENT_OPEN
        | ipc::BACKLOG_IMPORT_CHECK_CLI
        | ipc::BACKLOG_IMPORT_RECONCILE
        | ipc::BACKLOG_IMPORT_EXECUTE => Answer::later(said),
        ipc::BACKLOG_IMPORT_SOURCES_ADD => Answer::later(async { Ok(tidy(said.await?)) }),
        ipc::BACKLOG_IMPORT_SOURCES_UPDATE => Answer::Now(now(said).map(tidy)),
        ipc::BACKLOG_IMPORT_SOURCES_LIST => {
            Answer::Now(now(said).map(|sources| tidy_all(&sources)))
        }
        _ => Answer::Now(now(said)),
    })
}

/// A message, as `register-all` connects them. The first value is its name and the second the page that sent it.
fn message(messages: &BacklogMessages, values: &Values<'_>) -> Answer {
    if let Some(answer) = sent(messages, values) {
        return answer;
    }
    let (this, first) = (messages.clone(), || values.text(2));
    let optional = |index: usize| values.get::<Option<String>>(index);
    match &*values.text(0) {
        ipc::BACKLOG_LIST => said(messages.list()),
        ipc::BACKLOG_CREATE => said(messages.create(values.get(2))),
        ipc::BACKLOG_UPDATE => said(messages.update(values.get(2))),
        ipc::BACKLOG_DELETE => said(messages.delete(&first())),
        ipc::BACKLOG_REORDER => {
            let moved: Option<Value> = values.get(3);
            let moved_id = moved.as_ref().and_then(Value::as_str);
            said(messages.reorder(&values.get::<Vec<_>>(2), moved_id))
        }
        ipc::BACKLOG_BULK_DELETE => said(messages.bulk_delete(&values.get::<Vec<_>>(2))),
        ipc::BACKLOG_PROMOTE => said(messages.promote(&values.get(2))),
        ipc::BACKLOG_DEMOTE => {
            let (page, input, project_id) = (sender(values.get(1)), values.get(2), optional(3));
            soon(async move { this.demote(page, &input, project_id.as_deref()).await })
        }
        ipc::BACKLOG_RENAME_LABEL => said(messages.rename_label(&first(), &values.text(3))),
        ipc::BACKLOG_DELETE_LABEL => said(messages.delete_label(&first())),
        ipc::BACKLOG_REMAP_PRIORITIES => said(messages.remap_priorities(&values.get(2))),
        ipc::BACKLOG_ATTACHMENT_LIST => said(messages.list_attachments(&first())),
        ipc::BACKLOG_ATTACHMENT_ADD => said(messages.add_attachment(&values.get(2))),
        ipc::BACKLOG_ATTACHMENT_REMOVE => said(messages.remove_attachment(&first())),
        ipc::BACKLOG_ATTACHMENT_GET_DATA_URL => said(messages.attachment_data_url(&first())),
        ipc::BACKLOG_ATTACHMENT_OPEN => {
            let id = first();
            soon(async move { this.open_attachment(&id).await })
        }
        ipc::BACKLOG_IMPORT_CHECK_CLI => {
            let (source, repository): (OrUnknown<_>, _) = (values.get(2), optional(3));
            soon(async move { this.check_import(&source, repository.as_deref()).await })
        }
        ipc::BACKLOG_IMPORT_GET_CACHED => said(messages.cached_issues(&values.get(2))),
        ipc::BACKLOG_IMPORT_RECONCILE => {
            let input = values.get(2);
            soon(async move { this.reconcile_issues(&input).await })
        }
        ipc::BACKLOG_IMPORT_EXECUTE => {
            let input = values.get(2);
            soon(async move { this.import_issues(input).await })
        }
        ipc::BACKLOG_IMPORT_SOURCES_LIST => said(
            messages
                .list_sources()
                .map(|sources| tidy_all(&json!(sources))),
        ),
        ipc::BACKLOG_IMPORT_SOURCES_ADD => {
            let input = values.get(2);
            soon(async move { Ok(tidy(json!(this.add_source(&input).await?))) })
        }
        ipc::BACKLOG_IMPORT_SOURCES_REMOVE => said(messages.remove_source(&first())),
        ipc::BACKLOG_IMPORT_SOURCES_UPDATE => {
            let updated = messages.update_source(&values.get(2));
            said(updated.map(|source| tidy(json!(source))))
        }
        other => unreachable!("{other}"),
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let files = || app.disk.0.borrow_mut();
    match method {
        "do" => return quiet_when_nothing(message(&app.messages, values)),
        "files" => return Answer::Now(Ok(app.disk.contents())),
        "drop" => files().remove(&values.text(0)),
        "put" => files().insert(values.text(0), values.text(1).into_bytes()),
        "leave" => {
            app.shown.is_left.set(true);
            None
        }
        "large" => {
            let input = json!({
                "backlog_task_id": "i", "filename": "large.bin", "data": "A".repeat(values.get(0)), "media_type": "image/png",
            });
            return said(
                app.messages
                    .add_attachment(&serde_json::from_value(input).unwrap()),
            );
        }
        _ => return settings_call(&app.settings, method, values),
    };
    Answer::Nothing
}

#[test]
fn items_are_made_changed_moved_and_deleted() {
    replay("backlog-messages", app, call);
}

#[test]
fn files_are_attached_to_an_item() {
    replay("backlog-attachments", app, call);
}

#[test]
fn items_become_tasks_and_their_agents_start() {
    replay("backlog-promotes", app, call);
}

#[test]
fn a_task_goes_back_to_the_backlog() {
    replay("backlog-demotes", app, call);
}

#[test]
fn the_issues_of_a_service_are_kept_up_to_date() {
    replay("import-fetches", app, call);
}

#[test]
fn issues_become_items() {
    replay("import-items", app, call);
}

/// An issue imported without its comments or files says why in the log, since the item looks complete.
#[test]
fn an_import_that_goes_on_without_the_detail_is_in_the_log() {
    let log = Log::listen();
    replay("import-items", app, call);
    let line = "hydrate step failed; importing without deferred detail";
    log.assert_says(&["WARN", line, "No answer"], &[]);
}

/// A start that a move called off is in the log, so that a card without an agent can be explained.
#[test]
fn a_promotion_that_was_called_off_is_in_the_log() {
    let log = Log::listen();
    replay("backlog-promotes", app, call);
    log.assert_says(&["Aborted promotion for task"], &[]);
}

#[test]
fn sources_are_saved_with_a_project() {
    replay("import-sources", app, call);
}

#[test]
fn an_item_has_the_label_of_its_source_once() {
    for case in cases("source-labels") {
        let label: Option<String> = case.argument(1);
        case.assert_returns(&with_source_task_label(case.argument(0), label.as_deref()));
    }
}
