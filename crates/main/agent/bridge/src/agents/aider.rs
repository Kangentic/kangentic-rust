//! `AiderAdapter.runtime`.

use std::rc::Rc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_aider::AiderAdapter;
use kangentic_agent_aider::Machine;
use kangentic_agent_aider::session_history_parser::locate_aider_history;
use kangentic_pty_host::core::agent::TerminalAgent;

use super::reading_of_launch;
use crate::parts::{History, Runtime};
use crate::terminal::Reader;

pub(crate) fn runtime(machine: Machine) -> Runtime {
    Runtime {
        history: Some(History {
            locate: Rc::new(move |lookup| {
                let machine = machine.clone();
                let looking = tokio::task::spawn_blocking(move || {
                    locate_aider_history(&machine, &lookup.agent_session_id, &lookup.cwd)
                });
                Box::pin(async move { looking.await.unwrap_or(None) })
            }),
            parser: Rc::new(|_| {
                Box::new(|content, _| {
                    Ok(reading_of_launch(AiderAdapter::parse_session_history(
                        content,
                    )))
                })
            }),
            is_full_rewrite: AiderAdapter::HISTORY_IS_FULL_REWRITE,
            suppresses_output_guess: true,
        }),
        ..Runtime::of(ActivitySource::Pty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        idle: AiderAdapter::detects_idle,
        ..Reader::of(AiderAdapter::detects_first_output)
    })
}
