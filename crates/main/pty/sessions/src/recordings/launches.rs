//! What a failed launch, a late session id and a start with no terminal report: `recordings/launches.ts`.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_activity_tracking::SessionIdCaptureSource;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_identity::CliIdentities;
use kangentic_agent_common::agent::cli::which::which_all;
use kangentic_agent_common::files::Files;
use kangentic_port_fixtures::Case;
use kangentic_pty_host::processes::agent_presence::AgentProcessPresence;
use kangentic_pty_lifecycle::launch_reports::{LaunchPlace, LaunchReports};
use kangentic_pty_lifecycle::lifecycle::session_id_manager::{
    FolderScanOutcome, NeverSettledBy, SessionIdCaptureOutcome,
};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::host_request_unanswered::{
    HOST_REQUEST_UNANSWERED_ERROR_NAME, HostRequestWait, note_host_request_wait,
};
use kangentic_shared_types::{LaunchStartPath, SessionStatus};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::registry::ManagedSession;
use crate::reports::abandoned::{record_abandoned_launches, report_abandoned_launches};
use crate::reports::history_view::HistoryViewReports;
use crate::reports::launch::facts::{
    exit_fact_tags, has_agent_own_run_evidence, has_agent_run_evidence,
    is_identified_failure_class, is_launch_retry_pointless, is_user_setup_failure_class,
    launch_never_started, launch_owes_agent_sign, launch_showed_no_agent, place_tag_of,
    shell_label_of, typed_line_unseen,
};
use crate::reports::launch::tags::put_trust;
use crate::reports::launch::{
    CaptureChecks, LAUNCH_ABANDON_MS, LaunchEndedBy, LaunchParts, LaunchReporter,
    LaunchRetryOutcome, LaunchStage, LaunchStep, OutputReader, OutputUnreadable, PreflightFailure,
    SessionLaunchFailure,
};
use crate::reports::output_class::LaunchOutputClass;
use crate::testing::disk::MemoryDisk;
use crate::testing::outside::{FakeOutside, Step, after};
use crate::testing::thrown::Thrown;
use crate::testing::{FakeMain, StoryLog};

/// `Read` of the recordings.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Read {
    text: Option<String>,
    after: u64,
}

/// One read for every look, or one for each in turn, of which the last stays.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Reads {
    InTurn(Vec<Option<Read>>),
    Each(Read),
}

/// `Checks` of the recordings.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Checks {
    store: Option<Answers>,
    login: Option<Answers>,
    hook_load: Option<Answers>,
    at_first_prompt: bool,
    read: Option<Reads>,
}

type Answers = Vec<Vec<Value>>;

/// The options of the step `launch`.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LaunchOptions {
    extra_tags: indexmap::IndexMap<String, String>,
    only_when_identified: bool,
    agent_process: Option<Vec<Value>>,
    unwatched: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
enum Outcome {
    #[serde(rename_all = "camelCase")]
    Late {
        captured_after_ms: f64,
        captured_at: f64,
        captured_by: SessionIdCaptureSource,
        filesystem_scan: String,
    },
    #[serde(rename_all = "camelCase")]
    Never {
        settled_by: String,
        settled_at: f64,
        filesystem_scan: String,
    },
}

fn scan_of(word: &str) -> FolderScanOutcome {
    match word {
        "none" => FolderScanOutcome::None,
        "pending" => FolderScanOutcome::Pending,
        "found" => FolderScanOutcome::Found,
        "empty" => FolderScanOutcome::Empty,
        "dropped" => FolderScanOutcome::Dropped,
        "failed" => FolderScanOutcome::Failed,
        _ => panic!("{word}"),
    }
}

impl From<Outcome> for SessionIdCaptureOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Late {
                captured_after_ms,
                captured_at,
                captured_by,
                filesystem_scan,
            } => Self::Late {
                captured_after_ms,
                captured_at,
                captured_by,
                filesystem_scan: scan_of(&filesystem_scan),
            },
            Outcome::Never {
                settled_by,
                settled_at,
                filesystem_scan,
            } => Self::Never {
                settled_by: if settled_by == "removed" {
                    NeverSettledBy::Removed
                } else {
                    NeverSettledBy::Ceiling
                },
                settled_at,
                filesystem_scan: scan_of(&filesystem_scan),
            },
        }
    }
}

/// `Preflight` of the recordings.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Preflight {
    cause: String,
    error: Option<Value>,
    agent: Option<String>,
    agent_cli_version: Option<String>,
    start_path: LaunchStartPath,
    #[serde(default)]
    already_counted: bool,
}

/// A row with its fields over those of a session that runs.
fn row_of(id: &str, fields: Map<String, Value>) -> Rc<ManagedSession> {
    let Value::Object(mut row) = json!({
        "id": id, "taskId": "task-one", "projectId": "project-one", "status": "running", "shell": "/bin/bash",
        "cwd": "/home/dev/project", "commandCwd": "/home/dev/project", "startedAt": "2023-11-14T22:13:20.000Z",
    }) else {
        unreachable!()
    };
    row.extend(fields);
    Rc::new(serde_json::from_value(Value::Object(row)).unwrap())
}

/// `Object.assign(row, fields)`
fn set(row: &ManagedSession, fields: Map<String, Value>) {
    fn put<T: DeserializeOwned>(cell: &Cell<T>, value: Value) {
        cell.set(serde_json::from_value(value).unwrap());
    }
    for (name, value) in fields {
        let moment = match name.as_str() {
            "status" => return_put(&row.status, value),
            "exitCode" => return_put(&row.exit_code, value),
            "overrideExitCode" => return_put(&row.override_exit_code, value),
            "intentionalExit" => return_put(&row.intentional_exit, value),
            "agentRanBy" => return_put(&row.agent_ran_by, value),
            "programStatus" => return_put(&row.program_status, value),
            "launchFailureNoted" => return_put(&row.launch_failure_noted, value),
            "hasUserInput" => return_put(&row.has_user_input, value),
            "hasSystemSubmit" => return_put(&row.has_system_submit, value),
            "exitedAt" => Some((&row.exited_at, value)),
            "firstOutputAt" => Some((&row.first_output_at, value)),
            "lastOutputAt" => Some((&row.last_output_at, value)),
            "agentOutputAt" => Some((&row.agent_output_at, value)),
            "altScreenEnteredAt" => Some((&row.alt_screen_entered_at, value)),
            "agentStartObservedAt" => Some((&row.agent_start_observed_at, value)),
            "agentEndSignaledAt" => Some((&row.agent_end_signaled_at, value)),
            "agentHookObservedAt" => Some((&row.agent_hook_observed_at, value)),
            "agentHookLineAt" => Some((&row.agent_hook_line_at, value)),
            "agentOwnEventAt" => Some((&row.agent_own_event_at, value)),
            "agentIdReportedAt" => Some((&row.agent_id_reported_at, value)),
            "agentRanAt" => Some((&row.agent_ran_at, value)),
            "readyCeilingAt" => Some((&row.ready_ceiling_at, value)),
            "promptObservedAt" => Some((&row.prompt_observed_at, value)),
            "launchFailureIdentifiedAt" => Some((&row.launch_failure_identified_at, value)),
            _ => panic!("no cell for {name}"),
        };
        if let Some((cell, value)) = moment {
            put(cell, value);
        }
    }

    fn return_put<'row, T: DeserializeOwned>(
        cell: &Cell<T>,
        value: Value,
    ) -> Option<(&'row Cell<Option<f64>>, Value)> {
        put(cell, value);
        None
    }
}

struct Player {
    fake: FakeMain,
    outside: FakeOutside,
    disk: Arc<MemoryDisk>,
    identities: Arc<CliIdentities>,
    reporter: Rc<LaunchReporter>,
    history: HistoryViewReports,
    rows: HashMap<String, Rc<ManagedSession>>,
    errors: HashMap<String, crate::reports::launch::PreflightError>,
    retries: HashMap<String, Box<dyn Fn(LaunchRetryOutcome)>>,
}

impl Player {
    fn new(
        rows: BTreeMap<String, Map<String, Value>>,
        files: BTreeMap<String, String>,
        platform: Platform,
    ) -> Self {
        let disk = Arc::new(MemoryDisk::new(files));
        // The recorder keeps a file in it.
        disk.create_directories("/config").unwrap();
        let fake = FakeMain::on(disk.clone());
        let outside = FakeOutside::new(&fake);
        let identities = Arc::new(CliIdentities::new(disk.clone()));
        let on_disk = disk.clone();
        let reporter = LaunchReporter::new(LaunchParts {
            main: fake.main(),
            errors: outside.errors(),
            usage: outside.usage(),
            identities: identities.clone(),
            find_program: Arc::new(move |name| -> BoxFuture<'static, Vec<String>> {
                let found = which_all(
                    &*on_disk,
                    &name,
                    Some("C:\\bin"),
                    Some(".EXE"),
                    "/",
                    platform,
                );
                std::future::ready(found).boxed()
            }),
            network: outside.network_check.clone(),
            host_gap: outside.gap(),
            platform,
        });
        Self {
            history: HistoryViewReports::new(outside.errors()),
            rows: rows
                .into_iter()
                .map(|(id, fields)| (id.clone(), row_of(&id, fields)))
                .collect(),
            errors: HashMap::new(),
            retries: HashMap::new(),
            fake,
            outside,
            disk,
            identities,
            reporter,
        }
    }

    fn row(&self, step: &Step) -> Rc<ManagedSession> {
        self.rows[step.text(1)].clone()
    }

    fn reader_of(&self, reads: Option<Reads>) -> Option<OutputReader> {
        let reads = match reads? {
            Reads::InTurn(reads) => reads,
            Reads::Each(read) => vec![Some(read)],
        };
        let (count, timers) = (Cell::new(0), self.fake.timers.clone());
        let log: StoryLog = self.fake.log.clone();
        Some(Rc::new(move || {
            log.note(json!(["reads the output"]));
            let read = &reads[count.replace(count.get() + 1).min(reads.len() - 1)];
            let read = read.clone().unwrap_or_default();
            after(
                &timers,
                read.after,
                read.text.ok_or(OutputUnreadable("unread".to_owned())),
            )
        }))
    }

    /// `checkOf` of the recordings. A check that fails is one that does not know.
    fn check_of<T: DeserializeOwned + 'static>(
        &self,
        answers: Option<Answers>,
        asks: &'static str,
    ) -> Option<impl Fn(Option<&str>) -> LocalBoxFuture<'static, T> + 'static> {
        let (answers, count) = (answers?, Cell::new(0));
        let (timers, log): (_, StoryLog) = (self.fake.timers.clone(), self.fake.log.clone());
        Some(move |phase: Option<&str>| {
            log.note(phase.map_or_else(|| json!([asks]), |phase| json!([asks, phase])));
            let answer = &answers[count.replace(count.get() + 1).min(answers.len() - 1)];
            let word = if answer[0] == "fails" {
                json!("unknown")
            } else {
                answer[0].clone()
            };
            let delay = answer.get(1).and_then(Value::as_u64).unwrap_or(0);
            after(&timers, delay, serde_json::from_value(word).unwrap())
        })
    }

    fn checks_of(&self, checks: Checks) -> CaptureChecks {
        let store = self.check_of(checks.store, "asks the store");
        let login = self.check_of(checks.login, "asks the login");
        let hook_load = self.check_of(checks.hook_load, "asks the hooks");
        CaptureChecks {
            store: store.map(|check| Rc::new(move || check(None)) as _),
            login: login.map(|check| Rc::new(move || check(None)) as _),
            hook_load: hook_load.map(|check| {
                Rc::new(
                    move |phase: kangentic_shared_types::SessionIdHookLoadPhase| {
                        check(Some(phase.as_str()))
                    },
                ) as _
            }),
            conversation_starts_at_first_prompt: checks.at_first_prompt,
            read_output: self.reader_of(checks.read),
        }
    }

    fn look(&self, row: &ManagedSession) -> Value {
        let mut trust = kangentic_analytics::analytics::run_state::Tags::new();
        put_trust(&mut trust, row);
        json!([
            self.reporter.launcher_tag(row),
            place_tag_of(row).as_str(),
            has_agent_run_evidence(row),
            has_agent_own_run_evidence(row),
            launch_never_started(row),
            exit_fact_tags(row),
            trust,
            row.launch_failure_noted.get(),
        ])
    }

    fn launch(&self, step: &Step) {
        let options: Option<LaunchOptions> = step.get(4);
        let options = options.unwrap_or_default();
        let agent_process = options.agent_process.map(|answer| {
            let presence = match answer[0].as_str().unwrap() {
                "present" => AgentProcessPresence::Present,
                "absent" => AgentProcessPresence::Absent,
                _ => AgentProcessPresence::Unknown,
            };
            let delay = answer.get(1).and_then(Value::as_u64).unwrap_or(0);
            after(&self.fake.timers, delay, presence).shared()
        });
        self.reporter
            .report_session_launch_failure(SessionLaunchFailure {
                session: self.row(step),
                stage: LaunchStage::from_text(step.text(2)).unwrap(),
                read_output: self.reader_of(step.get(3)),
                extra_tags: options.extra_tags,
                only_when_identified: options.only_when_identified,
                agent_process,
                is_unwatched: options.unwatched,
            });
    }

    fn preflight(&mut self, step: &Step) {
        let failure: Preflight = step.get(2);
        let error = failure.error.map(|error| {
            let made = |player: &Self| Thrown::error_of(error.clone(), &player.fake);
            if error.is_string() {
                return made(self);
            }
            let known = self.errors.get(step.text(1)).cloned();
            known.unwrap_or_else(|| {
                let error = made(self);
                self.errors.insert(step.text(1).to_owned(), error.clone());
                error
            })
        });
        self.reporter.report_preflight_failure(PreflightFailure {
            cause: &failure.cause,
            error,
            agent: failure.agent.as_deref(),
            agent_cli_version: failure.agent_cli_version.as_deref(),
            start_path: failure.start_path,
            is_already_counted: failure.already_counted,
        });
    }

    /// Notes the value once it is known.
    fn note_when(&self, answer: impl Future<Output = Value> + 'static) {
        let log = self.fake.log.clone();
        self.fake
            .main()
            .spawn(async move { log.note(answer.await) });
    }

    /// What the step answers.
    fn take(&mut self, step: &Step) -> Option<Value> {
        const ABANDONED: &str = "/config/abandoned.json";
        let reporter = self.reporter.clone();
        match step.name() {
            "write" => Files::write(&*self.disk, step.text(1), step.text(2).as_bytes()).unwrap(),
            "delete" => self.disk.remove_file(step.text(1)).unwrap(),
            "detected" => drop(self.identities.record(step.text(1))),
            "set" => set(&self.row(step), step.get(2)),
            "step" => reporter.log_step(
                &self.row(step),
                LaunchStep::from_text(step.text(2)).unwrap(),
            ),
            "tags" => return Some(json!(reporter.launch_tags_of(&self.row(step)))),
            "look" => return Some(self.look(&self.row(step))),
            "owes" => {
                let row = self.row(step);
                return Some(json!([
                    launch_showed_no_agent(&row),
                    launch_owes_agent_sign(&row),
                    typed_line_unseen(&row),
                ]));
            }
            "classified" => {
                return Some(json!(
                    reporter.classified_output_of(&self.row(step), step.text(2))
                ));
            }
            "launch" => self.launch(step),
            "stalled" => reporter.report_stalled_start(
                &self.row(step),
                self.reader_of(step.get(2)),
                step.get(3),
            ),
            "read" => {
                let (read, id) = (
                    self.row(step).launch_output_read.borrow().clone(),
                    step.text(1).to_owned(),
                );
                if let Some(read) = read {
                    self.note_when(async move { json!(["was", id, read.await]) });
                }
            }
            "recovered" => reporter.report_launch_recovered(&self.row(step)),
            "retry" => {
                let retry = reporter.launch_retry_reporter_of(&self.row(step));
                self.retries
                    .insert(step.text(1).to_owned(), Box::new(retry));
            }
            "retried" => {
                self.retries[step.text(1)](LaunchRetryOutcome::from_text(step.text(2)).unwrap())
            }
            "port" => reporter.report_pty_port_failure(),
            "preflight" => self.preflight(step),
            "opened" => {
                let row: Rc<dyn kangentic_pty_lifecycle::session_row::SessionRow> = self.row(step);
                reporter.note_session_id_capture_window_opened(&row);
            }
            "window" => {
                let checks = self.checks_of(step.get(2));
                reporter.note_session_id_capture_window_passed(&self.row(step), checks);
            }
            "settled" => {
                let outcome: Outcome = step.get(2);
                let status: Option<SessionStatus> = step.get(3);
                let read = self.reader_of(step.get(4));
                reporter.report_session_id_capture_outcome(
                    step.text(1),
                    outcome.into(),
                    status,
                    |_| read,
                );
            }
            "line" => reporter.note_typed_line_ran(&self.row(step)),
            "usual" => {
                return Some(json!(
                    reporter.stopped_before_shells_usual_line(&self.row(step))
                ));
            }
            "stopped" => {
                let ended_by = LaunchEndedBy::from_text(step.text(2)).unwrap();
                reporter.count_stop_before_shells_usual_line(&self.row(step), ended_by);
            }
            "history" => self.history.report_unrecognized(&self.row(step)),
            "record" => {
                let launches: Vec<_> = step.get(1);
                record_abandoned_launches(&*self.disk, Path::new(ABANDONED), &launches).unwrap();
            }
            "abandoned" => {
                if report_abandoned_launches(&*self.disk, ABANDONED, &reporter).is_err() {
                    self.fake.log.note(json!(["was not deleted"]));
                }
            }
            "locked" => self.disk.lock(),
            "asks" => {
                let (state, name) = (
                    self.outside.network_check.state_now(),
                    step.text(1).to_owned(),
                );
                self.note_when(async move { json!(["network", name, state.await]) });
            }
            "known" => return Some(json!(self.outside.network_check.state_if_known())),
            "wait" => self.fake.advance(step.get(1)),
            _ => assert!(self.outside.take_step(step), "no step {}", step.name()),
        }
        None
    }

    fn play(mut self, steps: &[Step]) -> Vec<Value> {
        let log = self.fake.log.clone();
        log.with_lines(|| {
            for step in steps {
                if let Some(answer) = self.take(step) {
                    log.note(json!([step.name(), answer]));
                }
                self.fake.advance(0);
            }
            self.fake.advance(60_000);
        });
        log.take()
    }
}

fn plays(name: &str, platform: Platform) {
    for case in super::load(name) {
        let steps: Vec<Step> = case.argument(1);
        case.assert_returns(
            &Player::new(case.argument(0), case.argument(2), platform).play(&steps),
        );
    }
}

#[test]
fn a_launch_reports_what_the_original_does() {
    plays("launch-stories", Platform::Linux);
    plays("newer/launch-stories", Platform::Linux);
}

#[test]
fn a_launch_on_windows_reports_what_the_original_does() {
    plays("launch-stories-windows", Platform::Windows);
    plays("newer/launch-stories-windows", Platform::Windows);
}

#[test]
fn a_start_with_no_terminal_reports_why() {
    plays("launch-preflight", Platform::Linux);
    plays("newer/launch-preflight", Platform::Linux);
}

#[test]
fn the_network_is_looked_at_once_for_many_launches() {
    plays("launch-network", Platform::Linux);
}

#[test]
fn the_words_of_a_launch() {
    let cases: Vec<Case> = super::load("launch-words");
    let fake = FakeMain::new();
    let outside = FakeOutside::new(&fake);
    let tags = |reporter: &LaunchReporter| {
        reporter.preflight_tags(
            Some("claude"),
            None,
            LaunchStartPath::Retry,
            LaunchPlace::Ssh,
        )
    };
    let reporter = LaunchReporter::new(LaunchParts {
        main: fake.main(),
        errors: outside.errors(),
        usage: outside.usage(),
        identities: Arc::new(CliIdentities::new(Arc::new(MemoryDisk::default()))),
        find_program: Arc::new(|_| std::future::ready(Vec::new()).boxed()),
        network: outside.network_check.clone(),
        host_gap: outside.gap(),
        platform: Platform::Linux,
    });
    let classes = [
        LaunchOutputClass::Other,
        LaunchOutputClass::NotRead,
        LaunchOutputClass::Unreadable,
        LaunchOutputClass::StartupScreen,
        LaunchOutputClass::LoginRequired,
        LaunchOutputClass::BadConfiguration,
        LaunchOutputClass::LineTooLong,
        LaunchOutputClass::CommandNotFound,
    ];
    let of_classes = classes.map(|class| {
        [
            is_identified_failure_class(class),
            is_user_setup_failure_class(class),
            is_launch_retry_pointless(class),
        ]
    });
    for case in cases {
        let shells: Vec<String> = case.argument(0);
        let labels: Vec<_> = shells.iter().map(|shell| shell_label_of(shell)).collect();
        case.assert_returns(&json!([
            labels,
            of_classes,
            LAUNCH_ABANDON_MS,
            tags(&reporter)
        ]));
    }
}

/// A start asks the launch reports how long a request to an SSH host waited, and tells it with its own report.
#[test]
fn a_start_on_a_host_that_did_not_answer_says_what_it_waited_for() {
    let fake = FakeMain::new();
    let outside = FakeOutside::new(&fake);
    let reporter = LaunchReporter::new(LaunchParts {
        main: fake.main(),
        errors: outside.errors(),
        usage: outside.usage(),
        identities: Arc::new(CliIdentities::new(Arc::new(MemoryDisk::default()))),
        find_program: Arc::new(|_| std::future::ready(Vec::new()).boxed()),
        network: outside.network_check.clone(),
        host_gap: outside.gap(),
        platform: Platform::Linux,
    });
    let asked: &dyn LaunchReports = &*reporter;
    let plain = RemoteError::new("the host refused");
    assert!(!format!("{:?}", asked.host_request_wait_tags(&plain)).contains("spawn"));

    let mut unanswered = RemoteError::named(HOST_REQUEST_UNANSWERED_ERROR_NAME, "no answer");
    note_host_request_wait(
        &mut unanswered,
        HostRequestWait {
            method: "spawn".to_owned(),
            waited_ms: 31_000.0,
            link_state: None,
            host_gap: None,
            host_took_request: None,
        },
    );
    let said = format!("{:?}", asked.host_request_wait_tags(&unanswered));
    assert!(said.contains("spawn"), "{said}");
}
