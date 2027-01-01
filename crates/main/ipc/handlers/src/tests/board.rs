//! `fixtures/record/board.ts`

pub(super) mod backlog;
pub(super) mod files;

use std::future::ready;
use std::rc::Rc;
use std::sync::Arc;

use crate::attachment_open::OpenableAttachment;
use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_launch::board_prompts::RawPromptEntries;
use kangentic_config::config::Values as FileValues;
use kangentic_core_link::Request;
use kangentic_ipc_task_lifecycle::projects::project_create::ProjectOverrides;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{SenderPage, TaskWriteAnnouncer};
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_types::{
    AttachmentsAddInput, AutomationRunAgainResult, BoardConfigSetShortcutsTarget, BoardPromptEntry,
    BoardPromptScope, ShortcutConfig, ipc,
};
use serde::Serialize;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::disk::Disk;
use super::settings::{self, call as settings_call};
use super::world::{FakeApp, World};
use crate::app::{Failure, Windows};
use crate::attachments::AttachmentOpener;
use crate::board::{
    AutomationReruns, BoardFiles, BoardMessages, FileFailure, FileWork, PlanApprovals,
};
use crate::register_all::messages::{self, Answering, Answers};

impl FakeApp {
    fn ask_files(&self, name: &str, values: Value) -> Result<Value, FileFailure> {
        self.ask(name, values)
            .map_err(|failure| failure.to_string().into())
    }
}

impl BoardFiles for FakeApp {
    fn apart(&self, work: FileWork) -> LocalBoxFuture<'static, ()> {
        work(self);
        Box::pin(ready(()))
    }

    fn exists(&self) -> bool {
        self.tell::<Option<bool>>("exists", json!([]))
            .unwrap_or_default()
    }

    fn export(&self) {
        self.tell("export", json!([]))
    }

    fn apply_file_change(
        &self,
        project_id: &str,
        project_path: &str,
    ) -> Result<Vec<String>, FileFailure> {
        let warnings = self.ask_files("apply-file", json!([project_id, project_path]))?;
        Ok(serde_json::from_value::<Option<_>>(warnings)?.unwrap_or_default())
    }

    fn last_warnings(&self, project_id: &str) -> Vec<String> {
        let warnings = self.tell::<Option<_>>("last-warnings", json!([project_id]));
        warnings.unwrap_or_default()
    }

    fn profiles(&self, project_path: Option<&str>) -> Vec<FileValues> {
        let profiles = self.tell::<Option<_>>("profiles", json!([project_path]));
        profiles.unwrap_or_default()
    }

    fn set_profiles(
        &self,
        profiles: Vec<FileValues>,
        project_path: Option<&str>,
    ) -> Result<(), FileFailure> {
        let asked = json!([project_path, profiles]);
        self.ask_files("set-profiles", asked).map(drop)
    }

    fn prune_deleted_column(&self, column: DeletedColumn) {
        assert!(column.board_column_ids.contains(&column.id));
        self.tell("prune", json!([column.id, column.name]))
    }

    fn remove_local_column(&self, project_id: &str, project_path: &str, column_id: &str) {
        self.tell(
            "remove-local-column",
            json!([project_id, project_path, column_id]),
        )
    }

    fn shortcuts(&self) -> Vec<FileValues> {
        let shortcuts = self.tell::<Option<_>>("shortcuts", json!([]));
        shortcuts.unwrap_or_default()
    }

    fn set_shortcuts(
        &self,
        shortcuts: &[ShortcutConfig],
        target: BoardConfigSetShortcutsTarget,
    ) -> Result<(), FileFailure> {
        self.ask_files("set-shortcuts", json!([target, shortcuts]))
            .map(drop)
    }

    fn prompt_entries(&self, project_path: &str) -> RawPromptEntries {
        let entries: Value = self.tell("prompt-entries", json!([project_path]));
        let list = |name: &str| entries.get(name).cloned().unwrap_or_else(|| json!([]));
        RawPromptEntries {
            team: list("team"),
            local: list("local"),
        }
    }

    fn set_prompts(
        &self,
        entries: &[BoardPromptEntry],
        scope: BoardPromptScope,
        project_path: &str,
    ) -> Result<(), FileFailure> {
        let target = match scope {
            BoardPromptScope::Team => "team",
            BoardPromptScope::Personal => "local",
        };
        let asked = json!([target, project_path, entries]);
        self.ask_files("set-prompts", asked).map(drop)
    }

    fn set_default_base_branch(&self, branch: &str) -> Result<(), FileFailure> {
        self.ask_files("set-branch", json!([branch])).map(drop)
    }

    fn set_stop_script(&self, project_path: &str, script: Option<&str>) -> Result<(), FileFailure> {
        self.ask_files("set-stop-script", json!([project_path, script]))
            .map(drop)
    }

    /// Not in the list of what was asked, because the recordings are of a version without it.
    fn catch_up<'a>(
        &'a self,
        project_id: &'a str,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), FileFailure>> {
        let caught_up = self.look("catch-up", project_id).map(drop);
        Box::pin(ready(
            caught_up.map_err(|failure| failure.to_string().into()),
        ))
    }

    fn write_back(&self) {
        self.tell("write-back", json!([]))
    }

    fn write_back_for_project(&self, project_id: &str, project_path: &str) {
        self.tell("write-back-for", json!([project_id, project_path]))
    }
}

/// A project with no settings of its own, as the recorder has it. The prompts an earlier version kept there are
/// compared where they are read, in `agent-launch`.
struct NoSettings;

impl ProjectOverrides for NoSettings {
    fn load(&self, _project_path: &str) -> Option<FileValues> {
        None
    }

    fn save(&self, _project_path: &str, _settings: FileValues) {}

    fn defaults(&self) -> FileValues {
        FileValues::new()
    }
}

impl PlanApprovals for FakeApp {
    fn refresh(&self, project_id: Option<&str>) {
        self.tell("plan-approvals", json!([project_id]))
    }
}

impl AutomationReruns for FakeApp {
    fn run(
        &self,
        project_id: &str,
        task_id: &str,
        automation_id: &str,
    ) -> LocalBoxFuture<'static, Result<AutomationRunAgainResult, Failure>> {
        let ran = self.later("run-again", json!([project_id, task_id, automation_id]));
        Box::pin(async move { Ok(serde_json::from_value(ran.await?)?) })
    }
}

impl AttachmentOpener for FakeApp {
    fn open(
        &self,
        attachment: OpenableAttachment<'_>,
    ) -> LocalBoxFuture<'static, Result<String, Failure>> {
        let asked = json!([attachment.id, attachment.filename, attachment.file_path]);
        let opened = self.later("open-attachment", asked);
        Box::pin(async move {
            Ok(serde_json::from_value::<Option<_>>(opened.await?)?.unwrap_or_default())
        })
    }
}

impl Windows for FakeApp {
    fn broadcast(&self, channel: &str, values: &[Value]) {
        let asked = std::iter::once(json!(channel)).chain(values.iter().cloned());
        self.tell("broadcast", asked.collect())
    }
}

pub(super) fn announcer_of(fake: &Rc<FakeApp>) -> TaskWriteAnnouncer {
    TaskWriteAnnouncer {
        window: fake.clone(),
        board_events: fake.clone(),
        app: fake.clone(),
        reports: fake.clone(),
    }
}

struct App {
    settings: settings::App,
    disk: Rc<Disk>,
    messages: BoardMessages,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let settings = settings::app(bench, world);
    let fake = &settings.fake;
    let disk = Rc::new(Disk::default());
    let mut repos = fake.repos();
    repos.attachment_files = disk.clone();
    let messages = BoardMessages {
        repos,
        announcer: announcer_of(fake),
        opener: fake.clone(),
        files: fake.clone(),
        settings: Arc::new(NoSettings),
        propagation: settings.propagation.clone(),
        plan_approvals: fake.clone(),
        reruns: fake.clone(),
        windows: fake.clone(),
    };
    App {
        disk,
        messages,
        settings,
    }
}

/// What a message answers.
pub(super) fn said(result: Result<impl Serialize, Failure>) -> Answer {
    Answer::Now(result.map(|value| json!(value)))
}

/// The same for one that waits only for the board's files, which are there at once here.
fn at_once(work: impl Future<Output = Result<impl Serialize, Failure>>) -> Answer {
    said(work.now_or_never().unwrap())
}

/// What a message answers that is waited for.
pub(super) fn soon<Value: Serialize>(
    work: impl Future<Output = Result<Value, Failure>> + 'static,
) -> Answer {
    Answer::later(async move { Ok(json!(work.await?)) })
}

/// The page that sent a message.
pub(super) fn sender(page: Option<u32>) -> Option<SenderPage> {
    page.map(|id| SenderPage {
        id,
        is_destroyed: false,
    })
}

/// A message, as `register-all` connects them. The first value is its name and the second the page that sent it.
fn message(messages: &BoardMessages, values: &Values<'_>) -> Answer {
    let page = || sender(values.get(1));
    let optional = |index: usize| values.get::<Option<String>>(index);
    let (first, second) = (|| values.text(2), || optional(3));
    match &*values.text(0) {
        ipc::ATTACHMENT_LIST => said(messages.list_attachments(&first())),
        ipc::ATTACHMENT_ADD => said(messages.add_attachment(page(), &values.get(2))),
        ipc::ATTACHMENT_REMOVE => said(messages.remove_attachment(page(), &first())),
        ipc::ATTACHMENT_GET_DATA_URL => said(messages.attachment_data_url(&first())),
        ipc::ATTACHMENT_OPEN => {
            let (messages, id) = (messages.clone(), first());
            soon(async move { messages.open_attachment(&id).await })
        }
        ipc::SWIMLANE_LIST => said(messages.list_columns(optional(2).as_deref())),
        ipc::SWIMLANE_CREATE => said(messages.create_column(values.get(2), second().as_deref())),
        ipc::SWIMLANE_UPDATE => said(messages.update_column(values.get(2), second().as_deref())),
        ipc::SWIMLANE_DELETE => at_once(messages.delete_column(&first(), second().as_deref())),
        ipc::SWIMLANE_REORDER => said(messages.reorder_columns(values.get(2), second().as_deref())),
        ipc::AUTOMATION_LIST => said(messages.list_automations(optional(2).as_deref())),
        ipc::AUTOMATION_REPLACE_FOR_COLUMN => {
            let rows: Vec<_> = values.get(3);
            at_once(messages.replace_automations(&first(), &rows, optional(4).as_deref()))
        }
        ipc::AUTOMATION_RUNS_FOR_TASK => {
            said(messages.automation_runs(&first(), second().as_deref()))
        }
        ipc::AUTOMATION_RUN_AGAIN => {
            let (messages, id, task_id, project_id) =
                (messages.clone(), first(), values.text(3), optional(4));
            soon(async move {
                let ran = messages.run_automation_again(&id, &task_id, project_id.as_deref());
                ran.await
            })
        }
        ipc::BOARD_CONFIG_EXISTS => at_once(messages.has_board_file()),
        ipc::BOARD_CONFIG_EXPORT => {
            messages
                .export_board_file()
                .now_or_never()
                .unwrap()
                .unwrap();
            Answer::Nothing
        }
        ipc::BOARD_CONFIG_APPLY => at_once(messages.apply_board_file(&first())),
        ipc::BOARD_CONFIG_GET_LAST_WARNINGS => said(Ok(messages.last_warnings(&first()))),
        ipc::BOARD_CONFIG_GET_BOARD_PROFILES => {
            at_once(messages.board_profiles(optional(2).as_deref()))
        }
        ipc::BOARD_CONFIG_SET_BOARD_PROFILES => {
            let profiles = values.get(2);
            at_once(messages.change_board_profiles(second().as_deref(), move |_| Ok(profiles)))
        }
        ipc::BOARD_CONFIG_GET_SHORTCUTS => at_once(messages.shortcuts()),
        ipc::BOARD_CONFIG_SET_SHORTCUTS => {
            let shortcuts: Vec<_> = values.get(2);
            at_once(messages.set_shortcuts(shortcuts, values.get(3)))
        }
        ipc::BOARD_CONFIG_GET_PROMPTS => at_once(messages.prompts(&values.get(2))),
        ipc::BOARD_CONFIG_APPLY_PROMPT_CHANGE => {
            at_once(messages.apply_prompt_change(&values.get(2), &values.get(3)))
        }
        ipc::BOARD_CONFIG_SET_DEFAULT_BASE_BRANCH => {
            at_once(messages.set_default_base_branch(&first()))
        }
        ipc::BOARD_CONFIG_SET_STOP_SCRIPT => {
            at_once(messages.set_stop_script(&first(), second().as_deref()))
        }
        other => unreachable!("{other}"),
    }
}

/// A message of the original that has nothing to say gives `undefined`, which a recording leaves out.
pub(super) fn quiet_when_nothing(answer: Answer) -> Answer {
    match answer {
        Answer::Now(Ok(Value::Null)) => Answer::Nothing,
        other => other,
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "do" => quiet_when_nothing(message(&app.messages, values)),
        "files" => Answer::Now(Ok(app.disk.contents())),
        "drop" => {
            app.disk.0.borrow_mut().remove(&values.text(0));
            Answer::Nothing
        }
        "large" => said(app.messages.add_attachment(
            None,
            &AttachmentsAddInput {
                task_id: "t".to_owned(),
                filename: "large.bin".to_owned(),
                data: "A".repeat(values.get(0)) + &values.text(1),
                media_type: "application/octet-stream".to_owned(),
            },
        )),
        _ => settings_call(&app.settings, method, values),
    }
}

/// Asks one message, as a window does.
struct AskOne {
    name: &'static str,
    asked: Value,
    answer: Option<Value>,
}

impl Answers for AskOne {
    fn answer<R: Request>(
        &mut self,
        handler: impl Fn(SenderPage, R) -> Answering<R::Answer> + 'static,
    ) {
        if R::NAME == self.name {
            let page = sender(Some(1)).unwrap();
            let asked = serde_json::from_value(self.asked.clone()).unwrap();
            let answer = handler(page, asked).now_or_never().unwrap();
            self.answer = Some(json!(answer.unwrap()));
        }
    }
}

/// The window's types have no place for what somebody broke in the file. A save replaces the whole list, so it must
/// not delete what the window never got.
#[test]
fn a_window_gets_and_saves_a_file_that_somebody_broke() {
    let whole = json!({ "id": "a", "name": "A", "columns": {} });
    let broken = json!({ "id": "b", "columns": {} });
    let world = json!({
        "open": { "id": "p", "path": "/p" }, "sql": { "p": [] },
        "answers": { "profiles": [whole, broken], "shortcuts": [{ "label": "Open", "source": "team" }, { "label": "Go", "command": "go", "source": "team" }] },
    });
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(world).unwrap());
    let part = Rc::new(app.messages.clone());
    let ask = |name, asked| {
        let mut one = AskOne {
            name,
            asked,
            answer: None,
        };
        messages::board(&mut one, &part);
        one.answer.unwrap()
    };
    assert_eq!(
        ask(ipc::BOARD_CONFIG_GET_BOARD_PROFILES, json!({})),
        json!([whole])
    );
    assert_eq!(
        ask(ipc::BOARD_CONFIG_GET_SHORTCUTS, json!({})),
        json!([{ "label": "Open", "command": "", "source": "team" }, { "label": "Go", "command": "go", "source": "team" }])
    );
    ask(
        ipc::BOARD_CONFIG_SET_BOARD_PROFILES,
        json!({ "profiles": [] }),
    );
    // The window saves the list that it got, with one more.
    let all = json!([{ "label": "Open", "command": "" }, { "label": "Go", "command": "go" }, { "label": "New", "command": "new" }]);
    ask(
        ipc::BOARD_CONFIG_SET_SHORTCUTS,
        json!({ "actions": all, "target": "team" }),
    );
    let events = bench.events();
    for saved in [
        json!(["set-profiles", null, [broken]]),
        json!(["set-shortcuts", "team", all]),
    ] {
        assert!(events.contains(&saved), "{events:?}");
    }
}

/// The original saves the profiles that the window hands back, so what the user changed of one is what the file gets.
#[test]
fn a_description_that_was_changed_or_taken_away_is_saved_so() {
    let described =
        |id: &str| json!({ "id": id, "name": "N", "description": "Old", "columns": {} });
    let world = json!({
        "open": { "id": "p", "path": "/p" }, "sql": { "p": [] },
        "answers": { "profiles": [described("a"), described("b"), described("c")] },
    });
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(world).unwrap());
    let part = Rc::new(app.messages.clone());
    let mut one = AskOne {
        name: ipc::BOARD_CONFIG_SET_BOARD_PROFILES,
        asked: json!({ "profiles": [
            { "id": "a", "name": "N", "description": "New", "columns": {} },
            { "id": "b", "name": "N", "columns": {} },
            described("c"),
        ] }),
        answer: None,
    };
    messages::board(&mut one, &part);
    let saved = json!(["set-profiles", null, [
        { "id": "a", "name": "N", "description": "New", "columns": {} },
        { "id": "b", "name": "N", "columns": {} },
        described("c"),
    ]]);
    let events = bench.events();
    assert!(events.contains(&saved), "{events:?}");
}

/// A write after a look at the file that failed would take away what a pull brought. The open project hears of a pull by
/// itself, so nothing is read for it.
#[test]
fn automations_of_another_project_are_saved_only_after_its_file_was_read() {
    let world = json!({
        "open": { "id": "p", "path": "/p" }, "projects": [{ "id": "p", "path": "/p" }, { "id": "other", "path": "/other" }],
        "sql": { "p": [], "other": [] },
        "answers": { "catch-up": { "$throws": "the disk is gone" } },
    });
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(world).unwrap());
    let saves = |project| {
        let saved = app.messages.replace_automations("lane", &[], project);
        saved.now_or_never().unwrap()
    };
    bench.events();
    let why = saves(Some("other")).unwrap_err();
    assert_eq!(why.to_string(), "the disk is gone");
    assert_eq!(bench.events(), [Value::Null; 0]);
    assert!(saves(Some("p")).unwrap().is_empty());
    assert_eq!(bench.events(), [json!(["write-back"])]);
}

#[test]
fn files_are_attached_to_a_task() {
    replay("task-attachments", app, call);
}

#[test]
fn columns_are_made_changed_moved_and_deleted() {
    replay("column-messages", app, call);
}

#[test]
fn a_column_gets_its_automations() {
    replay("automation-messages", app, call);
}

#[test]
fn the_files_of_a_board_are_read_and_changed() {
    replay("board-file-messages", app, call);
}

#[test]
fn prompts_are_read_and_changed_for_a_known_project() {
    replay("prompt-messages", app, call);
}
