use std::sync::Mutex;

use kangentic_agent_launch::board_prompts::*;
use kangentic_agent_launch::prompt::{
    RemoteAgentPaths, TaskVarsHost, WorkflowLines, WorkflowXmlInput,
};
use kangentic_i18n::Locale;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptEntry, BoardPromptScope, BoardPromptSendResultOutcome, Session,
    Task,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::terminal_namer::terminal;
use crate::{each_case, finish};

#[derive(Debug, Error, Clone, PartialEq)]
#[error("{0}")]
struct Failure(String);

#[derive(Deserialize, Clone, Default)]
struct Files {
    team: Value,
    #[serde(default)]
    local: Value,
    /// The settings of the project's own, which can hold the prompts of an earlier version.
    settings: Option<Map<String, Value>>,
}

/// How a paste ends.
#[derive(Clone, Copy, Default)]
enum Paste {
    #[default]
    Lands,
    GivesUp,
    Breaks,
}

/// Two projects with their prompts, and what the send asked for.
struct Host {
    files: Files,
    other_files: Files,
    refused_file: Option<BoardPromptScope>,
    open_project: Option<&'static str>,
    has_task: bool,
    target: TaskSendTarget,
    hold_refusal: Option<String>,
    session: Option<Session>,
    is_ready: bool,
    paste: Paste,
    calls: Mutex<Vec<Value>>,
}

impl Host {
    fn new(files: Files) -> Self {
        Self {
            files,
            other_files: Files {
                team: json!([]),
                local: json!([{ "id": "review", "name": "Review", "message": "One\r\nTwo\rThree" }]),
                settings: None,
            },
            refused_file: None,
            open_project: Some("proj-1"),
            has_task: true,
            target: TaskSendTarget::Paste {
                session_id: "session-1".to_owned(),
            },
            hold_refusal: None,
            session: Some(terminal(&json!({ "projectId": "proj-2" }))),
            is_ready: true,
            paste: Paste::Lands,
            calls: Mutex::default(),
        }
    }

    /// A project with two prompts.
    fn with_prompts() -> Self {
        Self::new(Files {
            team: json!([
                { "id": "review", "name": "Review", "message": "Review project one." },
                { "id": "titled", "name": "Titled", "message": "Look at {{title}} now. [{{nope}}]" },
            ]),
            local: json!([]),
            settings: None,
        })
    }

    fn holding(outcome: BoardPromptSendResultOutcome, session_id: Option<&str>) -> Self {
        Self {
            target: TaskSendTarget::Hold {
                session_id: session_id.map(str::to_owned),
                outcome,
            },
            ..Self::with_prompts()
        }
    }

    fn note(&self, call: Value) {
        self.calls.lock().unwrap().push(call);
    }

    fn calls(&self) -> Vec<Value> {
        self.calls.lock().unwrap().clone()
    }
}

impl PromptFilesHost for Host {
    type Failure = Failure;

    fn prompt_entries(&self, project_path: &str) -> RawPromptEntries {
        let files = if project_path == "/projects/two" {
            &self.other_files
        } else {
            &self.files
        };
        RawPromptEntries {
            team: files.team.clone(),
            local: files.local.clone(),
        }
    }

    fn save_prompts(
        &self,
        project_path: &str,
        scope: BoardPromptScope,
        entries: &[BoardPromptEntry],
    ) -> Result<(), Failure> {
        let target = match scope {
            BoardPromptScope::Team => "team",
            BoardPromptScope::Personal => "local",
        };
        self.note(json!([target, entries, project_path]));
        if self.refused_file == Some(scope) {
            return Err(Failure(format!("{target} file unreadable")));
        }
        Ok(())
    }

    fn project_settings(&self, _project_path: &str) -> Option<Map<String, Value>> {
        self.files.settings.clone()
    }

    fn save_project_settings(&self, project_path: &str, settings: Map<String, Value>) {
        self.note(json!(["settings", settings, project_path]));
    }

    fn notify_prompts_changed(&self, project_path: &str) {
        self.note(json!({ "changed": project_path }));
    }
}

impl TaskVarsHost for Host {
    fn remote_paths(&self, _project_path: &str) -> Option<Box<dyn RemoteAgentPaths + '_>> {
        None
    }

    fn issue_link_servers(&self) -> IssueLinkServers {
        IssueLinkServers::default()
    }

    fn design_guide_block(&self, guide: &str) -> String {
        format!("<{guide}>")
    }

    fn workflow_lines(&self) -> WorkflowLines<'_> {
        WorkflowLines {
            needs_owner: "",
            no_changes: "",
        }
    }
}

impl PromptVarsHost for Host {
    fn project(&self, project_id: &str) -> Result<Option<PromptProject>, VarsFailure> {
        Ok((project_id == "proj-1").then(|| PromptProject {
            name: "One".to_owned(),
            path: "/projects/one".to_owned(),
        }))
    }

    fn default_base_branch(&self, project_path: Option<&str>) -> String {
        format!("main of {project_path:?}")
    }

    fn attachment_paths(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Vec<String>, VarsFailure> {
        Ok(vec![format!("/files/{project_id}/{task_id}.png")])
    }

    fn dev_port(&self, _task_id: &str) -> Option<u16> {
        Some(4100)
    }

    fn workflow_facts(&self, _task: &Task, _project_id: &str) -> Option<WorkflowXmlInput> {
        None
    }

    fn design_guide(&self, project_path: Option<&str>) -> Option<String> {
        project_path.map(|path| format!("guide of {path}"))
    }
}

impl PromptSendHost for Host {
    fn locale(&self) -> Locale {
        Locale::En
    }

    fn project_context(&self, project_id: Option<&str>) -> ProjectContext {
        let project_id = project_id.or(self.open_project);
        let path = match project_id {
            Some("proj-1") => Some("/projects/one"),
            Some("proj-2") => Some("/projects/two"),
            _ => None,
        };
        ProjectContext {
            project_id: project_id.map(str::to_owned),
            project_path: path.map(str::to_owned),
        }
    }

    fn task(&self, _project_id: &str, task_id: &str) -> Result<Option<Task>, Failure> {
        Ok(self.has_task.then(|| task(task_id)))
    }

    fn send_target(&self, _task_id: &str) -> TaskSendTarget {
        self.target.clone()
    }

    fn hold(&self, prompt: HeldPrompt<'_>) -> Result<Result<(), String>, Failure> {
        self.note(json!({
            "held": prompt.message, "project": prompt.project_id, "task": prompt.task_id,
            "session": prompt.sent_to_session,
        }));
        Ok(self.hold_refusal.clone().map_or(Ok(()), Err))
    }

    fn session(&self, session_id: &str) -> Option<Session> {
        self.session
            .clone()
            .filter(|session| session.id == session_id)
    }

    fn is_agent_ready(&self, _session_id: &str) -> bool {
        self.is_ready
    }

    async fn paste(&self, session_id: &str, message: &str) -> Result<(), PasteFailure<Failure>> {
        self.note(json!({ "pasted": message, "session": session_id }));
        let failure = Failure("engine diagnostic".to_owned());
        match self.paste {
            Paste::Lands => Ok(()),
            Paste::GivesUp => Err(PasteFailure::Submit {
                message: "Paste was cancelled.".to_owned(),
                cause: failure,
            }),
            Paste::Breaks => Err(PasteFailure::Other(failure)),
        }
    }
}

/// A new task with this id, as the recordings have one.
fn task(id: &str) -> Task {
    let cases = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "read-task-plans");
    let input: Value = cases[0].argument(0);
    let mut task: Task = serde_json::from_value(input["task"].clone()).unwrap();
    task.id = id.to_owned();
    task.title = "Fix the login".to_owned();
    task
}

#[test]
fn reads_and_changes_the_prompts_of_a_project() {
    each_case("read-project-prompt-files", |case| {
        let host = Host::new(case.argument(0));
        case.assert_returns(&read_project_prompt_files(&host, "/mock/project"));
        assert!(host.calls().is_empty(), "a read changes nothing");
    });
    each_case("apply-project-board-prompt-change", |case| {
        let change: BoardPromptChange = case.argument(1);
        let refused: Option<String> = case.argument(2);
        let host = Host {
            refused_file: refused.map(|target| match target.as_str() {
                "team" => BoardPromptScope::Team,
                _ => BoardPromptScope::Personal,
            }),
            ..Host::new(case.argument(0))
        };
        let result = apply_project_board_prompt_change(&host, "/mock/project", &change, Locale::En);
        let mut writes = host.calls();
        // The original tells its windows once, after a change that wrote every file it had to.
        let is_told = result.is_ok() && !writes.is_empty();
        assert_eq!(
            is_told.then(|| writes.pop()).flatten(),
            is_told.then(|| json!({ "changed": "/mock/project" }))
        );
        case.assert_returns(&match result {
            Ok(result) => json!({ "result": result, "writes": writes }),
            Err(failure) => json!({ "failed": failure.to_string(), "writes": writes }),
        });
    });
}

#[test]
fn finds_the_prompt_that_was_picked() {
    each_case("resolve-saved-prompt-message", |case| {
        let host = Host::new(case.argument(0));
        let prompt_id = case.raw_argument(1).and_then(Value::as_str);
        let message = resolve_saved_prompt_message(&host, "/mock/project", prompt_id, Locale::En);
        case.assert_result(&message);
    });
    each_case("interpolate-prompt-without-task", |case| {
        case.assert_returns(&interpolate_prompt_without_task(
            &case.argument::<String>(0),
        ));
    });
}

#[test]
fn fills_in_a_prompt_for_a_task() {
    let host = Host::with_prompts();
    let body = "{{title}}|{{projectName}}|{{projectPath}}|{{baseBranch}}|{{port}}|{{column}}|{{attachments}}|{{design_guide}}";
    let known = interpolate_prompt_for_task(&host, "proj-1", &task("t1"), body).unwrap();
    assert_eq!(
        known,
        "Fix the login|One|/projects/one|main of Some(\"/projects/one\")|4100||\n/files/proj-1/t1.png|<guide of /projects/one>"
    );
    let gone =
        interpolate_prompt_for_task(&host, "gone", &task("t1"), "{{projectName}}{{baseBranch}}")
            .unwrap();
    assert_eq!(gone, "main of None");
}

/// The outcome of a send, or its refusal.
fn sent_to_task(host: &Host, prompt_id: &str, project_id: Option<&str>) -> Result<Value, String> {
    let sent = finish(send_board_prompt_to_task(
        host, "task-1", prompt_id, project_id,
    ));
    sent.map(|sent| json!(sent.outcome))
        .map_err(|error| error.to_string())
}

/// The cases of the original's `send-board-prompt.test.ts`.
#[test]
fn sends_a_prompt_to_the_agent_of_a_task() {
    let host = Host::with_prompts();
    assert_eq!(sent_to_task(&host, "titled", None), Ok(json!("sent")));
    assert_eq!(
        host.calls(),
        [json!({ "pasted": "Look at Fix the login now. []", "session": "session-1" })]
    );
    for (outcome, session, shown) in [
        (BoardPromptSendResultOutcome::Held, None, "held"),
        (
            BoardPromptSendResultOutcome::Held,
            Some("session-1"),
            "held",
        ),
        (
            BoardPromptSendResultOutcome::Sent,
            Some("session-1"),
            "sent",
        ),
    ] {
        let host = Host::holding(outcome, session);
        assert_eq!(sent_to_task(&host, "titled", None), Ok(json!(shown)));
        let message = "Look at {{title}} now. [{{nope}}]";
        assert_eq!(
            host.calls(),
            [json!({ "held": message, "project": "proj-1", "task": "task-1", "session": session })]
        );
    }
    let host = Host::holding(BoardPromptSendResultOutcome::Held, None);
    assert_eq!(
        sent_to_task(&host, "review", Some("proj-2")),
        Ok(json!("held"))
    );
    assert_eq!(host.calls()[0]["held"], "One\nTwo\nThree");
}

#[test]
fn says_why_a_prompt_does_not_reach_a_task() {
    let no_project = Host {
        open_project: None,
        ..Host::with_prompts()
    };
    let no_task = Host {
        has_task: false,
        ..Host::with_prompts()
    };
    for (host, prompt_id, refusal) in [
        (no_project, "review", "No project is open"),
        (no_task, "review", "Task not found"),
        (Host::with_prompts(), "", "Pick a saved prompt."),
        (
            Host::with_prompts(),
            "deleted",
            "That prompt is no longer saved in this project.",
        ),
    ] {
        assert_eq!(
            sent_to_task(&host, prompt_id, None),
            Err(refusal.to_owned())
        );
        assert!(host.calls().is_empty());
    }
    let refusal = "Task #7 is in Done, where no agent runs.";
    let host = Host {
        hold_refusal: Some(refusal.to_owned()),
        ..Host::holding(BoardPromptSendResultOutcome::Held, None)
    };
    assert_eq!(sent_to_task(&host, "review", None), Err(refusal.to_owned()));
}

#[test]
fn tells_a_paste_that_gave_up_from_one_that_broke() {
    let paste = |paste| {
        let host = Host {
            paste,
            ..Host::with_prompts()
        };
        finish(send_board_prompt_to_task(&host, "task-1", "review", None)).unwrap_err()
    };
    let PromptSendError::Refused(refusal) = paste(Paste::GivesUp) else {
        unreachable!("the paste engine gave up, which is a refusal");
    };
    assert_eq!(refusal.to_string(), "Paste was cancelled.");
    let cause = std::error::Error::source(&refusal).unwrap();
    assert_eq!(cause.to_string(), "engine diagnostic");
    assert!(matches!(paste(Paste::Breaks), PromptSendError::Failed(_)));
}

fn sent_to_terminal(
    host: &Host,
    session_id: Option<&str>,
    prompt_id: Option<&str>,
) -> Result<Value, String> {
    let sent = finish(send_board_prompt_to_command_terminal(
        host, session_id, prompt_id,
    ));
    sent.map(|sent| json!(sent.outcome))
        .map_err(|error| error.to_string())
}

#[test]
fn sends_a_prompt_to_a_command_terminal() {
    let host = Host::with_prompts();
    let sent = sent_to_terminal(&host, Some("term-1"), Some("review"));
    assert_eq!(sent, Ok(json!("sent")));
    assert_eq!(
        host.calls(),
        [json!({ "pasted": "One\nTwo\nThree", "session": "term-1" })]
    );
    let host = Host {
        session: Some(terminal(&json!({ "projectId": "proj-1" }))),
        ..Host::with_prompts()
    };
    sent_to_terminal(&host, Some("term-1"), Some("titled")).unwrap();
    assert_eq!(host.calls()[0]["pasted"], "Look at now. []");
}

#[test]
fn says_why_a_prompt_does_not_reach_a_command_terminal() {
    let ended = "That Command Terminal is no longer running.";
    for changes in [
        json!({ "projectId": "proj-2", "transient": false }),
        json!({ "projectId": "proj-2", "workflowId": "wf-1" }),
        json!({ "projectId": "proj-2", "shellFor": { "kind": "task", "taskId": "t" } }),
        json!({ "projectId": "" }),
        json!({ "projectId": "proj-gone" }),
    ] {
        let host = Host {
            session: Some(terminal(&changes)),
            ..Host::with_prompts()
        };
        let sent = sent_to_terminal(&host, Some("term-1"), Some("review"));
        assert_eq!(sent, Err(ended.to_owned()));
        assert!(host.calls().is_empty());
    }
    let host = Host::with_prompts();
    for (session_id, prompt_id, refusal) in [
        (None, Some("review"), ended),
        (Some("gone"), Some("review"), ended),
        (Some("term-1"), None, "Pick a saved prompt."),
    ] {
        assert_eq!(
            sent_to_terminal(&host, session_id, prompt_id),
            Err(refusal.to_owned())
        );
    }
    let host = Host {
        is_ready: false,
        ..Host::with_prompts()
    };
    let starting = "That Command Terminal is still starting. Try again in a moment.";
    let sent = sent_to_terminal(&host, Some("term-1"), Some("review"));
    assert_eq!(sent, Err(starting.to_owned()));
    assert!(host.calls().is_empty());
}
