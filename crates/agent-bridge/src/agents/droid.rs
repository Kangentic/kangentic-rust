//! `DroidAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_claude::droid::DroidAdapter;
use kangentic_agent_claude::droid::droid_adapter::shows_droid;
use kangentic_agent_claude::droid::hook_manager::{
    parse_droid_session_id_from_hook, parse_droid_session_start,
};
use kangentic_agent_claude::droid::idle_prompt::draws_droid_idle_prompt;
use kangentic_agent_common::agent::hook_utils::parse_bridge_event_line;
use kangentic_pty_host::core::agent::TerminalAgent;

use crate::folder_scan::scan_with;
use crate::parts::{Runtime, SessionId, StatusFile};
use crate::terminal::Reader;

pub(crate) fn runtime(adapter: &Arc<DroidAdapter>) -> Runtime {
    let adapter = Arc::clone(adapter);
    Runtime {
        idle_prompt_ends_open_turn: true,
        status_file: Some(StatusFile {
            parse_session_start: Some(parse_droid_session_start),
            ..StatusFile::of_events(parse_bridge_event_line)
        }),
        session_id: Some(SessionId {
            from_hook: Some(parse_droid_session_id_from_hook),
            from_filesystem: Some(scan_with(move |search| {
                let adapter = Arc::clone(&adapter);
                Box::pin(async move {
                    let target = search.cli_target.as_ref();
                    let looking = adapter.capture_session_id(search.spawned_at_ms, &search.cwd, target);
                    looking.await
                })
            })),
            follows_session_start_moves: true,
            ..SessionId::default()
        }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        idle: draws_droid_idle_prompt,
        ..Reader::of(shows_droid)
    })
}
