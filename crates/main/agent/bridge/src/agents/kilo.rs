//! `KiloAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_kilo::{KiloAdapter, parse_kilo_event, parse_kilo_session_start};
use kangentic_agent_opencode::opencode::parse_open_code_status;
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_sessions::agent::{HookLoadQuery, StoreQuery};
use kangentic_shared_types::{SessionIdHookLoadEvidence, SessionIdStoreEvidence};

use crate::folder_scan::scan_with;
use crate::parts::{Runtime, SessionId, StatusFile, look, whole_ms};
use crate::terminal::Reader;

pub(crate) fn runtime(adapter: &Arc<KiloAdapter>) -> Runtime {
    let (scans, stores, hooks) = (
        Arc::clone(adapter),
        Arc::clone(adapter),
        Arc::clone(adapter),
    );
    Runtime {
        status_file: Some(StatusFile {
            parse_status: Some(parse_open_code_status),
            parse_session_start: Some(parse_kilo_session_start),
            ..StatusFile::of_events(parse_kilo_event)
        }),
        session_id: Some(SessionId {
            from_hook: Some(KiloAdapter::session_id_from_hook),
            from_filesystem: Some(scan_with(move |search| {
                let (adapter, wanted) = (Arc::clone(&scans), search.asks.should_continue());
                Box::pin(async move {
                    let looking = adapter.session_id_from_filesystem(
                        search.spawned_at_ms,
                        &search.cwd,
                        wanted,
                    );
                    looking.await
                })
            })),
            conversation_starts_at_first_prompt: KiloAdapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            follows_session_start_moves: KiloAdapter::FOLLOWS_SESSION_START_MOVES,
            store_evidence: Some(look(
                SessionIdStoreEvidence::Unknown,
                move |query: StoreQuery| {
                    let (since, claimed) = (whole_ms(query.spawned_at), &query.claimed_session_ids);
                    stores.session_id_store_evidence(&query.cwd, since, claimed)
                },
            )),
            hook_load_evidence: Some(look(
                SessionIdHookLoadEvidence::Unknown,
                move |query: HookLoadQuery| {
                    let (since, events) = (
                        whole_ms(query.spawned_at),
                        query.events_output_path.as_deref(),
                    );
                    hooks.session_id_hook_load_evidence(&query.cwd, since, events)
                },
            )),
            ..SessionId::default()
        }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader::of(KiloAdapter::detect_first_output))
}
