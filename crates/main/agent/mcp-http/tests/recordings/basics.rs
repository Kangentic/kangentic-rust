//! The parts every tool shares: callers, projects, answers, instructions and reports.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::caller_task::{
    CallerSessions, McpCaller, caller_browser_owner, resolve_caller_task_id, resolve_mcp_caller,
};
use kangentic_agent_mcp_http::request::caller_url::{
    append_answer_caller, append_caller_session, append_workflow_agent_caller, is_answer_caller,
    url_names_task_session_caller, workflow_id_of_caller,
};
use kangentic_agent_mcp_http::request::handler_helpers::{
    Annotate, TaskCounter, append_notice_line, detect_cross_project_mention, sanitize_project_name,
    with_annotated_project, with_project,
};
use kangentic_agent_mcp_http::request::project_mention::{
    MentionCandidate, MentionSource, MentionStrength, ProjectMention, find_project_mentions,
    is_common_word_name,
};
use kangentic_agent_mcp_http::request::project_resolver::ProjectSummary;
use kangentic_agent_mcp_http::request::tool_call_logging::{
    InspectedTool, ToolArgumentNotices, log_mcp_tool_arguments,
};
use kangentic_agent_mcp_http::request::workflow_agent_scope::workflow_agent_may_use;
use kangentic_agent_mcp_http::server_instructions::{
    BrowserInstructions, ServerInstructionsOptions, build_server_instructions,
};
use kangentic_agent_mcp_http::tools::answer_searches::{
    AnswerSearchEvent, AnswerSearches, search_doc_keys,
};
use kangentic_agent_mcp_http::{CallFacts, ToolError, Toolbox};

use kangentic_artifacts::artifacts::design_roles::DesignRole;
use kangentic_browser_sessions::registry::{
    BrowserPaneEntry, BrowserPaneStatus, BrowserSurfaceKind,
};
use kangentic_git_worktrees::state::worktree_list::WorktreeBaseRefInput;
use kangentic_mcp_server::schema::{SchemaExt, object, string};
use kangentic_mcp_server::{Access, Content, Definition, ToolResult};
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_domain::browser::browser_owner_kind;
use kangentic_shared_types::BrowserPaneVisibility;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

use crate::world::{Agent, Log, World, lock, threw};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

fn mentions(found: &[ProjectMention]) -> Vec<Value> {
    let mention = |found: &ProjectMention| {
        json!({
            "name": found.name,
            "registeredName": found.registered_name,
            "strength": match found.strength {
                MentionStrength::Strong => "strong",
                MentionStrength::Weak => "weak",
            },
            "where": match found.source {
                MentionSource::Title => "title",
                MentionSource::Phrase => "phrase",
                MentionSource::Mention => "mention",
            },
        })
    };
    found.iter().map(mention).collect()
}

#[test]
fn finds_the_projects_a_text_names() {
    for case in cases("project-mentions") {
        let projects: Vec<Value> = case.argument(0);
        let candidates: Vec<_> = projects
            .iter()
            .map(|project| MentionCandidate {
                name: project["name"].as_str().unwrap(),
                is_active: project["isActive"] == true,
            })
            .collect();
        let (title, description): (String, String) = (case.argument(1), case.argument(2));
        case.assert_returns(&mentions(&find_project_mentions(
            &candidates,
            &title,
            &description,
        )));
    }
    for case in cases("common-word-names") {
        case.assert_returns(&is_common_word_name(&case.argument::<String>(0)));
    }
    for case in cases("cross-project-mentions") {
        let (title, description): (String, String) = (case.argument(0), case.argument(1));
        let world = World::new(json!({}));
        let found = detect_cross_project_mention(&world.resolver, &title, &description).unwrap();
        case.assert_returns(&mentions(&found));
    }
}

fn event_of(event: &AnswerSearchEvent) -> Value {
    json!({ "query": event.query, "sessionIds": event.session_ids, "taskIds": event.task_ids })
}

#[test]
fn follows_the_searches_of_an_answer() {
    let log = Log::default();
    let searches = AnswerSearches::new();
    let seen = |label: &'static str| {
        let log = log.clone();
        move |event: &AnswerSearchEvent| {
            log.push(json!({ "label": label, "event": event_of(event) }))
        }
    };
    let publish = |query: &str, sessions: &[&str], tasks: &[&str]| {
        let owned = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
        let event = AnswerSearchEvent {
            query: query.to_owned(),
            session_ids: owned(sessions),
            task_ids: owned(tasks),
        };
        searches.publish("a", &event);
    };
    let projects = || {
        searches.projects_of("a").map(|projects: HashSet<String>| {
            let mut projects: Vec<_> = projects.into_iter().collect();
            projects.sort();
            projects
        })
    };
    log.push(json!(searches.claim("a")));
    log.push(json!(searches.is_watched("a")));
    log.push(json!(projects()));
    publish("nobody", &[], &[]);
    let first = searches.watch("a", seen("first"), None);
    log.push(json!(searches.is_watched("a")));
    log.push(json!(projects()));
    publish("q", &["s"], &["t"]);
    for _ in 0..5 {
        log.push(json!(searches.claim("a")));
    }
    let second = searches.watch(
        "a",
        seen("second"),
        Some(&["p1".to_owned(), "p2".to_owned()]),
    );
    first.stop();
    log.push(json!(searches.is_watched("a")));
    log.push(json!(projects()));
    log.push(json!(searches.claim("a")));
    publish("r", &[], &[]);
    second.stop();
    log.push(json!(searches.is_watched("a")));
    cases("answer-searches")[0].assert_returns(&log.take());
}

#[test]
fn lists_the_documents_of_a_search() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Searched {
        query: String,
        session_ids: Vec<String>,
        #[serde(default)]
        task_ids: Vec<String>,
    }
    for case in cases("search-doc-keys") {
        let searched: Searched = case.argument(0);
        let event = AnswerSearchEvent {
            query: searched.query,
            session_ids: searched.session_ids,
            task_ids: searched.task_ids,
        };
        let keys = |index| -> HashMap<String, Vec<String>> {
            let pairs: Vec<(String, Vec<String>)> = case.argument(index);
            pairs.into_iter().collect()
        };
        case.assert_returns(&search_doc_keys(&event, &keys(1), &keys(2)));
    }
}

/// `{ ... }` of JavaScript, where a key without a value is left out.
fn present<const COUNT: usize>(members: [(&str, Value); COUNT]) -> Value {
    let members = members.into_iter().filter(|(_, value)| !value.is_null());
    members
        .map(|(name, value)| (name.to_owned(), value))
        .collect::<Map<_, _>>()
        .into()
}

#[test]
fn names_a_caller_in_the_address() {
    for case in cases("caller-urls") {
        let (url, id): (Option<String>, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&present([
            ("session", json!(append_caller_session(url.as_deref(), &id))),
            (
                "answer",
                json!(append_answer_caller(
                    url.as_deref().unwrap_or_default(),
                    &id
                )),
            ),
            (
                "workflow",
                json!(append_workflow_agent_caller(url.as_deref(), &id)),
            ),
        ]));
    }
    for case in cases("caller-ids") {
        let id: Option<String> = case.argument(0);
        // The original answers `null` for a caller that plans no workflow.
        case.assert_returns(&json!({
            "isAnswer": is_answer_caller(id.as_deref()),
            "workflow": workflow_id_of_caller(id.as_deref()),
        }));
    }
    for case in cases("task-session-urls") {
        let url: Option<String> = case.argument(0);
        case.assert_returns(&url_names_task_session_caller(url.as_deref()));
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Sessions {
    tasks: HashMap<String, String>,
    slots: HashMap<String, String>,
    designers: HashMap<String, String>,
}

impl CallerSessions for Sessions {
    fn task_of(&self, session_id: &str) -> Option<String> {
        self.tasks.get(session_id).cloned()
    }

    fn command_terminal_slot(&self, session_id: &str) -> Option<String> {
        self.slots.get(session_id).cloned()
    }

    fn design_agent_for(&self, session_id: &str) -> Option<String> {
        self.designers.get(session_id).cloned()
    }

    fn command_terminal_name(&self, _: &str, _: &str) -> Option<String> {
        None
    }
}

#[test]
fn finds_who_calls() {
    #[derive(Deserialize)]
    struct Input {
        session: Option<String>,
        sessions: Option<Sessions>,
    }
    for case in cases("callers") {
        let input: Input = case.argument(0);
        let sessions = input
            .sessions
            .as_ref()
            .map(|sessions| sessions as &dyn CallerSessions);
        let session = input.session.as_deref();
        let caller: McpCaller = resolve_mcp_caller(session, sessions);
        case.assert_returns(&present([
            (
                "caller",
                present([
                    ("taskId", json!(caller.task_id)),
                    ("commandTerminalSlot", json!(caller.command_terminal_slot)),
                    ("designAgentFor", json!(caller.design_agent_for)),
                ]),
            ),
            ("taskId", json!(resolve_caller_task_id(session, sessions))),
            ("owner", json!(caller_browser_owner("project-1", &caller))),
            ("kind", json!(ToolCaller::from(&caller).as_str())),
        ]));
    }
}

/// Keeps the lines that are logged.
struct Lines(Log);

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        let level = match *event.metadata().level() {
            Level::WARN => "warn",
            Level::INFO => "info",
            other => panic!("{other}: {}", message.0),
        };
        self.0.push(json!([level, message.0]));
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

#[test]
fn logs_the_arguments_that_arrived() {
    for case in cases("tool-call-logs") {
        let (log, notices) = (Log::default(), ToolArgumentNotices::new());
        kangentic_port_fixtures::keep_every_line();
        tracing::subscriber::with_default(Lines(log.clone()), || {
            log_mcp_tool_arguments(&case.argument(0), Some(&notices));
        });
        let noticed = |tool: InspectedTool| {
            (
                tool.name(),
                json!(notices.labels_absent_with_large_description(tool)),
            )
        };
        let noticed = present([
            noticed(InspectedTool::CreateTask),
            noticed(InspectedTool::UpdateTask),
        ]);
        case.assert_returns(&json!({ "lines": log.take(), "notices": noticed }));
    }
}

#[tokio::test]
async fn reports_a_tool_that_fails() {
    let agent = Agent::start().await;
    for case in cases("reported-tools") {
        let (message, caller): (String, Option<String>) = (case.argument(0), case.argument(1));
        let caller = match caller.as_deref() {
            None => ToolCaller::External,
            Some("task") => ToolCaller::Task,
            Some("command_terminal") => ToolCaller::CommandTerminal,
            Some("workflow_agent") => ToolCaller::WorkflowAgent,
            Some("answer_agent") => ToolCaller::AnswerAgent,
            Some(other) => panic!("{other}"),
        };
        let world = World::new(json!({}));
        let reports = Arc::clone(&world.reports);
        let thrown = message.clone();
        let took = Duration::from_millis(case.argument::<Option<u64>>(2).unwrap_or_default());
        agent.give(move || {
            let thrown = thrown.clone();
            let mut tools = Toolbox::new("", Arc::clone(&reports), caller);
            tools.add(Definition::new("kangentic_x"), move |_| {
                let error = ToolError::new(&thrown);
                async move {
                    tokio::time::sleep(took).await;
                    Err(error)
                }
            });
            tools.finish().unwrap()
        });
        assert_eq!(agent.call("kangentic_x", &json!({})).await, threw(&message));
        case.assert_returns(&json!({ "outcome": message, "log": world.log.take() }));
    }
}

/// The runtime has one thread, so the second call is answered only if the first one lets go of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_tool_that_reads_slowly_holds_up_no_other() {
    let agent = Agent::start().await;
    let world = World::new(json!({}));
    let (started, has_started) = tokio::sync::oneshot::channel();
    let (finish, finished) = std::sync::mpsc::channel::<()>();
    let slow = Arc::new(Mutex::new(Some((started, finished))));
    agent.give(move || {
        let (slow, finish) = (Arc::clone(&slow), finish.clone());
        let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        tools.add(Definition::new("slow"), move |_| {
            let slow = Arc::clone(&slow);
            async move {
                let (started, finished) = lock(&slow).take().unwrap();
                started.send(()).unwrap();
                let was_let_go = finished.recv_timeout(Duration::from_secs(20)).is_ok();
                Ok(ToolResult::text(was_let_go.to_string()))
            }
        });
        tools.add(Definition::new("quick"), move |_| {
            finish.send(()).unwrap();
            async { Ok(ToolResult::text("done")) }
        });
        tools.finish().unwrap()
    });
    let nothing = json!({});
    let quick = async {
        has_started.await.unwrap();
        agent.call("quick", &nothing).await
    };
    let (slow, _) = tokio::join!(agent.call("slow", &nothing), quick);
    assert_eq!(slow["content"][0]["text"], "true");
}

#[tokio::test]
async fn resolves_the_project_a_call_names() {
    let agent = Agent::start().await;
    let recorded = cases("resolved-projects").into_iter();
    for case in recorded.chain(cases("newer/places-named")) {
        let selector: Option<String> = case.argument(1);
        let world = World::new(case.argument(0));
        let (resolver, reports) = (Arc::clone(&world.resolver), Arc::clone(&world.reports));
        agent.give(move || {
            let (resolver, selector) = (Arc::clone(&resolver), selector.clone());
            let mut tools = Toolbox::new("", Arc::clone(&reports), ToolCaller::External);
            tools.add(Definition::new("t"), move |_| {
                let (resolver, selector) = (Arc::clone(&resolver), selector.clone());
                async move {
                    with_project(&resolver, selector.as_deref(), |project| async move {
                        Ok(ToolResult::text(format!(
                            "{0} {0} {1} {2}",
                            project.project_id, project.project_name, project.is_default
                        )))
                    })
                    .await
                }
            });
            tools.finish().unwrap()
        });
        let result = agent.call("t", &json!({})).await;
        case.assert_returns(&json!({ "result": result, "log": world.log.take() }));
    }
}

#[test]
fn lists_the_projects() {
    let summary = |project: &ProjectSummary| {
        present([
            ("id", json!(project.id)),
            ("name", json!(project.name)),
            ("path", json!(project.path)),
            ("location", json!(project.location)),
            ("shellFolder", json!(project.shell_folder)),
            ("hostId", json!(project.host_id)),
            ("lastOpened", json!(project.last_opened)),
            ("isActive", json!(project.is_active)),
        ])
    };
    for case in cases("project-summaries") {
        let projects = World::new(case.argument(0))
            .resolver
            .list_projects()
            .unwrap();
        case.assert_returns(&projects.iter().map(summary).collect::<Vec<_>>());
    }
}

#[test]
fn reads_the_settings_a_tool_needs() {
    for case in cases("resolver-settings") {
        let resolver = World::new(case.argument(0)).resolver;
        let validation = resolver.agent_validation_config();
        case.assert_returns(&json!({
            "indexing": resolver.is_memory_indexing_enabled(),
            "agent": resolver.project_default_agent(&case.argument::<String>(1)).unwrap(),
            "validation": {
                "cliPathOverrides": validation.cli_path_overrides,
                "discoveredModelsByAgent": validation.discovered_models_by_agent,
            },
        }));
    }
}

#[test]
fn finds_the_branch_a_worktree_started_from() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        project_id: String,
        project_path: String,
        worktree_path: String,
        branch: Option<String>,
        is_main_checkout: bool,
    }
    for case in cases("worktree-base-refs") {
        let resolver = World::new(case.argument(0)).resolver;
        let inputs: Vec<Input> = case.argument(1);
        let base_ref = |input: Input| {
            resolver.worktree_base_ref(&WorktreeBaseRefInput {
                project_id: input.project_id,
                project_path: input.project_path,
                worktree_path: input.worktree_path,
                branch: input.branch,
                is_main_checkout: input.is_main_checkout,
            })
        };
        case.assert_returns(&inputs.into_iter().map(base_ref).collect::<Vec<_>>());
    }
}

#[tokio::test]
async fn answers_with_what_a_command_says() {
    let agent = Agent::start().await;
    for case in cases("handled-commands") {
        let world = World::new(case.argument(0));
        let (command, selector, always): (String, Option<String>, bool) =
            (case.argument(1), case.argument(2), case.argument(3));
        let annotate = if always {
            Annotate::Always
        } else {
            Annotate::OtherProjects
        };
        let params: Map<_, _> = [("a".to_owned(), json!(1)), ("c".to_owned(), Value::Null)]
            .into_iter()
            .collect();
        let result = with_annotated_project(
            &world.resolver,
            selector.as_deref(),
            annotate,
            |project| async move {
                Ok(project
                    .call(&command, params, CallFacts::default(), "It failed")
                    .await)
            },
        );
        let result = as_json(&agent, result.await.unwrap()).await;
        case.assert_returns(&json!({ "result": result, "log": world.log.take() }));
    }
}

/// An answer as the agent reads it.
async fn as_json(agent: &Agent, result: ToolResult) -> Value {
    let reports = World::new(json!({})).reports;
    agent.give(move || {
        let mut tools = Toolbox::new("", Arc::clone(&reports), ToolCaller::External);
        let result = result.clone();
        tools.add(Definition::new("t"), move |_| {
            let result = result.clone();
            async move { Ok(result) }
        });
        tools.finish().unwrap()
    });
    agent.call("t", &json!({})).await
}

#[tokio::test]
async fn puts_a_notice_after_an_answer() {
    let agent = Agent::start().await;
    for case in cases("notice-lines") {
        let recorded: Value = case.argument(0);
        let text = |part: &Value, name: &str| part[name].as_str().unwrap().to_owned();
        let content = recorded["content"].as_array().unwrap().iter().map(|part| {
            if part["type"] == "text" {
                Content::Text(text(part, "text"))
            } else {
                Content::Image {
                    data: text(part, "data"),
                    mime_type: text(part, "mimeType"),
                }
            }
        });
        let result = ToolResult {
            content: content.collect(),
            is_error: recorded["isError"].as_bool(),
            ..ToolResult::default()
        };
        case.assert_returns(&as_json(&agent, append_notice_line(result, "Note.")).await);
    }
}

#[test]
fn shortens_names_and_counts_tasks() {
    for case in cases("sanitized-project-names") {
        case.assert_returns(&sanitize_project_name(&case.argument::<String>(0)));
    }
    for case in cases("task-counters") {
        let limit: Option<u32> = case.argument(0);
        let counter = limit.map_or_else(TaskCounter::default, TaskCounter::new);
        let reserved = (0..case.argument::<u32>(1))
            .filter(|_| counter.try_reserve())
            .count();
        case.assert_returns(&json!([reserved, counter.limit()]));
    }
}

fn pane(recorded: &Value) -> BrowserPaneStatus {
    let task_id = recorded["taskId"].as_str().unwrap().to_owned();
    BrowserPaneStatus {
        owner: browser_owner_kind(&task_id),
        entry: BrowserPaneEntry {
            session_id: "pane_1".to_owned(),
            owner_session_id: None,
            task_id,
            project_id: recorded["projectId"].as_str().map(str::to_owned),
            guest: 1,
            url: recorded["url"].as_str().map(str::to_owned),
            registered_at: 0,
            last_used_at: 0,
            kind: BrowserSurfaceKind::Pane,
            widget_size: None,
            visibility: BrowserPaneVisibility::Showing,
            moves: 0,
        },
        alive: recorded["alive"] == true,
        debugger_attached: false,
        command_terminal_slot: None,
    }
}

#[test]
fn tells_the_agent_about_the_server() {
    for case in cases("newer/server-instructions") {
        let projects = World::new(case.argument(0))
            .resolver
            .list_projects()
            .unwrap();
        let browser: Option<Value> = case.argument(1);
        let panes: Option<Vec<_>> = browser.as_ref().map(|browser| {
            browser["panes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(pane)
                .collect()
        });
        let browser = panes.as_ref().map(|panes| BrowserInstructions {
            owner: browser
                .as_ref()
                .and_then(|browser| browser["owner"].as_str()),
            panes,
        });
        let options = ServerInstructionsOptions {
            browser,
            design_role: case.argument::<DesignRole>(2),
            can_start_workflows: case.argument(3),
        };
        case.assert_returns(&build_server_instructions(&projects, options));
    }
}

/// An agent of Claude keeps 2048 characters, so what it has to know comes before that.
#[test]
fn names_the_tool_that_saves_a_workflow_before_the_list_of_projects() {
    let projects = World::new(json!({})).resolver.list_projects().unwrap();
    let text = |can_start_workflows| {
        let options = ServerInstructionsOptions {
            browser: None,
            design_role: DesignRole::Unset,
            can_start_workflows,
        };
        build_server_instructions(&projects, options)
    };
    let everyone = text(true);
    let line = everyone.find("WORKFLOWS: ").unwrap();
    assert!(everyone[line..].contains("kangentic_start_workflow once they ask to start"));
    assert!(line < everyone.find("Registered projects").unwrap());
    // The agent that plans one workflow has no tool to start it.
    assert!(!text(false).contains("kangentic_start_workflow"));
}

#[tokio::test]
async fn binds_the_workflow_agent_to_its_workflow() {
    const TOOLS: [(&str, Access, &[&str]); 7] = [
        (
            "kangentic_save_workflow",
            Access::Mutating,
            &["workflow", "project", "title"],
        ),
        (
            "kangentic_link_workflow_tasks",
            Access::Mutating,
            &["title"],
        ),
        ("kangentic_request_project_access", Access::Mutating, &[]),
        (
            "kangentic_get_workflow",
            Access::ReadOnly,
            &["workflow", "project"],
        ),
        ("kangentic_list_tasks", Access::ReadOnly, &["project"]),
        ("kangentic_delete_task", Access::Mutating, &["project"]),
        ("kangentic_browser_console", Access::ReadOnly, &["project"]),
    ];
    let agent = Agent::start().await;
    for case in cases("workflow-agent-tools") {
        let world = World::new(json!({}));
        let (log, reports) = (world.log.clone(), Arc::clone(&world.reports));
        agent.give(move || {
            let mut tools = Toolbox::for_workflow_agent("", Arc::clone(&reports), "workflow-1");
            for (name, access, fields) in TOOLS {
                let arguments = fields.iter().fold(object(), |arguments, field| {
                    arguments.field(*field, string().optional().describe(format!("The {field}")))
                });
                let log = log.clone();
                tools.add(
                    Definition::new(name).arguments(arguments).access(access),
                    move |call| {
                        log.push(json!({ "name": name, "args": call.arguments }));
                        async { Ok(ToolResult::default()) }
                    },
                );
            }
            tools.finish().unwrap()
        });
        let listed = agent.list().await;
        let schemas: Vec<_> = listed
            .iter()
            .map(|tool| json!([tool["name"], tool["inputSchema"]["properties"]]))
            .collect();
        for tool in &listed {
            agent
                .call(tool["name"].as_str().unwrap(), &case.argument(0))
                .await;
        }
        case.assert_returns(&json!({ "calls": world.log.take(), "schemas": schemas }));
    }
    for case in cases("workflow-agent-use") {
        case.assert_returns(&workflow_agent_may_use(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
}
