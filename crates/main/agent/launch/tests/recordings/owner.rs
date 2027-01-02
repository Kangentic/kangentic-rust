use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Barrier, Mutex};
use std::time::Duration;

use kangentic_agent_common::agent::prompt::agent_reply::OwnerReply;
use kangentic_agent_launch::launch::TurnMessageReading;
use kangentic_agent_launch::running_work::*;
use kangentic_shared_types::Session;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::approval::{Deed, Said};
use crate::terminal_namer::terminal;
use crate::{assert_constant, each_case};

#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum Read {
    Replies(Vec<Said>),
    /// `"fails"`
    Fails(String),
    NoMarker(()),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Call {
    Reset(Vec<ApprovalTask>),
    Deed(Deed),
}

#[derive(Deserialize)]
struct Step {
    calls: Vec<Call>,
    #[serde(default)]
    reads: Vec<Read>,
    /// Kept as a value, because `null` ends the conversation and nothing leaves it as it is.
    #[serde(default, deserialize_with = "given")]
    conversation: Option<Value>,
    typed: Option<String>,
    #[serde(default)]
    later: u64,
}

fn given<'de, Source: serde::Deserializer<'de>>(
    source: Source,
) -> Result<Option<Value>, Source::Error> {
    Value::deserialize(source).map(Some)
}

const EVERY_READER: TurnMessageReading = TurnMessageReading {
    parses_transcript_window: true,
    locates_session_history_file: true,
    reads_queued_user_messages: true,
};

struct Host {
    started: Instant,
    session: Mutex<Option<Session>>,
    reading: Option<TurnMessageReading>,
    is_owners_turn: bool,
    /// `None` when what the app typed is not all recorded.
    typed: Option<Mutex<Vec<String>>>,
    reads: Mutex<Vec<Read>>,
    read_count: AtomicUsize,
    markers: AtomicU8,
    reported: AtomicUsize,
    /// Where calls on several threads meet once they have read the conversation.
    meeting: Option<Barrier>,
    /// The session ends while its conversation is read.
    ends_during_read: bool,
}

impl Host {
    fn new(changes: Value) -> Self {
        let mut session = json!({ "id": "s1", "projectId": "home", "cwd": "/mock/project", "agentSessionId": "c1" });
        let changes = changes.as_object().unwrap().clone();
        session.as_object_mut().unwrap().extend(changes);
        Self {
            started: Instant::now(),
            session: Mutex::new(Some(terminal(&session))),
            reading: Some(EVERY_READER),
            is_owners_turn: false,
            typed: Some(Mutex::default()),
            reads: Mutex::default(),
            read_count: AtomicUsize::new(0),
            markers: AtomicU8::new(0),
            reported: AtomicUsize::new(0),
            meeting: None,
            ends_during_read: false,
        }
    }
}

impl ConversationSessions for Host {
    fn session(&self, session_id: &str) -> Option<Session> {
        let session = self.session.lock().unwrap().clone();
        session.filter(|session| session.id == session_id)
    }

    fn reading(&self, _session_id: &str) -> Option<TurnMessageReading> {
        self.reading
    }
}

impl LiveSessions for Host {
    type CliTarget = ();

    fn session_type(&self, _session_id: &str) -> Option<String> {
        self.reading.map(|_| "reader_agent".to_owned())
    }

    fn cli_target(&self, _session_id: &str) -> Option<()> {
        None
    }

    fn transcript_path(&self, _session_id: &str) -> Option<String> {
        Some("/mock/transcript.jsonl".to_owned())
    }
}

impl ApprovalHost for Host {
    type Failure = String;

    async fn turn_started_by_owner(&self, _session_id: &str) -> bool {
        self.is_owners_turn
    }

    async fn owner_replies(
        &self,
        _facts: &ConversationFacts<()>,
        _marker: &str,
    ) -> Result<Option<Vec<OwnerReply>>, String> {
        let count = self.read_count.fetch_add(1, Ordering::Relaxed);
        let read = {
            let reads = self.reads.lock().unwrap();
            let read = reads.get(count).or(reads.last());
            read.cloned().unwrap_or(Read::NoMarker(()))
        };
        // Lets a call beside this one read too, as a read of a real conversation does.
        tokio::task::yield_now().await;
        if self.ends_during_read {
            *self.session.lock().unwrap() = None;
        }
        match read {
            Read::Replies(replies) => Ok(Some(replies.into_iter().map(OwnerReply::from).collect())),
            Read::Fails(failure) => Err(failure),
            Read::NoMarker(()) => Ok(None),
        }
    }

    async fn are_owners(
        &self,
        _session: &Session,
        texts: Vec<String>,
    ) -> Result<Option<Vec<bool>>, String> {
        if let Some(meeting) = &self.meeting {
            meeting.wait();
        }
        let Some(typed) = &self.typed else {
            return Ok(None);
        };
        let typed = typed.lock().unwrap();
        let is_owners = |text: &String| !typed.contains(text);
        Ok(Some(texts.iter().map(is_owners).collect()))
    }

    fn report(&self, _failure: String) {
        self.reported.fetch_add(1, Ordering::Relaxed);
    }

    fn project_name(&self, project_id: &str) -> Option<String> {
        match project_id {
            "home" => Some("kangentic".to_owned()),
            "mobile" => Some("kangentic-mobile".to_owned()),
            _ => None,
        }
    }

    fn now_ms(&self) -> i64 {
        self.started.elapsed().as_millis().try_into().unwrap()
    }

    fn random_bytes(&self) -> [u8; 6] {
        [
            0,
            0,
            0,
            0,
            0,
            self.markers.fetch_add(1, Ordering::Relaxed) + 1,
        ]
    }
}

fn shown(approval: &OwnerApproval) -> Value {
    match approval {
        OwnerApproval::Approved => json!({ "kind": "approved" }),
        OwnerApproval::Refused => json!({ "kind": "refused" }),
        OwnerApproval::Unapproved { reply } => json!({ "kind": "unapproved", "reply": reply }),
    }
}

/// Runs the work on a clock that moves only while everything waits.
fn finish_at_once<Work: Future>(work: Work) -> Work::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(work)
}

async fn resolve(approvals: &OwnerApprovals, host: &Host, call: Call) -> OwnerApproval {
    match call {
        Call::Reset(tasks) => approvals.resolve(host, "s1", &tasks).await,
        Call::Deed(deed) => approvals.resolve_deed(host, "s1", &deed.into()).await,
    }
}

async fn run(steps: Vec<Step>) -> Vec<Value> {
    let host = Host::new(json!({}));
    let approvals = OwnerApprovals::new();
    let mut results = Vec::new();
    for step in steps {
        if let Some(conversation) = step.conversation {
            let mut session = host.session.lock().unwrap();
            session.as_mut().unwrap().agent_session_id = conversation.as_str().map(str::to_owned);
        }
        host.typed
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .extend(step.typed);
        tokio::time::advance(Duration::from_millis(step.later)).await;
        *host.reads.lock().unwrap() = step.reads;
        host.read_count.store(0, Ordering::Relaxed);
        let start = Instant::now();
        let mut calls = step.calls.into_iter();
        let answers = match (calls.next(), calls.next()) {
            (Some(left), Some(right)) => {
                let (left, right) = tokio::join!(
                    biased;
                    resolve(&approvals, &host, left),
                    resolve(&approvals, &host, right)
                );
                vec![left, right]
            }
            (Some(call), None) => vec![resolve(&approvals, &host, call).await],
            _ => Vec::new(),
        };
        results.push(json!({
            "approvals": answers.iter().map(shown).collect::<Vec<_>>(),
            "reads": host.read_count.load(Ordering::Relaxed),
            "waited": start.elapsed().as_millis() as u64,
        }));
    }
    results
}

#[test]
fn takes_only_the_owners_yes() {
    let times = [APPROVAL_READ_WAIT, APPROVAL_READ_INTERVAL].map(|time| time.as_millis() as u64);
    assert_constant("approval-read-times", &times);
    each_case("newer/resolve-owner-approval", |case| {
        case.assert_returns(&finish_at_once(run(case.argument(0))));
    });
}

#[test]
fn finds_the_conversation_of_a_session() {
    each_case("conversation-facts", |case| {
        let host = finish_at_once(async {
            let changes: Option<Value> = case.argument(0);
            let mut host = Host::new(changes.clone().unwrap_or(json!({})));
            if changes.is_none() {
                host.session = Mutex::new(None);
            }
            let declared: Option<Vec<String>> = case.argument(1);
            host.reading = declared.map(|declared| {
                let has = |name: &str| declared.iter().any(|reader| reader == name);
                TurnMessageReading {
                    parses_transcript_window: has("parseTranscriptWindow"),
                    locates_session_history_file: has("locateSessionHistoryFile"),
                    reads_queued_user_messages: has("readQueuedUserMessages"),
                }
            });
            host
        });
        let facts = conversation_facts_of(&host, "s1").map(|facts| {
            json!({
                "sessionType": facts.session_type,
                "agentSessionId": facts.agent_session_id,
                "cwd": facts.cwd,
                "cliTarget": facts.cli_target,
                "transcriptPath": facts.transcript_path,
            })
        });
        case.assert_returns(&facts);
    });
}

fn asked() -> Vec<ApprovalTask> {
    serde_json::from_value(json!([{ "taskId": "t1", "displayId": 212, "projectId": "home" }]))
        .unwrap()
}

fn yes() -> Read {
    Read::Replies(vec![Said::Message {
        text: "yes".to_owned(),
        shown: "This resets #212".to_owned(),
    }])
}

fn is_unapproved(approval: &OwnerApproval) -> bool {
    matches!(approval, OwnerApproval::Unapproved { .. })
}

/// The cases of the original's `running-work-approval.test.ts` on a caller that may not ask.
#[test]
fn lets_a_task_ask_only_in_its_owners_turn() {
    finish_at_once(async {
        for changes in [
            json!({ "transient": false }),
            json!({ "shellFor": { "kind": "task", "taskId": "task-a" } }),
        ] {
            let approvals = OwnerApprovals::new();
            let mut host = Host::new(changes);
            let refused = approvals.resolve(&host, "s1", &asked()).await;
            assert_eq!(refused, OwnerApproval::Refused);
            host.is_owners_turn = true;
            assert!(is_unapproved(
                &approvals.resolve(&host, "s1", &asked()).await
            ));
        }
        let host = Host::new(json!({}));
        let gone = OwnerApprovals::new()
            .resolve(&host, "session-gone", &asked())
            .await;
        assert_eq!(gone, OwnerApproval::Refused);
    });
}

/// The case of the original's `owner-approval-limits.test.ts` on a record that is not whole.
#[test]
fn never_takes_a_yes_it_may_have_typed_itself() {
    finish_at_once(async {
        let approvals = OwnerApprovals::new();
        let mut host = Host::new(json!({}));
        host.typed = None;
        host.reads = Mutex::new(vec![yes()]);
        approvals.resolve(&host, "s1", &asked()).await;
        let answer = approvals.resolve(&host, "s1", &asked()).await;
        let OwnerApproval::Unapproved { reply } = answer else {
            unreachable!("approved by a text that may be the app's");
        };
        assert!(reply.starts_with("Nothing has changed yet"));
        host.typed = Some(Mutex::default());
        assert_eq!(
            approvals.resolve(&host, "s1", &asked()).await,
            OwnerApproval::Approved
        );
    });
}

/// The original looks at the question and uses its answer in one step. Here calls run on several threads.
#[test]
fn takes_one_yes_for_one_call() {
    for _ in 0..200 {
        let approvals = OwnerApprovals::new();
        let mut host = Host::new(json!({}));
        finish_at_once(approvals.resolve(&host, "s1", &asked()));
        host.reads = Mutex::new(vec![yes()]);
        host.meeting = Some(Barrier::new(2));
        let resolve = || finish_at_once(approvals.resolve(&host, "s1", &asked()));
        let answers = std::thread::scope(|scope| {
            let beside = scope.spawn(resolve);
            [resolve(), beside.join().unwrap()]
        });
        let approved = answers
            .iter()
            .filter(|answer| **answer == OwnerApproval::Approved);
        assert_eq!(approved.count(), 1);
    }
}

#[test]
fn drops_the_questions_of_a_session_that_is_gone() {
    finish_at_once(async {
        let approvals = OwnerApprovals::new();
        let host = Host::new(json!({}));
        *host.reads.lock().unwrap() = vec![yes()];
        approvals.resolve(&host, "s1", &asked()).await;
        let other = Host::new(json!({ "id": "s2" }));
        approvals.resolve(&other, "s2", &asked()).await;
        assert!(is_unapproved(
            &approvals.resolve(&host, "s1", &asked()).await
        ));
        assert_eq!(host.read_count.load(Ordering::Relaxed), 0);
    });
}

/// What was typed cannot be told for a session that is gone, so a yes in it counts for nothing.
#[test]
fn takes_no_yes_of_a_session_that_ended_while_it_was_read() {
    finish_at_once(async {
        let approvals = OwnerApprovals::new();
        let mut host = Host::new(json!({}));
        approvals.resolve(&host, "s1", &asked()).await;
        host.reads = Mutex::new(vec![yes()]);
        host.ends_during_read = true;
        let answer = approvals.resolve(&host, "s1", &asked()).await;
        assert!(is_unapproved(&answer), "{answer:?}");
    });
}

#[test]
fn reports_a_read_that_fails() {
    finish_at_once(async {
        let approvals = OwnerApprovals::new();
        let host = Host::new(json!({}));
        *host.reads.lock().unwrap() = vec![Read::Fails("worker failed".to_owned())];
        approvals.resolve(&host, "s1", &asked()).await;
        assert!(is_unapproved(
            &approvals.resolve(&host, "s1", &asked()).await
        ));
        assert_eq!(host.reported.load(Ordering::Relaxed), 7);
    });
}
