//! `GeminiAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agents_gemini_grok::gemini::{GeminiAdapter, parse_gemini_session_history};
use kangentic_pty_host::core::agent::TerminalAgent;

use super::{reading_of_session, session_id_search};
use crate::folder_scan::scan_with;
use crate::parts::{History, Runtime, SessionId, StatusFile};
use crate::terminal::Reader;

pub(crate) fn runtime(adapter: &Arc<GeminiAdapter>) -> Runtime {
    let (scans, locates) = (Arc::clone(adapter), Arc::clone(adapter));
    Runtime {
        status_file: Some(StatusFile::of_events(GeminiAdapter::parse_event)),
        session_id: Some(SessionId {
            from_hook: Some(GeminiAdapter::session_id_from_hook),
            from_output: Some(GeminiAdapter::session_id_from_output),
            from_filesystem: Some(scan_with(move |search| {
                let (adapter, search) = (Arc::clone(&scans), session_id_search(search));
                Box::pin(async move { adapter.session_id_from_filesystem(&search).await })
            })),
            ..SessionId::default()
        }),
        history: Some(History {
            locate: Rc::new(move |lookup| {
                let adapter = Arc::clone(&locates);
                Box::pin(async move {
                    let (id, cwd) = (&lookup.agent_session_id, &lookup.cwd);
                    adapter
                        .locate_new_session_history(id, cwd, lookup.cli_target.clone())
                        .await
                })
            }),
            parser: Rc::new(|_| {
                Box::new(|content, _| Ok(reading_of_session(parse_gemini_session_history(content))))
            }),
            is_full_rewrite: GeminiAdapter::SESSION_HISTORY_IS_FULL_REWRITE,
            suppresses_output_guess: true,
        }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        session_id: Some(GeminiAdapter::session_id_from_output),
        idle: GeminiAdapter::detect_idle,
        ..Reader::of(GeminiAdapter::detect_first_output)
    })
}
