use std::sync::Mutex;

use kangentic_agent_launch::prompt::*;
use kangentic_shared_types::Number;
use proptest::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{assert_constant, each_case, finish};

const NEEDS_OWNER: &str = "Needs owner: <the question>";
const NO_CHANGES: &str = "No changes needed: <why>";

#[test]
fn fits_a_prompt_on_a_command_line() {
    assert_constant("inline-prompt-budget", &INLINE_PROMPT_BUDGET);
    each_case("command-line-length", |case| {
        case.assert_returns(&command_line_length(&case.argument::<String>(0)));
    });
    each_case("fit-command-line", |case| {
        let keep = match case.argument::<String>(2).as_str() {
            "start" => KeptPart::Start,
            _ => KeptPart::End,
        };
        case.assert_returns(&fit_command_line(
            &case.argument::<String>(0),
            case.argument(1),
            keep,
        ));
    });
}

#[derive(Deserialize)]
struct Task {
    title: String,
    description: String,
    artifacts: Vec<Artifact>,
}

#[derive(Deserialize)]
struct Artifact {
    url: String,
    name: String,
    platform: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Brief {
    source_task_number: Option<Number>,
    title: String,
    description: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Handoff {
    source_display_name: String,
    session_file_path: Option<String>,
    target_has_mcp_access: bool,
}

#[test]
fn writes_a_task() {
    each_case("escape-xml", |case| {
        case.assert_returns(&escape_xml(&case.argument::<String>(0)))
    });
    each_case("build-task-xml", |case| {
        let Task {
            title,
            description,
            artifacts,
        } = case.argument(0);
        let artifacts = artifacts.into_iter().map(
            |Artifact {
                 url,
                 name,
                 platform,
             }| TaskXmlArtifact {
                url,
                name,
                platform,
            },
        );
        case.assert_returns(&build_task_xml(&TaskXmlInput {
            title,
            description,
            artifacts: artifacts.collect(),
        }));
    });
    each_case("build-brief-xml", |case| {
        let Brief {
            source_task_number,
            title,
            description,
        } = case.argument(0);
        case.assert_returns(&build_brief_xml(&BriefXmlInput {
            source_task_number,
            title,
            description,
        }));
    });
}

#[test]
fn hands_a_task_over() {
    each_case("build-handoff-xml", |case| {
        let Handoff {
            source_display_name,
            session_file_path,
            target_has_mcp_access,
        } = case.argument(0);
        case.assert_returns(&build_handoff_xml(&HandoffXmlInput {
            source_display_name,
            session_file_path,
            target_has_mcp_access,
        }));
    });
    each_case("map-handoff-session-path", |case| {
        let mapped =
            map_handoff_session_path(&case.argument::<String>(0), |path| format!("<$1 {path}>"));
        case.assert_returns(&mapped);
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Workflow {
    title: String,
    route: Vec<String>,
    column: Option<String>,
    plan_exit_to: Option<String>,
    own_conversation: Vec<String>,
    waits_for: Vec<Blocker>,
    blocks: Vec<Blocker>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Blocker {
    number: Number,
    title: String,
    column: String,
    branch: Option<String>,
    pr_url: Option<String>,
}

#[test]
fn describes_a_workflow() {
    assert_constant("workflow-lines", &(NEEDS_OWNER, NO_CHANGES));
    each_case("build-workflow-xml", |case| {
        let workflow: Workflow = case.argument(0);
        let waits_for = workflow
            .waits_for
            .into_iter()
            .map(|blocker| WorkflowBlocker {
                number: blocker.number,
                title: blocker.title,
                column: blocker.column,
                branch: blocker.branch,
                pr_url: blocker.pr_url,
            });
        let blocks = workflow
            .blocks
            .into_iter()
            .map(|dependent| WorkflowDependent {
                number: dependent.number,
                title: dependent.title,
                column: dependent.column,
            });
        let input = WorkflowXmlInput {
            title: workflow.title,
            route: workflow.route,
            column: workflow.column,
            plan_exit_to: workflow.plan_exit_to,
            own_conversation: workflow.own_conversation,
            waits_for: waits_for.collect(),
            blocks: blocks.collect(),
        };
        let ending = WorkflowLines {
            needs_owner: NEEDS_OWNER,
            no_changes: NO_CHANGES,
        };
        case.assert_returns(&build_workflow_xml(&input, ending));
    });
}

fn vars() -> TemplateVars {
    [
        ("title", "Fix login"),
        ("description", ""),
        ("branchName", "fix  login"),
        ("twoLines", "a \n b"),
        ("dollars", "$& $1 $$"),
        ("7", "seven"),
        ("spaces", "  x  "),
        ("keyword", "use {{title}} and {{task_xml}}"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect()
}

#[test]
fn fills_in_a_template() {
    each_case("interpolate-template", |case| {
        let template: String = case.argument(0);
        case.assert_returns(&[
            interpolate_template(&template, &vars()),
            interpolate_task_template(&template, &vars()),
        ]);
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recap {
    task: RecapTaskJson,
    agent_display_name: String,
    previous_agent_session_id: String,
    last_active_at: Option<String>,
    cwd: String,
    base_branch: String,
    mode: String,
    reserved_chars: i64,
}

#[derive(Deserialize)]
struct RecapTaskJson {
    id: String,
    title: String,
    description: String,
    pr_url: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Sources {
    summary: Option<String>,
    tail: Option<String>,
    git: Option<Git>,
    fails: Option<String>,
    #[serde(skip)]
    asked: Mutex<Vec<Value>>,
}

#[derive(Deserialize, Clone)]
struct Git {
    branch: Option<String>,
    commits: Vec<String>,
    changes: Vec<String>,
}

impl Sources {
    fn answer<Answer>(
        &self,
        name: &str,
        asked: Value,
        answer: Option<Answer>,
    ) -> Result<Option<Answer>, String> {
        self.asked.lock().unwrap().push(asked);
        match &self.fails {
            Some(fails) if fails == name => Err("worker down".to_owned()),
            _ => Ok(answer),
        }
    }
}

impl ExpiredConversationRecapSources for Sources {
    type Failure = String;

    async fn read_task_summary(&self, task_id: &str) -> Result<Option<String>, String> {
        self.answer("summary", json!(["summary", task_id]), self.summary.clone())
    }

    async fn read_conversation_tail(
        &self,
        agent_session_id: &str,
        max_chars: usize,
    ) -> Result<Option<String>, String> {
        let tail = self.tail.clone().map(|tail| match tail.as_str() {
            "fill" => "x".repeat(max_chars),
            _ => tail,
        });
        self.answer("tail", json!(["tail", agent_session_id, max_chars]), tail)
    }

    async fn read_git_state(
        &self,
        cwd: &str,
        base_branch: &str,
    ) -> Result<Option<RecapGitState>, String> {
        let state = self.git.clone().map(|git| RecapGitState {
            branch: git.branch,
            commits: git.commits,
            changes: git.changes,
        });
        self.answer("git", json!(["git", cwd, base_branch]), state)
    }
}

#[test]
fn recaps_a_lost_conversation() {
    each_case("expired-conversation-recap", |case| {
        let recap: Recap = case.argument(0);
        let sources: Sources = case.argument(1);
        let input = ExpiredConversationRecapInput {
            task: RecapTask {
                id: recap.task.id,
                title: recap.task.title,
                description: recap.task.description,
                pr_url: recap.task.pr_url,
            },
            agent_display_name: recap.agent_display_name,
            previous_agent_session_id: recap.previous_agent_session_id,
            last_active_at: recap.last_active_at,
            cwd: recap.cwd,
            base_branch: recap.base_branch,
            mode: match recap.mode.as_str() {
                "context" => RecapMode::Context,
                _ => RecapMode::WholePrompt,
            },
            reserved_chars: recap.reserved_chars,
        };
        let text = finish(build_expired_conversation_recap(&input, &sources));
        let asked = sources.asked.lock().unwrap().clone();
        case.assert_returns(&json!({ "asked": asked, "text": text }));
    });
}

proptest! {
    #[test]
    fn a_fitted_text_fits(text in "[a%\\\\🚀]{0,60}", room in 3_usize..80) {
        for keep in [KeptPart::Start, KeptPart::End] {
            prop_assert!(command_line_length(&fit_command_line(&text, room, keep)) <= room);
        }
    }

    #[test]
    fn a_path_comes_back_from_a_handoff(path in "[a-z&<>\"'$\\\\/ é]{1,40}") {
        let xml = build_handoff_xml(&HandoffXmlInput {
            source_display_name: "Codex".to_owned(),
            session_file_path: Some(path.clone()),
            target_has_mcp_access: false,
        });
        let mut seen = String::new();
        let mapped = map_handoff_session_path(&xml, |found| {
            found.clone_into(&mut seen);
            found.to_owned()
        });
        prop_assert_eq!(seen, path);
        prop_assert_eq!(mapped, xml);
    }
}
