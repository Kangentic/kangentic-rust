//! What was said in a session: `handleGetTranscript` of `inspect-commands.ts`.

use kangentic_artifacts::artifacts::design_agent_record::{
    DesignAgentSessionRecord, design_agent_session_records, find_design_agent_session_record,
};
use kangentic_db_repositories::TranscriptRepository;
use kangentic_retrieval_index::remote_targets::collect_remote_targets;
use kangentic_shared_domain::conversation::{
    TRANSCRIPT_CHAR_BUDGET, TRANSCRIPT_CHAR_BUDGET_MAX, TRANSCRIPT_DATA_NOTE, TRANSCRIPT_TAIL_MAX,
    TranscriptView,
};
use kangentic_shared_domain::js::{first_units, length, to_fixed, trim};
use kangentic_shared_types::{Number, SessionRecord, StringEnum};
use kangentic_workflows::{AgentRecordInput, WorkflowError, workflow_agent_session_record};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::to_text;
use crate::params::Params;
use crate::response::CommandResponse;
use crate::retrieval::{StructuredTranscript, StructuredTranscriptRequest, TranscriptRecord, ask};
use crate::sessions::structured_transcript::{not_supported, thousands};
use crate::tasks::task_resolver::resolve_task;

const MIN_CHAR_BUDGET: usize = 1000;
const DEFAULT_CONTEXT_TURNS: usize = 3;
const MAX_CONTEXT_TURNS: usize = 50;

pub(crate) fn failed(error: impl std::error::Error + 'static) -> CommandError {
    CommandError::App(Box::new(error))
}

/// `sessionRecordOfDesignAgent`
fn record_of_design_agent(session: DesignAgentSessionRecord) -> SessionRecord {
    let record = workflow_agent_session_record(AgentRecordInput {
        agent_session_id: String::new(),
        session_type: session.session_type,
        cwd: session.cwd,
        started_at: session.started_at.unwrap_or_default(),
        cli_target: session.cli_target,
    });
    SessionRecord {
        id: session.id,
        task_id: session.task_id,
        agent_session_id: session.agent_session_id,
        ..record
    }
}

/// `Math.floor(number)` between two bounds.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the bounds are small whole numbers"
)]
fn whole_between(number: f64, least: usize, most: usize) -> usize {
    number.floor().clamp(least as f64, most as f64) as usize
}

/// How much of which session.
struct Wanted<'a> {
    task_id: Option<&'a str>,
    session_id: Option<&'a str>,
    workflow: Option<&'a str>,
    session_index: Number,
    design_agent: bool,
    is_raw: bool,
    char_budget: usize,
}

/// What the database had to say.
enum Found {
    Answer(CommandResponse),
    Session(Box<SessionRecord>),
}

/// `get_transcript`
pub(crate) async fn get_transcript(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let design_agent = params.text("agent") == Some("design");
    let session_id = params.filled("sessionId");
    let caller = context.caller.task_id.as_deref();
    let caller = caller.filter(|_| design_agent && session_id.is_none());
    let task_id = params.text("taskId").or(caller).filter(|id| !id.is_empty());
    let format = params.value("format");
    let is_raw = match format.map(Value::as_str) {
        None | Some(Some("structured")) => false,
        Some(Some("raw")) => true,
        Some(_) => {
            return decline(format!(
                "Invalid format \"{}\". Use \"structured\" or \"raw\".",
                to_text(format)
            ));
        }
    };
    let view = match params.value("view") {
        None => TranscriptView::Full,
        given => match given
            .and_then(Value::as_str)
            .and_then(TranscriptView::from_text)
        {
            Some(view) => view,
            None => {
                return decline(format!(
                    "Invalid view \"{}\". Use \"full\", \"responses\", or \"result\".",
                    to_text(given)
                ));
            }
        },
    };
    let number = |name: &str| params.given(name).and_then(Value::as_f64);
    let words = |name: &str| params.text(name).filter(|text| !trim(text).is_empty());
    let char_budget = number("maxChars").map_or(TRANSCRIPT_CHAR_BUDGET, |most| {
        whole_between(most, MIN_CHAR_BUDGET, TRANSCRIPT_CHAR_BUDGET_MAX)
    });
    let session_index = number("sessionIndex").filter(|index| *index >= 0.0);
    let wanted = Wanted {
        task_id,
        session_id,
        workflow: words("workflow"),
        session_index: Number::new(session_index.unwrap_or(0.0).floor()),
        design_agent,
        is_raw,
        char_budget,
    };
    if wanted.task_id.is_none() && wanted.session_id.is_none() && wanted.workflow.is_none() {
        return decline("Provide taskId, sessionId, or workflow.");
    }
    let answer = async {
        let record = match find(&wanted, context)? {
            Found::Answer(answer) => return Ok(answer),
            Found::Session(record) => *record,
        };
        let Some(agent_session_id) = record.agent_session_id.filter(|id| !id.is_empty()) else {
            return Ok(CommandResponse::message(format!(
                "Session {} has no agent_session_id - native history not yet written. Re-run with format=\"raw\" for the terminal scrollback.",
                first_units(&record.id, 8)
            )));
        };
        let context_turns = number("context").filter(|turns| *turns >= 0.0);
        let request = StructuredTranscriptRequest {
            record: TranscriptRecord {
                id: record.id,
                session_type: record.session_type,
                agent_session_id,
                cwd: record.cwd,
                cli_target: record.cli_target,
                transcript_path: record.transcript_path,
            },
            view,
            tail: number("tail").map(|tail| whole_between(tail, 1, TRANSCRIPT_TAIL_MAX)),
            char_budget,
            search: words("search").map(str::to_owned),
            around_uuid: words("aroundUuid").map(str::to_owned),
            context_turns: context_turns.map_or(DEFAULT_CONTEXT_TURNS, |turns| {
                whole_between(turns, 0, MAX_CONTEXT_TURNS)
            }),
        };
        let request = StructuredTranscript {
            request,
            project_id: Some(context.project_id.clone()),
            remote_targets: collect_remote_targets(&*context.app.remote_agents),
        };
        ask(&*context.app.retrieval, &request).await
    };
    answer.await.map_err(|error| match error {
        CommandError::Declined(message)
        | CommandError::Workflow(WorkflowError::Request(message)) => {
            CommandError::Declined(message)
        }
        error => CommandError::declined(format!("Failed to get transcript: {error}")),
    })
}

/// The session that is meant, or the answer when the database already has it.
fn find(wanted: &Wanted<'_>, context: &CommandContext) -> Result<Found> {
    let database = context.database()?;
    let answer = |text: String| Ok(Found::Answer(CommandResponse::message(text)));
    let agents = &*context.app.agent_registry;
    let sessions = context.sessions(&database);
    let record = if let Some(task_id) = wanted.task_id {
        let Some(task) = resolve_task(&context.tasks(&database), task_id)? else {
            return decline(format!("Task not found: {task_id}"));
        };
        let of_design_agent =
            design_agent_session_records(&database, agents, &task.id, context.project_path())
                .map_err(failed)?;
        let has_design_agent = !of_design_agent.is_empty();
        let records: Vec<SessionRecord> = if wanted.design_agent {
            of_design_agent
                .into_iter()
                .map(record_of_design_agent)
                .collect()
        } else {
            sessions.list_for_task_newest_first(&task.id)?
        };
        if records.is_empty() {
            if wanted.design_agent {
                return answer("This task's Design agent has no conversation yet.".to_owned());
            }
            let hint = if has_design_agent {
                " Its Design agent has one: pass agent \"design\" to read it."
            } else {
                ""
            };
            return answer(format!("No session found for this task.{hint}"));
        }
        let have = records.len();
        let index = wanted.session_index;
        let picked = index.as_i64().and_then(|index| usize::try_from(index).ok());
        match picked.and_then(|index| records.into_iter().nth(index)) {
            Some(record) => Some(record),
            None => {
                return decline(format!(
                    "sessionIndex {index} out of range (have {have} sessions)."
                ));
            }
        }
    } else if let Some(session_id) = wanted.session_id {
        match sessions.find_by_any_id(session_id)? {
            Some(record) => Some(record),
            None => find_design_agent_session_record(
                &database,
                agents,
                session_id,
                context.project_path(),
            )
            .map_err(failed)?
            .map(record_of_design_agent),
        }
    } else if let Some(selector) = wanted.workflow {
        let workflow = context
            .app
            .workflows
            .resolve(&context.project_id, selector)?;
        let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
        let agent = filled(workflow.agent_name).and_then(|name| agents.get(&name));
        let conversation = (
            filled(workflow.agent_session_id),
            filled(workflow.agent_cwd),
            agent,
        );
        let (Some(agent_session_id), Some(cwd), Some(agent)) = conversation else {
            return answer(format!(
                "\"{}\"'s agent has no conversation yet.",
                workflow.title
            ));
        };
        if wanted.is_raw {
            return answer(
                "No raw terminal scrollback is kept for a workflow's agent. Use format=\"structured\"."
                    .to_owned(),
            );
        }
        Some(workflow_agent_session_record(AgentRecordInput {
            agent_session_id,
            session_type: agent.session_type(),
            cwd,
            started_at: workflow.created_at,
            cli_target: workflow.agent_cli_target,
        }))
    } else {
        None
    };
    let Some(record) = record else {
        let transcripts = TranscriptRepository::new(&database, &*context.app.stamps);
        if let Some(id) = wanted.session_id.filter(|_| wanted.is_raw)
            && transcripts.get_size_bytes(id)? > 0.0
        {
            let raw = raw_transcript(context, &database, id, wanted.char_budget, false);
            return raw.map(Found::Answer);
        }
        return answer("No session found.".to_owned());
    };
    let agent = context.app.histories.agent(&record.session_type);
    let reads_transcripts = agent.as_ref().is_some_and(|agent| agent.reads_transcripts);
    if wanted.is_raw {
        let raw = raw_transcript(
            context,
            &database,
            &record.id,
            wanted.char_budget,
            reads_transcripts,
        );
        return raw.map(Found::Answer);
    }
    if !reads_transcripts {
        let label = agent.map_or(record.session_type, |agent| agent.display_name);
        return Ok(Found::Answer(not_supported(&label)));
    }
    Ok(Found::Session(Box::new(record)))
}

/// `rawTranscriptResponse`: what the terminal showed.
fn raw_transcript(
    context: &CommandContext,
    database: &Connection,
    session_id: &str,
    char_budget: usize,
    has_parsed_view: bool,
) -> Result<CommandResponse> {
    let transcripts = TranscriptRepository::new(database, &*context.app.stamps);
    let raw = transcripts.get_transcript_tail(session_id, char_budget)?;
    let short_id = first_units(session_id, 8);
    let Some(raw) = raw.filter(|raw| raw.full_length != 0.0) else {
        return Ok(CommandResponse::message(format!(
            "No raw transcript captured for session {short_id}."
        )));
    };
    let truncated = raw.full_length > Number::from(char_budget).get();
    let kilobytes = |bytes: f64| to_fixed(bytes / 1024.0, 1);
    let mut header = format!(
        "Session: {short_id}... | Format: raw | Size: {} KB | Updated: {}",
        kilobytes(raw.size_bytes.get()),
        raw.updated_at
    );
    if has_parsed_view {
        header.push_str(
            "\nNote: raw is verbatim terminal scrollback (most of it is repeated redraws). A parsed \"structured\" view is available for this agent and is far smaller - pass format=\"structured\" to evaluate the conversation.",
        );
    }
    if truncated {
        let omitted = raw.full_length.get() - Number::from(length(&raw.tail)).get();
        header.push_str(&format!(
            "\n[Truncated to the most recent {}k chars; {} KB of earlier scrollback omitted. Raise maxChars (up to {TRANSCRIPT_CHAR_BUDGET_MAX}) for more.]",
            thousands(char_budget),
            kilobytes(omitted)
        ));
    }
    Ok(CommandResponse::told(
        format!("{TRANSCRIPT_DATA_NOTE}\n{header}\n\n{}", raw.tail),
        json!({
            "sessionId": session_id,
            "format": "raw",
            "sizeBytes": raw.size_bytes,
            "truncated": truncated,
            "createdAt": raw.created_at,
            "updatedAt": raw.updated_at,
        }),
    ))
}
