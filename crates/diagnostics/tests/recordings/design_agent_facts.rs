//! What is kept of a Design agent: its conversation, its usage, and its sessions after they ended. The cases
//! are the ones of `design-agent-conversation.test.ts` and `design-agent-usage.test.ts`.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{
    CliPlace, CliTargets, SshCliPlace, WslCliPlace, WslShellSpec, WslTags,
};
use kangentic_agent_common::agent::wsl_distro::{NetworkingMode, WslDistroFacts, WslDistros};
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;
use kangentic_agent_launch::launch::ConversationResume;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::ChokepointReporter;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::DesignAgentUsageRepository;
use kangentic_diagnostics::artifacts::ArtifactError;
use kangentic_diagnostics::artifacts::design_agent_conversation::{
    DesignAgentConversation, DesignAgentConversations, REPORT_SOURCE,
};
use kangentic_diagnostics::artifacts::design_agent_record::{
    design_agent_session_records, find_design_agent_session_record,
};
use kangentic_diagnostics::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_diagnostics::artifacts::outside::{ArtifactAgent, DesignAdapter};
use kangentic_shared_types::{Number, Session, SessionUsage};
use serde_json::json;

use crate::artifact_app::{FakeAgent, FakeAgents, FakeDatabases, FakeSessions, PROJECT, Reports, session};
use crate::load;

#[test]
fn reads_the_conversation_a_task_keeps() {
    for case in load("design-agent-conversation") {
        let stored: Option<String> = case.argument(0);
        let parsed = DesignAgentConversation::parse(stored.as_deref());
        let text = parsed
            .as_ref()
            .map(|parsed| serde_json::to_string(parsed).unwrap());
        case.assert_returns(&json!({ "parsed": parsed, "text": text }));
    }
}

fn agents() -> Arc<FakeAgents> {
    let agents = Arc::new(FakeAgents::default());
    let claude = FakeAgent {
        session_type: "claude_agent",
        ..FakeAgent::default()
    };
    agents.add("claude", claude);
    agents
}

#[test]
fn answers_for_sessions_that_ended() {
    let agents = agents();
    for case in load("design-agent-records") {
        let (rows, ids): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        let database = project_in_memory(&SystemStamps).unwrap();
        for row in rows {
            database.execute_batch(&row).unwrap();
        }
        let all = design_agent_session_records(&database, &*agents, "task-1", "/repos/app").unwrap();
        let find =
            |id: &String| find_design_agent_session_record(&database, &*agents, id, "/repos/app").unwrap();
        let found: Vec<_> = ids.iter().map(find).collect();
        case.assert_returns(&json!({ "all": all, "found": found }));
    }
}

/// Nothing here may start a program.
struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

struct NoTags;

impl WslTags for NoTags {
    fn list_in_wsl_env(&self, environment: Environment, _: &[String], _: Option<&str>) -> Environment {
        environment
    }

    fn parse_wsl_shell_spec(&self, _shell: &str) -> Option<WslShellSpec> {
        None
    }

    fn parse_default_distro(&self, _output: &str) -> Option<String> {
        None
    }
}

/// The places of a CLI, with no distro running.
pub fn cli_targets() -> Arc<CliTargets> {
    let off_main = Arc::new(OffMain::new(Arc::new(NoProcesses), Platform::Windows, None));
    let nothing_runs = Arc::new(|_args, _timeout| {
        let none = ExecOutput {
            stdout: String::new(),
            stderr: String::new(),
        };
        Box::pin(async move { Ok(none) }) as _
    });
    let distros = Arc::new(WslDistros::new(nothing_runs, Arc::new(SystemClock)));
    Arc::new(CliTargets::new(
        off_main,
        distros,
        Arc::new(NoTags),
        Platform::Windows,
    ))
}

pub fn wsl(distro: &str) -> CliPlace {
    CliPlace::Wsl(WslCliPlace {
        distro: distro.to_owned(),
        facts: WslDistroFacts {
            distro: distro.to_owned(),
            home_linux: "/home/dev".to_owned(),
            home_unc: format!(r"\\wsl.localhost\{distro}\home\dev"),
            unc_root: format!(r"\\wsl.localhost\{distro}"),
            interactive_path: String::new(),
            env: Default::default(),
            networking_mode: NetworkingMode::Unknown,
        },
        linux_cli_path: None,
    })
}

fn ssh() -> CliPlace {
    CliPlace::Ssh(SshCliPlace {
        host_id: "host-1".to_owned(),
        home: "/home/dev".to_owned(),
        shell_name: "bash".to_owned(),
        local_home: r"C:\hosts\1".to_owned(),
        roots: Vec::new(),
        linux_cli_path: None,
        files: None,
    })
}

fn conversation() -> DesignAgentConversation {
    DesignAgentConversation {
        agent_name: "claude".to_owned(),
        agent_session_id: "conversation-1".to_owned(),
        session_id: "session-1".to_owned(),
        cwd: "/work/trees/one".to_owned(),
        cli_target: None,
        account_id: None,
        last_turn_ms: None,
    }
}

struct Keeper {
    databases: Arc<FakeDatabases>,
    reports: Arc<Reports>,
    conversations: DesignAgentConversations,
}

fn keeper() -> Keeper {
    let (databases, reports) = (FakeDatabases::new(), Arc::new(Reports::default()));
    let reporter = Arc::new(ChokepointReporter::new(REPORT_SOURCE, reports.clone()));
    let conversations = DesignAgentConversations::new(databases.clone(), cli_targets(), reporter);
    Keeper {
        databases,
        reports,
        conversations,
    }
}

impl Keeper {
    fn kept(&self, task: &str) -> Option<DesignAgentConversation> {
        let stored = self
            .databases
            .tasks(|tasks| tasks.get_design_agent_conversation(task).unwrap());
        DesignAgentConversation::parse(stored.as_deref())
    }
}

#[test]
fn keeps_a_conversation_on_its_own_task() {
    let keeper = keeper();
    let (one, two) = (keeper.databases.add_task(), keeper.databases.add_task());
    assert!(keeper.conversations.store(PROJECT, &one, Some(&conversation())));
    assert_eq!(keeper.kept(&one), Some(conversation()));
    assert_eq!(keeper.kept(&two), None);
    // A project with no database keeps nothing, and that is no failure.
    assert!(!keeper.conversations.store("gone", &two, Some(&conversation())));
    assert!(keeper.conversations.store(PROJECT, &one, None));
    assert_eq!(keeper.kept(&one), None);
    assert!(keeper.reports.stages().is_empty());

    for conversation in [Some(&conversation()), None] {
        let closed = Caught::named("TypeError", "The database connection is not open");
        keeper.databases.break_project(PROJECT, closed.into());
        assert!(!keeper.conversations.store(PROJECT, &one, conversation));
    }
    let stages = keeper.reports.stages();
    assert_eq!(stages, ["conversation_record", "conversation_forget"]);
}

/// An agent that has the conversation, has lost it, or cannot say.
struct Historian {
    name: &'static str,
    takes_ids: bool,
    history: Result<Option<&'static str>, &'static str>,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl ArtifactAgent for Historian {
    fn session_type(&self) -> String {
        "agent".to_owned()
    }

    fn reads_transcripts(&self) -> bool {
        false
    }

    fn publishes_artifacts(&self) -> bool {
        false
    }

    fn remote_cli_name(&self) -> Option<String> {
        None
    }

    async fn is_installed(&self, _override_path: Option<&str>) -> Result<bool, ArtifactError> {
        Ok(true)
    }
}

#[async_trait]
impl DesignAdapter for Historian {
    fn name(&self) -> &str {
        self.name
    }

    fn conversation_resume(&self) -> ConversationResume {
        ConversationResume {
            supports_caller_session_id: self.takes_ids,
            ..ConversationResume::default()
        }
    }

    async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        _place: Option<&CliPlace>,
    ) -> Result<Option<String>, ArtifactError> {
        let mut asked = self.asked.lock().unwrap();
        asked.push(format!("{agent_session_id} in {cwd}"));
        match self.history {
            Ok(file) => Ok(file.map(str::to_owned)),
            Err(message) => Err(Caught::named("Error", message).into()),
        }
    }
}

#[tokio::test]
async fn resumes_only_what_the_agent_still_has() {
    let there = || Historian {
        name: "claude",
        takes_ids: true,
        history: Ok(Some("/home/dev/conversation-1.jsonl")),
        asked: Mutex::default(),
    };
    let stored_in = |place: &str| DesignAgentConversation {
        cli_target: Some(place.to_owned()),
        ..conversation()
    };
    let (ubuntu, host) = (
        stored_in(r#"{"kind":"wsl","distro":"Ubuntu"}"#),
        stored_in(r#"{"kind":"ssh","hostId":"host-1"}"#),
    );
    let gone = || Historian {
        history: Ok(None),
        ..there()
    };
    let other = Historian {
        name: "codex",
        ..there()
    };
    let takes_no_id = Historian {
        takes_ids: false,
        ..there()
    };
    let broken = Historian {
        history: Err("EACCES"),
        ..there()
    };
    // Which conversation, for which agent, where, whether it resumes, and whether the agent was asked.
    let cases = [
        (conversation(), there(), None, true, true),
        (conversation(), other, None, false, false),
        (conversation(), takes_no_id, None, false, false),
        (conversation(), there(), Some(wsl("Ubuntu")), false, false),
        (conversation(), gone(), None, false, true),
        (conversation(), broken, None, true, true),
        // A distro that is stopped is not started for a look, and a host is not asked.
        (ubuntu, gone(), Some(wsl("Ubuntu")), true, false),
        (host, gone(), Some(ssh()), true, false),
    ];
    let keeper = keeper();
    for (index, (conversation, agent, place, resumes, asks)) in cases.into_iter().enumerate() {
        let answer = keeper
            .conversations
            .can_resume(&conversation, &agent, "/work", place.as_ref());
        assert_eq!(answer.await, resumes, "case {index}");
        let asked = asks.then(|| "conversation-1 in /work".to_owned());
        assert_eq!(
            *agent.asked.lock().unwrap(),
            Vec::from_iter(asked),
            "case {index}"
        );
    }
    assert_eq!(keeper.reports.stages(), ["history_locate"]);
}

struct Meter {
    databases: Arc<FakeDatabases>,
    sessions: Arc<FakeSessions>,
    reports: Arc<Reports>,
    usage: DesignAgentUsage,
}

type LedgerLeg = (String, Option<String>, Option<f64>, Option<String>);

impl Meter {
    fn new() -> Self {
        let (databases, reports) = (FakeDatabases::new(), Arc::new(Reports::default()));
        let sessions = Arc::new(FakeSessions::default());
        let reporter = Arc::new(ChokepointReporter::new(REPORT_SOURCE, reports.clone()));
        let usage = DesignAgentUsage::new(sessions.clone(), agents(), databases.clone(), reporter);
        Self {
            databases,
            sessions,
            reports,
            usage,
        }
    }

    /// What the agent of a session says it used by now.
    fn reads(&self, session: &str, cost: f64, tool_calls: u32, effort: Option<&str>) {
        let mut agents = self.sessions.agents.lock().unwrap();
        agents
            .entry(session.to_owned())
            .or_insert_with(|| "claude".to_owned());
        let mut model = json!({ "id": "model-id", "displayName": "Model" });
        if let Some(effort) = effort {
            model["effort"] = effort.into();
        }
        let usage: SessionUsage = serde_json::from_value(json!({
            "contextWindow": {
                "usedPercentage": 30, "usedTokens": 300_000, "cacheTokens": 0,
                "totalInputTokens": 300_000, "totalOutputTokens": 900, "contextWindowSize": 1_000_000,
            },
            "cost": { "totalCostUsd": cost, "totalDurationMs": 60_000 },
            "model": model,
        }))
        .unwrap();
        self.sessions
            .usage
            .lock()
            .unwrap()
            .insert(session.to_owned(), usage);
        *self.sessions.tool_calls.lock().unwrap() = tool_calls;
    }

    fn capture(&self, session: &Session) {
        self.databases
            .connection(|connection| self.usage.capture(connection, session));
    }

    fn rows(&self) -> Vec<kangentic_db_repositories::DesignAgentUsageRow> {
        self.databases.connection(|connection| {
            DesignAgentUsageRepository::new(connection, &SystemStamps)
                .list_for_task("task-1")
                .unwrap()
        })
    }

    /// The ledger every usage figure is read from.
    fn ledger(&self) -> Vec<LedgerLeg> {
        self.databases.connection(|connection| {
            let sql = "SELECT session_record_id, conversation_id, total_cost_usd, session_type FROM usage_history ORDER BY session_started_at, session_record_id";
            let mut statement = connection.prepare(sql).unwrap();
            let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?));
            statement
                .query_map([], read)
                .unwrap()
                .map(Result::unwrap)
                .collect()
        })
    }
}

/// A session of the Design agent of `task-1`.
fn designing(id: &str, conversation: Option<&str>) -> Session {
    let mut session = session(id, PROJECT);
    session.design_agent_for = Some(Some("task-1".to_owned()));
    session.agent_session_id = conversation.map(str::to_owned);
    session
}

#[test]
fn a_later_reading_replaces_the_one_before() {
    let meter = Meter::new();
    let session = designing("session-1", Some("conversation-1"));
    meter.reads("session-1", 1.5, 4, None);
    meter.capture(&session);
    meter.reads("session-1", 4.25, 19, None);
    // A reading with no conversation keeps the one that is there.
    let mut nameless = session;
    nameless.agent_session_id = None;
    meter.capture(&nameless);
    let [row] = &meter.rows()[..] else {
        panic!("one row");
    };
    let usage = &row.usage;
    assert_eq!(usage.conversation_id.as_deref(), Some("conversation-1"));
    assert_eq!(usage.agent.as_deref(), Some("claude"));
    assert_eq!(usage.model_id.as_deref(), Some("model-id"));
    assert_eq!(usage.model_display_name.as_deref(), Some("Model"));
    assert_eq!(usage.session_started_at, "2026-11-24T23:30:05.007Z");
    assert_eq!(usage.cumulative_duration_ms, Some(Number::new(60_000.0)));
    let counts = [
        usage.cumulative_cost_usd,
        usage.context_input_tokens,
        usage.context_output_tokens,
        usage.tool_call_count,
        usage.compaction_count,
    ];
    assert_eq!(counts.map(Number::get), [4.25, 300_000.0, 900.0, 19.0, 1.0]);
}

#[test]
fn a_resumed_conversation_is_counted_once() {
    let meter = Meter::new();
    meter.reads("session-1", 6.0, 0, None);
    meter.capture(&designing("session-1", Some("conversation-1")));
    meter.reads("session-2", 10.0, 0, None);
    let mut second = designing("session-2", Some("conversation-1"));
    second.started_at = "2026-11-25T04:00:00.000Z".to_owned();
    meter.capture(&second);
    let costs = meter
        .rows()
        .into_iter()
        .map(|row| row.usage.cumulative_cost_usd.get());
    assert_eq!(costs.collect::<Vec<_>>(), [6.0, 10.0]);
    let leg = |id: &str, cost: f64| {
        let (conversation, kind) = ("conversation-1".to_owned(), "claude_agent".to_owned());
        (id.to_owned(), Some(conversation), Some(cost), Some(kind))
    };
    assert_eq!(meter.ledger(), [leg("session-1", 6.0), leg("session-2", 4.0)]);
}

#[test]
fn a_session_with_no_conversation_stays_out_of_the_ledger() {
    let meter = Meter::new();
    meter.reads("session-1", 2.0, 0, None);
    meter.capture(&designing("session-1", None));
    assert_eq!((meter.rows().len(), meter.ledger().len()), (1, 0));
    // An agent the app does not know has no session type.
    let agents = &meter.sessions.agents;
    agents
        .lock()
        .unwrap()
        .insert("session-2".to_owned(), "no-such-agent".to_owned());
    meter.reads("session-2", 1.0, 0, None);
    meter.capture(&designing("session-2", Some("conversation-2")));
    assert_eq!(meter.ledger()[0].3, None);
}

#[test]
fn writes_the_effort_the_agent_says_or_the_one_it_was_started_with() {
    let meter = Meter::new();
    for id in ["started", "reported", "forgotten"] {
        meter.usage.record_effort(id, Some("high".to_owned()));
        meter.reads(id, 1.0, 0, (id == "reported").then_some("medium"));
    }
    meter.usage.forget_effort("forgotten");
    for id in ["started", "reported", "forgotten"] {
        meter.capture(&designing(id, Some(id)));
    }
    let efforts = meter
        .rows()
        .into_iter()
        .map(|row| (row.usage.session_id, row.usage.effort));
    let effort = |id: &str, effort: Option<&str>| (id.to_owned(), effort.map(str::to_owned));
    let expected = [
        effort("forgotten", None),
        effort("reported", Some("medium")),
        effort("started", Some("high")),
    ];
    assert_eq!(efforts.collect::<Vec<_>>(), expected);
}

#[test]
fn writes_only_what_a_design_agent_used() {
    let meter = Meter::new();
    meter
        .usage
        .capture_in_project(&designing("silent", Some("silent")));
    meter.reads("task", 3.0, 0, None);
    meter.usage.capture_in_project(&session("task", PROJECT));
    assert!(meter.rows().is_empty());
    meter.reads("session-1", 2.0, 0, None);
    let mut session = designing("session-1", Some("conversation-1"));
    session.project_id = "gone".to_owned();
    meter.usage.capture_in_project(&session);
    assert!(meter.rows().is_empty() && meter.reports.stages().is_empty());
    session.project_id = PROJECT.to_owned();
    meter.usage.capture_in_project(&session);
    assert_eq!(meter.rows().len(), 1);

    let drop = "DROP TABLE design_agent_usage";
    meter
        .databases
        .connection(|connection| connection.execute_batch(drop).unwrap());
    meter.usage.capture_in_project(&session);
    assert_eq!(meter.reports.stages(), ["usage_capture"]);
}
