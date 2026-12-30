//! What a page asks for by itself, and what is true of a core that has no agents, no hosts or no phones: there are none.
//! A preview has agents and none of the other two.
//!
//! What a page asks for only after a click is not here. It is answered as not available yet.

use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::{mobile, sessions, ssh};
use kangentic_core_link::{LinkError, Request, Services};
use kangentic_shared_types::QueueSnapshot;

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

/// Whether a part of the core answers for the sessions, and one for the hosts and the phones.
pub fn answer(
    services: &mut Services,
    has_sessions: bool,
    reaches_others: bool,
) -> Result<(), LinkError> {
    if !has_sessions {
        no_sessions(services)?;
    }
    if !reaches_others {
        always::<ssh::ListHosts>(services, Vec::new)?;
        always::<mobile::GetTerminalStreams>(services, Vec::new)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answering a message twice is refused, so this says who has an answer here.
    fn is_answered<R: Request>(services: &mut Services, answer: R::Answer) -> bool
    where
        R::Answer: Clone + Sync,
    {
        always::<R>(services, move || answer.clone()).is_err()
    }

    // runs-here: it only looks which messages have an answer, and asks none of them.
    #[test]
    fn a_preview_says_that_it_has_no_hosts_and_no_phones() {
        for (has_sessions, reaches_others) in [(false, false), (true, false), (true, true)] {
            let mut services = Services::new();
            answer(&mut services, has_sessions, reaches_others).unwrap();
            let answered = [
                is_answered::<sessions::List>(&mut services, Vec::new()),
                is_answered::<ssh::ListHosts>(&mut services, Vec::new()),
                is_answered::<mobile::GetTerminalStreams>(&mut services, Vec::new()),
            ];
            assert_eq!(answered, [!has_sessions, !reaches_others, !reaches_others]);
        }
    }
}
