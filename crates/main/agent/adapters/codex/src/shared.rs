//! Small things the adapter needs.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

pub(crate) use kangentic_agent_adapters_shared::codex_aider::shared::{
    filled, js_regex, lines_of, locked, share,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;

/// One lock for each key somebody works on.
#[derive(Debug, Default)]
pub(crate) struct Turns(Mutex<HashMap<String, Arc<Mutex<()>>>>);

impl Turns {
    /// Waits until nobody else works on `key`, then does the work.
    pub(crate) fn take<Answer>(&self, key: &str, work: impl FnOnce() -> Answer) -> Answer {
        let turn = Arc::clone(locked(&self.0).entry(key.to_owned()).or_default());
        let answer = {
            let _turn = locked(&turn);
            work()
        };
        let mut turns = locked(&self.0);
        // Only this call and the map hold it, so nobody waits.
        if Arc::strong_count(&turn) == 2 {
            turns.remove(key);
        }
        answer
    }
}

/// `readdirSync(folder)`: by their bytes on macOS and Linux, and as the disk has them on Windows.
pub(crate) fn names_in_order(
    files: &(impl Files + ?Sized),
    platform: Platform,
    folder: &str,
) -> io::Result<Vec<String>> {
    let mut names = files.names_in(folder)?;
    if !platform.is_windows() {
        names.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    }
    Ok(names)
}
