use std::sync::Mutex;

use kangentic_agent_launch::board_prompts::*;
use kangentic_agent_launch::prompt::{
    RemoteAgentPaths, TaskVarsHost, WorkflowLines, WorkflowXmlInput, interpolate_task_template,
};
use kangentic_i18n::Locale;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{BoardPromptChange, BoardPromptEntry, BoardPromptScope, Task};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::each_case;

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

/// A project with its prompts, and what was written to it.
struct Host {
    files: Files,
    refused_file: Option<BoardPromptScope>,
    calls: Mutex<Vec<Value>>,
}

impl Host {
    fn new(files: Files) -> Self {
        Self {
            files,
            refused_file: None,
            calls: Mutex::default(),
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

    fn prompt_entries(&self, _project_path: &str) -> RawPromptEntries {
        RawPromptEntries {
            team: self.files.team.clone(),
            local: self.files.local.clone(),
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
    let host = Host::new(Files::default());
    let body = "{{title}}|{{projectName}}|{{projectPath}}|{{baseBranch}}|{{port}}|{{column}}|{{attachments}}|{{design_guide}}";
    let filled = |project_id: &str, body: &str| {
        let vars = prompt_template_vars_for_task(&host, project_id, &task("t1")).unwrap();
        interpolate_task_template(body, &vars)
    };
    assert_eq!(
        filled("proj-1", body),
        "Fix the login|One|/projects/one|main of Some(\"/projects/one\")|4100||\n/files/proj-1/t1.png|<guide of /projects/one>"
    );
    let gone = filled("gone", "{{projectName}}{{baseBranch}}");
    assert_eq!(gone, "main of None");
}
