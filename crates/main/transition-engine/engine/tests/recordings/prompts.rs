use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_executor::block_on;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_launch::launch::ShimLaunchStrategy;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, ReportDetails,
};
use kangentic_db_repositories::{IsolatedRunRecord, RepositoryError};
use kangentic_git_core::worktree::worktree_head::{CommitSubject, CommitsSince};
use kangentic_pty_lifecycle::terminal_submit::{InjectionCommand, InjectionVerifyMode};
use kangentic_shared_types::{
    Number, SessionRecord, SessionUsage, SubmissionContext, SubmissionContextType, Swimlane, Task,
};
use kangentic_transition_engine::agent::{Agent, Asked, ResumePromptDelivery, SubmissionVerifier};
use kangentic_transition_engine::messages::injection_plan::{
    EffortReports, InjectionPlanInput, PlanModeFacts, ReportedEffort, RestartInput,
    SourceEffortInput, prepare_injection_plan, resolve_reported_effort, resolve_restart_reason,
    resolve_source_effort, resolve_target_settings, restart_phase_for,
};
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::resume::resume_prompt_delivery::{
    PromptLaunch, fresh_prompt_rides_command_line, fresh_prompt_typed_for_length,
    prompt_may_be_typed_instead, prompt_rides_command_line, resume_prompt_rides_command_line,
    text_left_to_type,
};
use kangentic_transition_engine::resume::return_recap::{
    ColumnReply, ReturnRecapFacts, ReturnRecapSources, format_return_recap, gather_return_recap,
    main_conversation_left_at, return_recap_opening_for, within_budget,
};
use kangentic_transition_engine::spawn::spawn_intent::{
    SpawnIntentOptions, is_resume_eligible, resolve_spawn_intent,
};
use kangentic_transition_engine::spawn::spawn_preamble::SpawnPreambleProjectDefaults;
use kangentic_transition_engine::spawn::spawn_progress::{RunningJob, SpawnPhase, SpawnProgress};
use serde::Deserialize;
use serde_json::{Value, json};

use super::cases;
use super::harness::{Log, TestRows, TestThread};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentFacts {
    delivery: ResumePromptDelivery,
    #[serde(default)]
    stated_mode_wins: bool,
    #[serde(default)]
    resume_keeps_model: bool,
    verifies_slash: Option<bool>,
    escalates: Option<bool>,
    needs_id: Option<bool>,
    verifier: Option<Vec<String>>,
}

struct TestAgent {
    facts: AgentFacts,
    asked: Rc<RefCell<Vec<SubmissionContext>>>,
}

impl Agent for TestAgent {
    fn types_fresh_prompt(&self) -> bool {
        false
    }

    fn stops_background_sessions(&self) -> bool {
        false
    }

    fn resolve_resumable_session_id<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, String>> {
        None
    }

    fn locate_resume_history_file<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, Option<String>>> {
        None
    }

    fn on_project_relocated<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, ()>> {
        None
    }

    fn prove_conversation_gone<'a>(
        &'a self,
        _: kangentic_transition_engine::agent::GoneConversation<'a>,
    ) -> Option<
        kangentic_transition_engine::agent::Asked<
            'a,
            kangentic_transition_engine::agent::ConversationProof,
        >,
    > {
        None
    }

    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        self.facts.delivery
    }

    fn locate_session_history_file<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliPlace>,
        _: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        unreachable!()
    }

    fn stated_permission_mode_wins_on_resume(&self) -> bool {
        self.facts.stated_mode_wins
    }

    fn resume_keeps_session_model(&self) -> bool {
        self.facts.resume_keeps_model
    }

    fn can_verify_slash_submission(&self) -> bool {
        self.facts.verifies_slash.unwrap_or(true)
    }

    fn can_escalate_on_verification_failure(&self) -> bool {
        self.facts.escalates.unwrap_or(true)
    }

    fn requires_agent_session_id_for_verification(&self) -> bool {
        self.facts.needs_id.unwrap_or(true)
    }

    fn submission_verifier(&self, kind: SubmissionContextType) -> Option<SubmissionVerifier> {
        assert_eq!(kind, SubmissionContextType::CommandInjection);
        let shown = self.facts.verifier.clone()?;
        let asked = Rc::clone(&self.asked);
        Some(Rc::new(move |context| {
            let SubmissionContext::CommandInjection {
                agent_session_id, ..
            } = &context
            else {
                panic!("not a command");
            };
            let is_shown = shown.contains(&agent_session_id.clone().unwrap_or_default());
            asked.borrow_mut().push(context);
            Box::pin(async move { Ok(is_shown) })
        }))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Ask {
    Later(u64),
    Command(String, f64, InjectionVerifyMode),
    Statement([String; 1]),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanInput {
    agent: Option<AgentFacts>,
    rows: Option<Vec<String>>,
    task: Task,
    to_lane: Option<Swimlane>,
    project: Option<SpawnPreambleProjectDefaults>,
    auto_command: Option<String>,
    live_effort: Option<String>,
    first_reported_effort: Option<String>,
    plan_mode: Option<PlanModeFacts>,
    #[serde(default)]
    asks: Vec<Ask>,
}

#[test]
fn plans_what_a_move_asks_of_a_running_agent() {
    for case in cases("injection-plan") {
        let input: PlanInput = case.argument(0);
        let thread = TestThread::starting_at(1_766_480_887_654);
        let asked = Rc::default();
        let agent = input.agent.map(|facts| TestAgent {
            facts,
            asked: Rc::clone(&asked),
        });
        let database = input.rows.as_deref().map(TestRows::with_rows);
        let rows = database
            .clone()
            .map(|database| -> Rc<dyn ProjectRows> { database });
        let plan = prepare_injection_plan(&InjectionPlanInput {
            agent: agent.as_ref().map(|agent| -> &dyn Agent { agent }),
            rows: rows.as_ref(),
            timers: &thread.main.timers,
            task: &input.task,
            to_lane: input.to_lane.as_ref(),
            project: input.project.as_ref(),
            auto_command: input.auto_command.as_deref(),
            reported_effort: &ReportedEffort {
                live_effort: input.live_effort,
                first_reported_effort: input.first_reported_effort,
            },
            plan_mode: input.plan_mode.as_ref(),
        })
        .unwrap();
        let Some(plan) = plan else {
            case.assert_returns(&Value::Null);
            continue;
        };
        let mut answers = Vec::new();
        for ask in input.asks {
            match ask {
                Ask::Later(milliseconds) => thread.advance(milliseconds),
                Ask::Statement([statement]) => database.as_ref().unwrap().execute(&statement),
                Ask::Command(text, sent_at, mode) => {
                    let verifier = plan.verifier.as_ref().unwrap();
                    answers.push(block_on(verifier(&text, sent_at, mode)).unwrap());
                }
            }
        }
        case.assert_returns(&json!({
            "sequence": plan.sequence.iter().map(command_json).collect::<Vec<_>>(),
            "verifies": plan.verifier.is_some(),
            "restartReason": plan.restart_reason,
            "answers": answers,
            "asked": asked.take(),
        }));
    }
}

#[test]
fn compares_the_settings_of_two_columns() {
    struct Reports(HashMap<String, SessionUsage>, HashMap<String, String>);
    impl EffortReports for Reports {
        fn usage(&self, session_id: &str) -> Option<SessionUsage> {
            self.0.get(session_id).cloned()
        }
        fn first_reported_effort(&self, session_id: &str) -> Option<String> {
            self.1.get(session_id).cloned()
        }
    }
    for case in cases("reported-effort") {
        let reports = Reports(case.argument(0), case.argument(1));
        let session_id: Option<String> = case.argument(2);
        case.assert_returns(&resolve_reported_effort(&reports, session_id.as_deref()));
    }
    let text =
        |input: &Value, name: &str| input.get(name).and_then(Value::as_str).map(str::to_owned);
    for case in cases("source-effort") {
        let input: Value = case.argument(0);
        let [task, live, first, applied, target] = [
            "taskEffortOverride",
            "liveEffort",
            "firstReportedEffort",
            "appliedEffort",
            "targetEffort",
        ]
        .map(|name| text(&input, name));
        case.assert_returns(&resolve_source_effort(&SourceEffortInput {
            task_effort_override: task.as_deref(),
            live_effort: live.as_deref(),
            first_reported_effort: first.as_deref(),
            applied_effort: applied.as_deref(),
            target_effort: target.as_deref(),
        }));
    }
    for case in cases("restart-reason") {
        let input: Value = case.argument(0);
        let [source_model, target_model, source_effort, target_effort] =
            ["sourceModel", "targetModel", "sourceEffort", "targetEffort"]
                .map(|name| text(&input, name));
        let flag = |name: &str| input.get(name).and_then(Value::as_bool);
        let reason = resolve_restart_reason(&RestartInput {
            source_model: source_model.as_deref(),
            target_model: target_model.as_deref(),
            source_effort: source_effort.as_deref(),
            target_effort: target_effort.as_deref(),
            source_plan_mode: flag("sourcePlanMode"),
            target_plan_mode: flag("targetPlanMode"),
            resume_keeps_session_model: flag("resumeKeepsSessionModel").unwrap_or_default(),
        });
        case.assert_returns(&reason.map(|reason| (reason, restart_phase_for(reason).as_str())));
    }
    for case in cases("target-settings") {
        let task: Task = case.argument(0);
        let lane: Option<Swimlane> = case.argument(1);
        let project: Option<SpawnPreambleProjectDefaults> = case.argument(2);
        case.assert_returns(&resolve_target_settings(
            &task,
            lane.as_ref(),
            project.as_ref(),
        ));
    }
}

#[test]
fn continues_the_conversation_of_a_task() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Options {
        task_id: String,
        session_type: String,
        isolated_swimlane_id: Option<String>,
        prompt_template: Option<String>,
        template_vars: TemplateVars,
        resume_prompt: Option<String>,
        #[serde(default)]
        force_fresh: bool,
    }
    for case in cases("is-resume-eligible") {
        let record: Option<SessionRecord> = case.argument(0);
        case.assert_returns(&is_resume_eligible(record.as_ref()));
    }
    for case in cases("spawn-intent") {
        let statements: Option<Vec<String>> = case.argument(0);
        let options: Options = case.argument(1);
        let options = SpawnIntentOptions {
            task_id: &options.task_id,
            session_type: &options.session_type,
            isolated_swimlane_id: options.isolated_swimlane_id.as_deref(),
            prompt_template: options.prompt_template.as_deref(),
            template_vars: &options.template_vars,
            resume_prompt: options.resume_prompt.as_deref(),
            force_fresh: options.force_fresh,
        };
        let intent = match statements {
            None => resolve_spawn_intent(None, &options),
            Some(statements) => {
                let rows: Rc<dyn ProjectRows> = TestRows::with_rows(&statements);
                rows.sessions(|sessions| resolve_spawn_intent(Some(sessions), &options))
            }
        }
        .unwrap();
        let grid = intent.restored_grid;
        case.assert_returns(&json!({
            "mode": intent.mode,
            "agentSessionId": intent.agent_session_id,
            "prompt": intent.prompt,
            "retireRecordId": intent.retire_record_id,
            "resumeFromCwd": intent.resume_from_cwd,
            "restoredGrid": grid.map(|grid| json!({ "cols": grid.cols, "rows": grid.rows })),
            "retiredPermissionMode": intent.retired_permission_mode,
        }));
    }
}

/// The original's own answer for the prompt of one start.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rules {
    is_slash_command: bool,
}

/// A command as the recordings have it.
pub fn command_json(command: &InjectionCommand) -> Value {
    let mut json = json!({ "text": command.text, "verify": command.verify });
    if let Some(escalatable) = command.escalatable {
        json["escalatable"] = escalatable.into();
    }
    json
}

fn launch_strategy(name: &str) -> ShimLaunchStrategy {
    match name {
        "unchanged" => ShimLaunchStrategy::Unchanged,
        "ps1-sibling" => ShimLaunchStrategy::Ps1Sibling,
        "sh-sibling" => ShimLaunchStrategy::ShSibling,
        "flattened-prompt" => ShimLaunchStrategy::FlattenedPrompt,
        other => panic!("no launch strategy {other}"),
    }
}

/// A long prompt is recorded as its pieces.
fn spelled_out(pieces: &[(String, usize)]) -> String {
    pieces
        .iter()
        .map(|(piece, count)| piece.repeat(*count))
        .collect()
}

#[test]
fn puts_a_message_on_the_command_line_or_types_it() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        prompt: Vec<(String, usize)>,
        agent_path: String,
        shell: String,
        platform: Option<String>,
        #[serde(default)]
        may_be_typed: bool,
        on_host: Option<bool>,
        #[serde(default)]
        resuming: bool,
        adapter: Option<Value>,
    }
    struct Typist(bool);
    impl Agent for Typist {
        fn stated_permission_mode_wins_on_resume(&self) -> bool {
            false
        }

        fn resume_keeps_session_model(&self) -> bool {
            false
        }

        fn can_verify_slash_submission(&self) -> bool {
            true
        }

        fn can_escalate_on_verification_failure(&self) -> bool {
            true
        }

        fn stops_background_sessions(&self) -> bool {
            false
        }

        fn resolve_resumable_session_id<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
        ) -> Option<kangentic_transition_engine::agent::Asked<'a, String>> {
            None
        }

        fn locate_resume_history_file<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
        ) -> Option<kangentic_transition_engine::agent::Asked<'a, Option<String>>> {
            None
        }

        fn on_project_relocated<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> Option<kangentic_transition_engine::agent::Asked<'a, ()>> {
            None
        }

        fn prove_conversation_gone<'a>(
            &'a self,
            _: kangentic_transition_engine::agent::GoneConversation<'a>,
        ) -> Option<
            kangentic_transition_engine::agent::Asked<
                'a,
                kangentic_transition_engine::agent::ConversationProof,
            >,
        > {
            None
        }

        fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
            ResumePromptDelivery::CommandLine
        }

        fn locate_session_history_file<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: Option<&'a CliPlace>,
            _: Option<&'a str>,
        ) -> Asked<'a, Option<String>> {
            unreachable!()
        }
        fn types_fresh_prompt(&self) -> bool {
            self.0
        }
    }
    fn launch_of(input: &Input, platform: Platform) -> PromptLaunch<'_> {
        PromptLaunch {
            agent_path: &input.agent_path,
            shell: &input.shell,
            launch_strategy: ShimLaunchStrategy::Unchanged,
            may_be_typed: input.may_be_typed,
            on_host: input.on_host.unwrap_or_default(),
            platform,
        }
    }
    for case in cases("fresh-prompt-rides") {
        let input: Input = case.argument(0);
        let platform = match input.platform.as_deref() {
            Some("win32") => Platform::Windows,
            Some("linux") => Platform::Linux,
            _ => Platform::MacOs,
        };
        let prompt = spelled_out(&input.prompt);
        case.assert_returns(&fresh_prompt_rides_command_line(
            &prompt,
            &input.agent_path,
            &input.shell,
            platform,
        ));
    }
    for case in cases("fresh-prompt-typed") {
        let (input, rules): (Input, Rules) = (case.argument(0), case.argument(1));
        let launch = launch_of(&input, Platform::Windows);
        case.assert_returns(&fresh_prompt_typed_for_length(
            &move |_: &str| rules.is_slash_command,
            &spelled_out(&input.prompt),
            &launch,
        ));
    }
    for case in cases("prompt-rides") {
        let (input, rules): (Input, Rules) = (case.argument(0), case.argument(1));
        let launch = launch_of(&input, Platform::Linux);
        let agent = Typist(
            input
                .adapter
                .as_ref()
                .unwrap()
                .get("freshPromptDelivery")
                .is_some(),
        );
        let prompt = spelled_out(&input.prompt);
        let rides = prompt_rides_command_line(
            &move |_: &str| rules.is_slash_command,
            &agent,
            &prompt,
            input.resuming,
            &launch,
        );
        case.assert_returns(&rides);
    }
}

#[test]
fn types_what_a_start_could_not_send() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Resume {
        delivery: ResumePromptDelivery,
        prompt: String,
        launch_strategy: String,
        shell: Option<String>,
    }
    #[derive(Default, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Outcome {
        typed_opening: Option<String>,
        unsent_prompt: Option<String>,
    }
    for case in cases("resume-prompt-rides") {
        let input: Resume = case.argument(0);
        let strategy = launch_strategy(&input.launch_strategy);
        case.assert_returns(&resume_prompt_rides_command_line(
            input.delivery,
            &input.prompt,
            strategy,
            input.shell.as_deref(),
        ));
    }
    for case in cases("prompt-may-be-typed") {
        let (input, rules): (Value, Rules) = (case.argument(0), case.argument(1));
        let flag = |name: &str| input[name].as_bool().unwrap();
        let prompt = input["prompt"].as_str().unwrap();
        let answer = prompt_may_be_typed_instead(
            &move |_: &str| rules.is_slash_command,
            prompt,
            flag("resuming"),
            flag("mayBeTyped"),
        );
        case.assert_returns(&answer);
    }
    for case in cases("text-left-to-type") {
        let outcome: Outcome = case.argument::<Option<Outcome>>(0).unwrap_or_default();
        let left = text_left_to_type(
            outcome.typed_opening.as_deref(),
            outcome.unsent_prompt.as_deref(),
        );
        case.assert_returns(&left);
    }
}

fn commits_of(value: &Value) -> Option<CommitsSince> {
    let commits = value.get("commits")?.as_array()?.iter().map(|commit| {
        let text = |name: &str| commit[name].as_str().unwrap().to_owned();
        CommitSubject {
            sha: text("sha"),
            subject: text("subject"),
        }
    });
    Some(CommitsSince {
        head: value["head"].as_str()?.to_owned(),
        commits: commits.collect(),
        omitted: value["omitted"].as_u64()?,
    })
}

struct RecapFakes {
    columns: HashMap<String, String>,
    commits: Value,
    replies: HashMap<String, String>,
    asked: RefCell<Vec<Value>>,
}

fn unless_it_throws<T: 'static>(
    throws: bool,
    value: Option<T>,
) -> LocalBoxFuture<'static, Result<Option<T>, Caught>> {
    Box::pin(async move {
        if throws {
            Err(Caught::named("Error", "cannot read"))
        } else {
            Ok(value)
        }
    })
}

impl ReturnRecapSources for RecapFakes {
    fn commits_since(
        &self,
        cwd: &str,
        from_sha: &str,
        limit: u32,
    ) -> LocalBoxFuture<'static, Result<Option<CommitsSince>, Caught>> {
        self.asked.borrow_mut().push(json!([cwd, from_sha, limit]));
        unless_it_throws(self.commits == "throws", commits_of(&self.commits))
    }

    fn final_reply(
        &self,
        run: &IsolatedRunRecord,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        self.asked.borrow_mut().push(run.id.clone().into());
        let reply = self.replies.get(&run.id).cloned();
        unless_it_throws(reply.as_deref() == Some("throws"), reply)
    }

    fn column_name(&self, swimlane_id: &str) -> Option<String> {
        self.columns.get(swimlane_id).cloned()
    }
}

fn facts_json(facts: &ReturnRecapFacts) -> Value {
    let commits = facts.commits.as_ref().map(|commits| {
        let list: Vec<_> = commits
            .commits
            .iter()
            .map(|commit| json!({ "sha": commit.sha, "subject": commit.subject }))
            .collect();
        json!({ "head": commits.head, "omitted": commits.omitted, "commits": list })
    });
    json!({ "columns": facts.columns, "commits": commits, "replies": facts.replies })
}

#[test]
fn tells_a_conversation_what_it_missed() {
    for case in cases("main-conversation-left-at") {
        let record: SessionRecord = case.argument(0);
        case.assert_returns(&main_conversation_left_at(&record));
    }
    for case in cases("gather-return-recap") {
        let runs: Vec<Value> = case.argument(0);
        let text = |run: &Value, name: &str| run[name].as_str().map(str::to_owned);
        let runs: Vec<IsolatedRunRecord> = runs
            .iter()
            .map(|run| IsolatedRunRecord {
                id: text(run, "id").unwrap(),
                isolated_swimlane_id: text(run, "isolated_swimlane_id"),
                agent_session_id: text(run, "agent_session_id"),
                start_head_sha: text(run, "start_head_sha"),
                started_at: text(run, "started_at").unwrap(),
            })
            .collect();
        let sources: Value = case.argument(2);
        let map = |name: &str| serde_json::from_value(sources[name].clone()).unwrap();
        let fakes = RecapFakes {
            columns: map("columns"),
            commits: sources["commits"].clone(),
            replies: map("replies"),
            asked: RefCell::default(),
        };
        let facts = block_on(gather_return_recap(
            "/repo",
            &runs,
            case.argument(1),
            &fakes,
        ));
        case.assert_result(&facts.map(
            |facts| json!({ "facts": facts.as_ref().map(facts_json), "asked": fakes.asked.take() }),
        ));
    }
    for case in cases("return-recap-opening") {
        let lead: Option<String> = case.argument(0);
        let rules: Rules = case.argument(2);
        let opening = return_recap_opening_for(lead.as_deref(), case.argument(1), |_| {
            rules.is_slash_command
        });
        case.assert_returns(&opening);
    }
    for case in cases("format-return-recap") {
        let facts: Value = case.argument(0);
        let replies: Vec<ColumnReply> = serde_json::from_value(facts["replies"].clone()).unwrap();
        let facts = ReturnRecapFacts {
            columns: serde_json::from_value(facts["columns"].clone()).unwrap(),
            commits: commits_of(&facts["commits"]),
            replies,
        };
        case.assert_returns(&format_return_recap(&facts, case.argument(1)));
    }
}

#[test]
fn gives_up_on_a_recap_that_takes_too_long() {
    #[derive(Default)]
    struct Reports(Mutex<Vec<Value>>);
    impl ErrorReports for Reports {
        fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
            let entry = json!([error.error().name, details.tags]);
            self.0.lock().unwrap().push(entry);
            true
        }
        fn is_shutting_down(&self) -> bool {
            false
        }
    }
    for case in cases("within-budget") {
        let settles_after: Option<u64> = case.argument(0);
        let (fails, budget): (bool, u64) = (case.argument(1), case.argument(2));
        let thread = TestThread::starting_at(0);
        let reports = Arc::new(Reports::default());
        let reporter = Arc::new(ChokepointReporter::new("handler_step", reports.clone()));
        let answer = Rc::new(RefCell::new(Value::Null));
        let failed_at = Rc::new(RefCell::new(Number::ZERO));
        let work: LocalBoxFuture<'static, Result<&'static str, Caught>> = {
            let (main, failed_at) = (thread.main.clone(), Rc::clone(&failed_at));
            let (settle, settled) = tokio::sync::oneshot::channel();
            let timers = Rc::clone(&main.timers);
            let settle = RefCell::new(Some(settle));
            let settle = Rc::new(settle);
            if let Some(delay) = settles_after {
                let settle = Rc::clone(&settle);
                main.timers.after(Duration::from_millis(delay), move || {
                    settle.take().unwrap().send(()).unwrap();
                });
            }
            Box::pin(async move {
                let _unsettled = settle;
                settled.await.unwrap();
                *failed_at.borrow_mut() = super::harness::now_of(&timers);
                if fails {
                    Err(Caught::named("Error", "no git"))
                } else {
                    Ok("read")
                }
            })
        };
        {
            let (main, reporter, answer) = (
                thread.main.clone(),
                Arc::clone(&reporter),
                Rc::clone(&answer),
            );
            (thread.main.spawn)(Box::pin(async move {
                let budget = Duration::from_millis(budget);
                let value = within_budget(&main, &reporter, work, budget, "fallback").await;
                *answer.borrow_mut() = json!([super::harness::now_of(&main.timers), value]);
            }));
        }
        thread.advance(10_000);
        let reports: Vec<Value> = reports
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|report| {
                // The reporter adds a tag of its own, which the recording's stand-in does not.
                let tags = json!({ "area": report[1]["area"], "step": report[1]["step"] });
                json!([*failed_at.borrow(), report[0], tags])
            })
            .collect();
        case.assert_returns(&json!({ "answer": answer.take(), "reports": reports }));
    }
}

#[test]
fn shows_how_far_a_start_is() {
    for case in cases("phase-label") {
        let name: String = case.argument(0);
        let phase = SpawnPhase::ALL.iter().find(|phase| phase.as_str() == name);
        case.assert_returns(&phase.unwrap().label());
    }
    for case in cases("spawn-progress") {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let thread = TestThread::starting_at(0);
        let log = Log::default();
        let sent = log.clone();
        let progress = SpawnProgress::new(
            Rc::clone(&thread.main.timers),
            Rc::new(move |id, label| sent.push(json!(["task:spawnProgress", id, label]))),
        );
        let (transitions, changes) = (log.clone(), log.clone());
        let mut listening = vec![
            progress.on_transition(Rc::new(move |id, active| {
                transitions.push(json!(["transition", id, active]));
            })),
            progress.on_change(Rc::new(move |id, label| {
                changes.push(json!(["change", id, label]));
            })),
        ];
        let mut claims = HashMap::new();
        for step in &steps {
            let text = |index: usize| step[index].as_str().unwrap();
            match text(0) {
                "wait" => thread.advance(step[1].as_u64().unwrap()),
                "emit" => {
                    let phase = SpawnPhase::ALL
                        .iter()
                        .find(|phase| phase.as_str() == text(2));
                    progress.emit(text(1), *phase.unwrap());
                }
                "waiting" => {
                    let running = step
                        .get(3)
                        .filter(|job| job.is_object())
                        .map(|job| RunningJob {
                            label: job["label"].as_str().unwrap(),
                            elapsed: Duration::from_millis(job["elapsedMs"].as_u64().unwrap()),
                        });
                    let ahead = usize::try_from(step[2].as_u64().unwrap()).unwrap();
                    progress.emit_waiting(text(1), ahead, running);
                }
                "callback" => (progress.callback(text(1)))(text(2)),
                "clear" => progress.clear(text(1)),
                "claim" => {
                    claims.insert(text(1), progress.claim(text(2)));
                }
                "claimed" => (claims[text(1)].on_progress)(text(2)),
                "release" => claims[text(1)].release(),
                "probe" => log.push(json!(["probe", progress.begin_stale_probe(text(1))])),
                "touch" => progress.touch_stale_probe(text(1)),
                "note" => {
                    let generation = step.get(3).and_then(Value::as_u64);
                    progress.set_stale_note(text(1), text(2), generation);
                }
                "labels" => log.push(json!(["labels", progress.in_flight()])),
                "noteOnceBegun" => {
                    let (progress_again, note) = (Rc::downgrade(&progress), text(1).to_owned());
                    listening.push(progress.on_transition(Rc::new(move |id, active| {
                        if active {
                            progress_again
                                .upgrade()
                                .unwrap()
                                .set_stale_note(id, &note, None);
                        }
                    })));
                }
                "stopLater" => {
                    let later = Rc::new(RefCell::new(None));
                    let (stops, stop_log, later_log) =
                        (Rc::clone(&later), log.clone(), log.clone());
                    listening.push(progress.on_change(Rc::new(move |id, _| {
                        stop_log.push(json!(["stops-later", id]));
                        drop(stops.take());
                    })));
                    let next = progress
                        .on_change(Rc::new(move |id, _| later_log.push(json!(["later", id]))));
                    later.replace(Some(next));
                }
                "stopListening" => listening.clear(),
                other => panic!("no step {other}"),
            }
        }
        case.assert_returns(&log.take());
    }
}

/// A move while the project closes fails as the original's does.
#[test]
fn says_that_the_database_is_closed() {
    struct Closed;
    impl ProjectRows for Closed {
        fn with(
            &self,
            _: &mut dyn FnMut(
                &rusqlite::Connection,
                &dyn kangentic_database::Stamps,
            ) -> Result<(), RepositoryError>,
        ) -> Result<(), RepositoryError> {
            Ok(())
        }
    }
    let rows: Rc<dyn ProjectRows> = Rc::new(Closed);
    let read = rows.sessions(|sessions| sessions.get_latest_for_task("task-1"));
    assert_eq!(
        read.unwrap_err().to_string(),
        "The database connection is not open"
    );
}

/// Sessions that cannot be read are not the same as none: a new conversation would leave the old one behind.
#[test]
fn a_start_whose_sessions_cannot_be_read_fails() {
    let rows = TestRows::with_rows(&[]);
    rows.execute("ALTER TABLE sessions RENAME TO elsewhere");
    let rows: Rc<dyn ProjectRows> = rows;
    let variables = TemplateVars::default();
    let options = SpawnIntentOptions {
        task_id: "task",
        session_type: "agent",
        isolated_swimlane_id: None,
        prompt_template: None,
        template_vars: &variables,
        resume_prompt: Some("Go on"),
        force_fresh: false,
    };
    let intent = rows.sessions(|sessions| resolve_spawn_intent(Some(sessions), &options));
    assert!(intent.is_err());
}
