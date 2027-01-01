//! `QwenAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_common::agent::hooks::hook_utils::parse_bridge_event_line;
use kangentic_agent_qwen_code::QwenAdapter;
use kangentic_agent_qwen_code::session_text::{
    parse_session_start, parse_status, session_id_from_hook, session_id_from_output,
    shows_idle_prompt,
};
use kangentic_agent_qwen_code::transcript::parse_session_history;
use kangentic_pty_host::core::agent::TerminalAgent;
use kangentic_pty_lifecycle::readers::session_history_reader::HistoryReading;
use kangentic_shared_types::{SessionUsage, SessionUsagePatch, SessionUsagePatchContextWindow};

use crate::parts::{History, Runtime, SessionId, StatusFile};
use crate::terminal::Reader;

pub(crate) fn runtime(adapter: &Arc<QwenAdapter>) -> Runtime {
    let adapter = Arc::clone(adapter);
    Runtime {
        status_file: Some(StatusFile {
            parse_status: Some(parse_status),
            parse_session_start: Some(parse_session_start),
            ..StatusFile::of_events(parse_bridge_event_line)
        }),
        session_id: Some(SessionId {
            from_hook: Some(session_id_from_hook),
            from_output: Some(session_id_from_output),
            follows_session_start_moves: QwenAdapter::FOLLOWS_SESSION_START_MOVES,
            ..SessionId::default()
        }),
        history: Some(History {
            locate: Rc::new(move |lookup| {
                let adapter = Arc::clone(&adapter);
                Box::pin(async move {
                    let (id, target) = (&lookup.agent_session_id, lookup.cli_target.as_ref());
                    adapter
                        .locate_live_session_history(id, &lookup.cwd, target)
                        .await
                })
            }),
            parser: Rc::new(|_| {
                Box::new(|content, _| {
                    let told = parse_session_history(content);
                    Ok(HistoryReading {
                        usage: told.usage.map(patch_of),
                        events: told.events,
                        activity: told.activity,
                    })
                })
            }),
            is_full_rewrite: QwenAdapter::SESSION_HISTORY_IS_FULL_REWRITE,
            suppresses_output_guess: true,
        }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

/// Qwen's file tells the whole usage, so all of it is laid over what the session has.
fn patch_of(usage: SessionUsage) -> SessionUsagePatch {
    let window = usage.context_window;
    SessionUsagePatch {
        cost: Some(usage.cost),
        tool_call_count: usage.tool_call_count,
        model: Some(usage.model),
        session_id: usage.session_id,
        first_capture_session_id: usage.first_capture_session_id,
        transcript_path: usage.transcript_path,
        rate_limits: usage.rate_limits,
        context_window: Some(SessionUsagePatchContextWindow {
            used_percentage: Some(window.used_percentage),
            used_tokens: Some(window.used_tokens),
            cache_tokens: Some(window.cache_tokens),
            total_input_tokens: Some(window.total_input_tokens),
            total_output_tokens: Some(window.total_output_tokens),
            context_window_size: Some(window.context_window_size),
        }),
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        session_id: Some(session_id_from_output),
        idle: shows_idle_prompt,
        ..Reader::of(QwenAdapter::detect_first_output)
    })
}
