//! What a page asks for by itself, and what is true of a core that has no agents and no hosts:
//! there are none. Each one goes away with the task that ports its part.
//!
//! What a page asks for only after a click is not here. It is answered as not available yet.

use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::{
    announcements, browser, mobile, pop_out, sessions, ssh, updater,
};
use kangentic_core_link::{LinkError, Request, Services};
use kangentic_shared_types::{QueueSnapshot, UpdatePhase, UpdateStatus};

/// Answers every `R` with the same value.
fn always<R: Request>(
    services: &mut Services,
    answer: impl Fn() -> R::Answer + Send + Sync + 'static,
) -> Result<(), LinkError> {
    services.answer(move |_, _: R| {
        let answer = answer();
        async move { Ok(answer) }
    })
}

/// What a core without sessions says of them.
fn no_sessions(services: &mut Services) -> Result<(), LinkError> {
    always::<sessions::List>(services, Vec::new)?;
    always::<sessions::GetFirstOutput>(services, IndexMap::new)?;
    always::<sessions::GetUsage>(services, IndexMap::new)?;
    always::<sessions::GetActivity>(services, IndexMap::new)?;
    always::<sessions::GetActivityReasons>(services, IndexMap::new)?;
    always::<sessions::GetEventsCache>(services, IndexMap::new)?;
    always::<sessions::GetMessageTrails>(services, IndexMap::new)?;
    always::<sessions::GetQueueSnapshot>(services, || QueueSnapshot {
        columns: Vec::new(),
        global: Vec::new(),
    })?;
    // Which terminals are on the screen, which only a session needs to know.
    always::<sessions::SetFocused>(services, || ())?;
    always::<sessions::SetMounted>(services, || ())
}

/// `has_sessions` is whether a part of the core answers for the sessions.
pub fn answer(services: &mut Services, has_sessions: bool) -> Result<(), LinkError> {
    if !has_sessions {
        no_sessions(services)?;
    }
    always::<pop_out::ListOpen>(services, Vec::new)?;
    always::<mobile::GetTerminalStreams>(services, Vec::new)?;
    always::<ssh::ListHosts>(services, Vec::new)?;
    always::<browser::GetOffscreenSurfaces>(services, Vec::new)?;
    always::<browser::GetCrashedSurfaces>(services, IndexMap::new)?;
    always::<announcements::GetHistory>(services, Vec::new)?;
    always::<updater::GetStatus>(services, || UpdateStatus {
        phase: UpdatePhase::Idle,
        password_required: false,
        supported: false,
        version: None,
        release_notes: None,
        release_date: None,
        last_checked_at: None,
        waiting_agent_count: None,
        blocked: None,
    })?;
    Ok(())
}
