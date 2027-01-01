//! `KimiAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_kimi::KimiAdapter;
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_sessions::agent::{LoginQuery, StoreQuery};
use kangentic_shared_types::{SessionIdLoginEvidence, SessionIdStoreEvidence};

use super::{reading_of_session, session_id_search};
use crate::folder_scan::scan_with;
use crate::parts::{History, Runtime, SessionId, look, whole_ms};
use crate::terminal::Reader;

pub(crate) fn runtime(adapter: &Arc<KimiAdapter>) -> Runtime {
    let (scans, parses) = (Arc::clone(adapter), Arc::clone(adapter));
    let (stores, locates) = (Arc::clone(adapter.home()), Arc::clone(adapter.home()));
    let logins = Arc::clone(adapter.home());
    Runtime {
        session_id: Some(SessionId {
            from_output: Some(KimiAdapter::session_id_from_output),
            from_filesystem: Some(scan_with(move |search| {
                let (adapter, search) = (Arc::clone(&scans), session_id_search(search));
                Box::pin(async move { adapter.session_id_from_filesystem(&search).await })
            })),
            conversation_starts_at_first_prompt: KimiAdapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            store_evidence: Some(look(
                SessionIdStoreEvidence::Unknown,
                move |query: StoreQuery| {
                    let (target, since) = (query.cli_target.as_ref(), whole_ms(query.spawned_at));
                    stores.store_evidence(&query.cwd, target, since, &query.claimed_session_ids)
                },
            )),
            login_evidence: Some(look(
                SessionIdLoginEvidence::Unknown,
                move |query: LoginQuery| {
                    logins.login_evidence(query.cli_path.as_deref(), query.cli_target.as_ref())
                },
            )),
            ..SessionId::default()
        }),
        history: Some(History {
            locate: Rc::new(move |lookup| {
                let home = Arc::clone(&locates);
                Box::pin(async move {
                    let target = lookup.cli_target.as_ref();
                    home.locate(&lookup.agent_session_id, target).await
                })
            }),
            parser: Rc::new(move |reports_background_commands| {
                let mut parser = parses.session_history_parser(reports_background_commands);
                Box::new(move |content, _| Ok(reading_of_session(parser.parse(content))))
            }),
            is_full_rewrite: KimiAdapter::SESSION_HISTORY_IS_FULL_REWRITE,
            suppresses_output_guess: true,
        }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        session_id: Some(KimiAdapter::session_id_from_output),
        idle: KimiAdapter::detect_idle,
        ..Reader::of(KimiAdapter::detect_first_output)
    })
}
