//! `read-stream`: a session's screen, what its agent does, and pages of its conversation.

mod feed;
mod terminal;

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_automations::app::Failure;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::events::payloads::{Activity, ActivityState, TerminalDimensions};
use kangentic_protocol::wire::framing::{
    MAX_DECODED_LENGTH, MAX_FRAME_LENGTH, encode_message_failure,
};
use kangentic_protocol::wire::json_value::to_json_bytes;
use kangentic_protocol::wire::messages::BridgeMessage;
use kangentic_protocol::wire::payloads::{
    CapabilityRequestPayload, ReadStreamAction, ReadStreamResponse, SessionStatus,
    parse_capability_request_payload,
};
use kangentic_pty_host::protocol::{SERIALIZED_SCROLLBACK_LINES, SeedFrame};
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent};
use kangentic_shared_domain::js::{first_units, length, round};
use kangentic_shared_domain::sessions::{
    is_paused_task_session, is_resume_offered, is_shell_pane_session, is_task_paused,
};
use kangentic_shared_types::{OrUnknown, Session};

use self::feed::{Snapshot, StreamFeed};
use self::terminal::{Seed, StampedChunk};
use super::permission_prompt_id::open_prompt_id;
use super::session_refusals::unknown_session;
use super::wire_mappers::{activity_reason_wire, session_usage_wire};
use crate::app::{Asked, PhoneApp};
use crate::capability_router::{Answer, CapabilityRequest};
use crate::prompt_options_probe::{GridSize, extract_prompt_options};
use crate::session::bridge_session::BridgeSession;
use crate::session::subscription_registry::SubscriptionRegistry;
use crate::transcripts::ConversationOwner;

/// Compression is not the same for every line, so a shorter seed aims below the limit.
const SEED_SHRINK_FIT_MARGIN: f64 = 0.8;
/// A seed that is only just too long still loses a fifth of its lines.
const SEED_SHRINK_MIN_OVERSHOOT: f64 = 1.25;

pub const STREAM_KEY_PREFIX: &str = "stream:";
/// Held for as long as the phone wants the terminal, and not only the conversation.
pub const TERMINAL_STREAM_KEY_PREFIX: &str = "stream-terminal:";

#[must_use]
pub fn stream_key(session_id: &str) -> String {
    format!("{STREAM_KEY_PREFIX}{session_id}")
}

#[must_use]
pub fn terminal_stream_key(session_id: &str) -> String {
    format!("{TERMINAL_STREAM_KEY_PREFIX}{session_id}")
}

/// A session the app no longer holds is looked up in the projects. A project that cannot be read has none.
fn project_of_session(app: &PhoneApp, session_id: &str) -> Asked<Option<String>> {
    let live = app.sessions.session(session_id);
    if let Some(live) = live.filter(|live| !live.project_id.is_empty()) {
        return Ok(Some(live.project_id));
    }
    let projects = app.boards.projects().list()?;
    let holder = projects.into_iter().find(|project| {
        app.boards
            .has_session(&project.id, session_id)
            .unwrap_or(false)
    });
    Ok(holder.map(|project| project.id))
}

fn is_session_resumable(app: &PhoneApp, session: &Session) -> bool {
    let (project_id, task_id) = (&session.project_id, &session.task_id);
    if !is_paused_task_session(session) || task_id.is_empty() || project_id.is_empty() {
        return false;
    }
    let read = || -> Asked<bool> {
        let Some(task) = app.boards.task(project_id, task_id)? else {
            return Ok(false);
        };
        let columns = app.boards.columns(project_id)?;
        let column = columns
            .into_iter()
            .find(|column| column.id == task.swimlane_id);
        let role = column.and_then(|column| column.role);
        let role = role.as_ref().and_then(OrUnknown::known);
        let has_paused_session = is_task_paused(&app.sessions.list(), task_id);
        Ok(is_resume_offered(has_paused_session, &task, role))
    };
    read().unwrap_or_else(|error| {
        app.reports.failed(&*error, &[("stage", "resumable")]);
        let task = first_units(task_id, 8);
        tracing::warn!(%error, "[mobile-bridge] could not read task {task} for resumable");
        false
    })
}

/// The same words on both sides.
fn status_wire(status: kangentic_shared_types::SessionStatus) -> SessionStatus {
    use kangentic_shared_types::SessionStatus as Status;
    match status {
        Status::Running => SessionStatus::Running,
        Status::Queued => SessionStatus::Queued,
        Status::Suspended => SessionStatus::Suspended,
        Status::Exited => SessionStatus::Exited,
    }
}

/// No terminal is as large as the most the protocol can say.
fn dimensions_wire(size: Grid) -> TerminalDimensions {
    let side = |cells: u32| u16::try_from(cells).unwrap_or(u16::MAX);
    TerminalDimensions {
        cols: side(size.cols),
        rows: side(size.rows),
    }
}

fn grid_size(size: Grid) -> GridSize {
    let side = |cells: u32| usize::try_from(cells).unwrap_or(usize::MAX);
    GridSize {
        columns: side(size.cols),
        rows: side(size.rows),
    }
}

/// How many lines above the screen should fit, going by how much too long the answer is.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a length is far below 2^53, and the lines are between 0 and 320"
)]
fn scaled_history_lines(answer: &BridgeMessage) -> Asked<u32> {
    let raw = to_json_bytes(answer)?.len();
    let limit = if raw > MAX_DECODED_LENGTH {
        MAX_DECODED_LENGTH
    } else {
        MAX_FRAME_LENGTH
    };
    let overshoot = (raw as f64 / limit as f64).max(SEED_SHRINK_MIN_OVERSHOOT);
    let fitting = f64::from(SERIALIZED_SCROLLBACK_LINES) * SEED_SHRINK_FIT_MARGIN;
    Ok((fitting / overshoot).floor() as u32)
}

/// `Math.round(length / 1024)`
#[expect(clippy::cast_precision_loss, reason = "a length is far below 2^53")]
fn thousands(characters: usize) -> f64 {
    round(characters as f64 / 1024.0)
}

/// What the phone is answered, and what is remembered of the session as the answer has it.
struct Built {
    answer: Answer,
    snapshot: Snapshot,
}

/// The making of one answer.
struct Subscribing<'a> {
    app: &'a PhoneApp,
    request: &'a CapabilityRequest,
    session: &'a Rc<BridgeSession>,
    session_id: &'a str,
    /// What the agent asks is read off the first screen that is there when it asks, and not again. A shorter screen
    /// that is taken later shows no other question.
    prompt_options: RefCell<Option<Option<Vec<String>>>>,
}

impl Subscribing<'_> {
    /// `None` when the session is gone by now.
    fn build(&self, scrollback: &str, last_taken: &str) -> Asked<Option<Built>> {
        let (sessions, session_id) = (&self.app.sessions, self.session_id);
        let Some(session) = sessions.session(session_id) else {
            return Ok(None);
        };
        let size = sessions.size(session_id);
        let awaited_prompt_id = open_prompt_id(&**sessions, session_id);
        let awaited_prompt_options = awaited_prompt_id.is_some().then(|| {
            let mut read = self.prompt_options.borrow_mut();
            read.get_or_insert_with(|| extract_prompt_options(last_taken, size.map(grid_size)))
                .clone()
        });
        let is_resumable = is_session_resumable(self.app, &session);
        let activity = sessions.activities().get(session_id).copied();
        let answer = Answer::done(&ReadStreamResponse {
            scrollback: scrollback.to_owned(),
            activity: Activity {
                state: activity.and_then(|state| ActivityState::from_wire(state.as_str())),
                reason: sessions
                    .activity_reason(session_id)
                    .as_ref()
                    .map(activity_reason_wire),
            },
            usage: sessions.usage(session_id).as_ref().map(session_usage_wire),
            awaited_prompt_id: awaited_prompt_id.clone(),
            awaited_prompt_options,
            pty_dimensions: size.map(dimensions_wire),
            session_status: Some(status_wire(session.status)),
            resuming: Some(session.resuming),
            resumable: Some(is_resumable),
            resume_on_open_offered: Some(
                self.session
                    .capabilities()
                    .contains(CapabilityVerb::StartSession),
            ),
        })?;
        let snapshot = Snapshot {
            session,
            is_resumable,
            awaited_prompt_id,
        };
        Ok(Some(Built { answer, snapshot }))
    }

    fn note(&self, span: String) {
        let device_id = self.session.device_id();
        self.app
            .spans
            .note(device_id, &self.request.request_id, span);
    }

    fn milliseconds_since(&self, start: std::time::Duration) -> f64 {
        let passed = self.app.clock.elapsed().saturating_sub(start);
        round(passed.as_secs_f64() * 1000.0)
    }

    async fn take_seed(&self) -> Asked<SeedFrame> {
        let started_at = self.app.clock.elapsed();
        let seed = self.app.sessions.seed_frame(self.session_id, None).await?;
        self.note(format!(
            "seed {} ms (settle {} ms, serialize {} ms), {}k chars",
            self.milliseconds_since(started_at),
            seed.settle_ms,
            seed.serialize_ms,
            thousands(length(&seed.frame)),
        ));
        Ok(seed)
    }

    fn message(&self, answer: &Answer) -> BridgeMessage {
        answer
            .clone()
            .into_response(self.request.request_id.clone())
    }

    /// Takes the screen again with fewer lines above it until the answer fits one frame, and none at all when nothing
    /// fits. Gives where the seed that is sent ends too.
    async fn shrink(
        &self,
        too_long: BridgeMessage,
        seed: SeedFrame,
    ) -> Asked<Option<(Built, u64)>> {
        let started_at = self.app.clock.elapsed();
        let characters = length(&seed.frame);
        let scaled = scaled_history_lines(&too_long)?;
        drop(too_long);
        let mut barrier = seed.barrier_offset;
        let mut last_taken = seed.frame;
        let mut fitting = None;
        for history in [scaled, 0].into_iter().skip(usize::from(scaled == 0)) {
            let retake = (self.app.sessions)
                .seed_frame(self.session_id, Some(history))
                .await?;
            (barrier, last_taken) = (retake.barrier_offset, retake.frame);
            let Some(built) = self.build(&last_taken, &last_taken)? else {
                return Ok(None);
            };
            if encode_message_failure(&self.message(&built.answer)).is_none() {
                let sent = match history {
                    _ if last_taken.is_empty() => "sent an empty seed".to_owned(),
                    0 => "sent the grid alone".to_owned(),
                    history => format!("sent {history} history lines"),
                };
                fitting = Some((built, length(&last_taken), sent));
                break;
            }
        }
        let (built, kept, sent) = if let Some(fitting) = fitting {
            fitting
        } else {
            let Some(built) = self.build("", &last_taken)? else {
                return Ok(None);
            };
            (built, 0, "sent an empty seed".to_owned())
        };
        self.note(format!(
            "seed shrink {} ms",
            self.milliseconds_since(started_at)
        ));
        tracing::warn!(
            "[mobile-bridge] read-stream/subscribe {} from {} shrank its terminal seed to fit the wire: {}k chars to {}k chars ({sent})",
            self.request.request_id,
            first_units(self.session.device_id(), 8),
            thousands(characters),
            thousands(kept),
        );
        Ok(Some((built, barrier)))
    }
}

/// Answers with what is there now, and starts to tell what comes. A refusal starts nothing.
async fn subscribe(
    subscribing: &Subscribing<'_>,
    subscriptions: &Rc<SubscriptionRegistry>,
    raced: Option<&RefCell<Vec<StampedChunk>>>,
) -> Asked<Answer> {
    let gone = || Ok(unknown_session(subscribing.session_id));
    let (built, seed) = if let Some(raced) = raced {
        let seed = subscribing.take_seed().await?;
        let Some(built) = subscribing.build(&seed.frame, &seed.frame)? else {
            return gone();
        };
        let message = subscribing.message(&built.answer);
        let (built, barrier) = if encode_message_failure(&message).is_some() {
            let Some(shrunk) = subscribing.shrink(message, seed).await? else {
                return gone();
            };
            shrunk
        } else {
            (built, seed.barrier_offset)
        };
        let seed = Seed {
            barrier,
            raced: raced.take(),
        };
        (built, Some(seed))
    } else {
        let Some(built) = subscribing.build("", "")? else {
            return gone();
        };
        (built, None)
    };
    StreamFeed::start(
        subscribing.app,
        subscribing.session,
        subscriptions,
        built.snapshot,
        seed,
    )?;
    Ok(built.answer)
}

/// # Errors
/// When the payload is bad, or the terminals, the worker or the list of projects cannot be read.
pub async fn read_stream(
    app: &PhoneApp,
    subscriptions: &Rc<SubscriptionRegistry>,
    session: &Rc<BridgeSession>,
    request: &CapabilityRequest,
) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::ReadStream, &request.payload)?;
    let CapabilityRequestPayload::ReadStream(payload) = payload else {
        return Ok(Answer::Done(None));
    };
    let session_id = payload.session_id;
    match payload.action {
        ReadStreamAction::Unsubscribe => {
            subscriptions.remove(&stream_key(&session_id));
            return Ok(Answer::Done(None));
        }
        // It comes before the look at the sessions, because a conversation outlives its session.
        ReadStreamAction::TranscriptWindow => {
            let Some(project_id) = project_of_session(app, &session_id)? else {
                return Ok(unknown_session(&session_id));
            };
            let live = app.sessions.session(&session_id);
            let owner = ConversationOwner {
                project_id,
                command_terminal: app
                    .transcripts
                    .command_terminal(&*app.sessions, &session_id),
                task_id: live.map(|live| live.task_id).filter(|id| !id.is_empty()),
                session_id,
            };
            let window = app
                .transcripts
                .window(owner, payload.before_index, payload.limit);
            return Ok(Answer::Done(Some(window.await?)));
        }
        ReadStreamAction::Subscribe => {}
    }
    let live = app.sessions.session(&session_id);
    if live.is_none_or(|live| is_shell_pane_session(&live)) {
        return Ok(unknown_session(&session_id));
    }
    let subscribing = Subscribing {
        app,
        request,
        session,
        session_id: &session_id,
        prompt_options: RefCell::default(),
    };
    if payload.terminal == Some(false) {
        return subscribe(&subscribing, subscriptions, None).await;
    }

    let marker = terminal_stream_key(&session_id);
    let was_marked = subscriptions.has(&marker);
    app.sessions.park_size(&session_id);
    // From here on, so the size stays parked while the screen is read.
    subscriptions.set(&marker, || {});
    // What is printed while the screen is read is in the screen, or comes after it, or half of each.
    let raced = Rc::new(RefCell::new(Vec::new()));
    let tap = app.sessions.tap_output(&session_id);
    let (chunks, own_id) = (Rc::clone(&raced), session_id.clone());
    let capturing = app.sessions.events().on(EventKind::DataTap, move |event| {
        if let ManagerEvent::DataTap {
            session_id,
            data,
            end_offset,
        } = event
            && *session_id == own_id
        {
            chunks.borrow_mut().push(StampedChunk {
                data: data.clone(),
                end_offset: *end_offset,
            });
        }
    });
    let answer = subscribe(&subscribing, subscriptions, Some(&raced)).await;
    drop(capturing);
    drop(tap);
    if !matches!(answer, Ok(Answer::Done(_))) && !was_marked {
        subscriptions.remove(&marker);
    }
    answer
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::SessionStatus as Status;

    use super::status_wire;

    #[test]
    fn a_phone_is_told_the_status_a_session_has() {
        for &status in Status::ALL {
            let told = serde_json::to_value(status_wire(status)).unwrap();
            assert_eq!(told, serde_json::to_value(status).unwrap());
        }
    }
}
