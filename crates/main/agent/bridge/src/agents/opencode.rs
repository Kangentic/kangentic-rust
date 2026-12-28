//! `OpenCodeAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_opencode::opencode::{OpenCodeAdapter, parse_open_code_status};
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_sessions::agent::{HookLoadQuery, StoreQuery};
use kangentic_shared_types::{SessionIdHookLoadEvidence, SessionIdStoreEvidence};

use crate::folder_scan::scan_with;
use crate::parts::{Runtime, SessionId, StatusFile, look, whole_ms};
use crate::terminal::Reader;

pub(crate) fn runtime(adapter: &Arc<OpenCodeAdapter>) -> Runtime {
    let (scans, stores, hooks) = (
        Arc::clone(adapter),
        Arc::clone(adapter),
        Arc::clone(adapter),
    );
    Runtime {
        status_file: Some(StatusFile {
            parse_status: Some(parse_open_code_status),
            ..StatusFile::of_events(OpenCodeAdapter::parse_event)
        }),
        session_id: Some(SessionId {
            from_hook: Some(OpenCodeAdapter::session_id_from_hook),
            from_output: Some(OpenCodeAdapter::session_id_from_output),
            from_filesystem: Some(scan_with(move |search| {
                let (adapter, wanted) = (Arc::clone(&scans), search.asks.should_continue());
                Box::pin(async move {
                    let (cwd, target) = (&search.cwd, search.cli_target.as_ref());
                    adapter
                        .session_id_from_filesystem(search.spawned_at_ms, cwd, target, wanted)
                        .await
                })
            })),
            conversation_starts_at_first_prompt:
                OpenCodeAdapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            store_evidence: Some(look(
                SessionIdStoreEvidence::Unknown,
                move |query: StoreQuery| {
                    let (target, since) = (query.cli_target.as_ref(), whole_ms(query.spawned_at));
                    stores.session_id_store_evidence(
                        &query.cwd,
                        target,
                        since,
                        &query.claimed_session_ids,
                    )
                },
            )),
            hook_load_evidence: Some(look(
                SessionIdHookLoadEvidence::Unknown,
                move |query: HookLoadQuery| {
                    let (target, since) = (query.cli_target.as_ref(), whole_ms(query.spawned_at));
                    let events = query.events_output_path.as_deref();
                    hooks.session_id_hook_load_evidence(&query.cwd, target, since, events)
                },
            )),
            ..SessionId::default()
        }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        session_id: Some(OpenCodeAdapter::session_id_from_output),
        ..Reader::of(OpenCodeAdapter::detect_first_output)
    })
}
