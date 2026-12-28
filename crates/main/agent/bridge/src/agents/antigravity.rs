//! `AntigravityAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_antigravity::antigravity::hooks::HookLoadQuestion;
use kangentic_agent_antigravity::antigravity::session_text::{
    conversation_id_from_hook, conversation_id_from_output, shows_idle_prompt,
};
use kangentic_agent_antigravity::antigravity::status::{
    parse_event, parse_status, parse_status_events,
};
use kangentic_agent_antigravity::antigravity::{AntigravityAdapter, StoreQuestion};
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_sessions::agent::{HookLoadQuery, LoginQuery, StoreQuery};
use kangentic_shared_types::{SessionIdHookLoadEvidence, SessionIdStoreEvidence};

use crate::parts::{Runtime, SessionId, StatusFile, look};
use crate::terminal::Reader;

pub(crate) fn runtime(adapter: &Arc<AntigravityAdapter>) -> Runtime {
    let (store, login, hooks) = (
        Arc::clone(adapter),
        Arc::clone(adapter),
        Arc::clone(adapter),
    );
    Runtime {
        idle_prompt_ends_open_turn: AntigravityAdapter::IDLE_PROMPT_ENDS_OPEN_TURN,
        status_file: Some(StatusFile {
            parse_status: Some(parse_status),
            parse_status_events: Some(parse_status_events),
            ..StatusFile::of_events(parse_event)
        }),
        session_id: Some(SessionId {
            from_hook: Some(conversation_id_from_hook),
            from_output: Some(conversation_id_from_output),
            conversation_starts_at_first_prompt:
                AntigravityAdapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            store_evidence: Some(look(
                SessionIdStoreEvidence::Unknown,
                move |query: StoreQuery| {
                    store.store_evidence(&StoreQuestion {
                        cwd: &query.cwd,
                        cli_target: query.cli_target.as_ref(),
                        spawned_at_ms: query.spawned_at,
                        claimed_session_ids: query.claimed_session_ids,
                    })
                },
            )),
            login_evidence: Some(Rc::new(move |query: LoginQuery| {
                let adapter = Arc::clone(&login);
                Box::pin(async move {
                    let target = query.cli_target.as_ref();
                    adapter
                        .login_evidence(query.cli_path.as_deref(), target)
                        .await
                })
            })),
            hook_load_evidence: Some(look(
                SessionIdHookLoadEvidence::Unknown,
                move |query: HookLoadQuery| {
                    hooks.hook_load_evidence(&HookLoadQuestion {
                        cwd: &query.cwd,
                        events_output_path: query.events_output_path.as_deref(),
                        cli_target: query.cli_target.as_ref(),
                        phase: query.phase,
                    })
                },
            )),
            ..SessionId::default()
        }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        session_id: Some(conversation_id_from_output),
        idle: shows_idle_prompt,
        ..Reader::of(AntigravityAdapter::detect_first_output)
    })
}
