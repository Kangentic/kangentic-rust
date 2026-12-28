//! Tells new output from a redraw, so that a resized terminal does not make an idle agent look busy.

use std::collections::{HashMap, HashSet, VecDeque};

use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_escapes;
use kangentic_shared_types::ActivityState;

/// How many chunks are remembered for each session.
const DEDUP_HISTORY_SIZE: usize = 16;
/// How long after a resize an idle session's output is a redraw.
const GRACE_PERIOD_MS: f64 = 1_500.0;

/// The host owns it, and passes the time.
#[derive(Default)]
pub struct ResizeManager {
    recent_frames: HashMap<String, VecDeque<String>>,
    last_resize_at_ms: HashMap<String, f64>,
    sessions_ever_woken: HashSet<String>,
}

/// The chunk as a person reads it, with one space for any run of spaces and line ends.
fn normalize(data: &str) -> String {
    let stripped;
    let text = if data.contains('\x1b') {
        stripped = strip_ansi_escapes(data);
        &stripped
    } else {
        data
    };
    let words: Vec<&str> = text
        .split(js::is_space)
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

impl ResizeManager {
    pub fn notify_resize(&mut self, session_id: &str, now_ms: f64) {
        self.last_resize_at_ms.insert(session_id.to_owned(), now_ms);
    }

    /// Whether a chunk of output is news. One that was seen lately is not, and neither is anything right after
    /// a resize, unless the session works or has never shown anything.
    pub fn should_notify_on_data(
        &mut self,
        session_id: &str,
        data: &str,
        activity: Option<ActivityState>,
        now_ms: f64,
    ) -> bool {
        let frame = normalize(data);
        if frame.is_empty() {
            return false;
        }
        let history = self.recent_frames.entry(session_id.to_owned()).or_default();
        if history.contains(&frame) {
            return false;
        }
        history.push_back(frame);
        if history.len() > DEDUP_HISTORY_SIZE {
            history.pop_front();
        }

        // The original counts a session that was never resized as resized in 1970.
        let last_resize_at_ms = self
            .last_resize_at_ms
            .get(session_id)
            .copied()
            .unwrap_or(0.0);
        let is_redraw = now_ms - last_resize_at_ms < GRACE_PERIOD_MS
            && activity == Some(ActivityState::Idle)
            && self.sessions_ever_woken.contains(session_id);
        if !is_redraw {
            self.sessions_ever_woken.insert(session_id.to_owned());
        }
        !is_redraw
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.recent_frames.remove(session_id);
        self.last_resize_at_ms.remove(session_id);
        self.sessions_ever_woken.remove(session_id);
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Step {
        Resize(String, f64),
        Data(String, String, Option<ActivityState>, f64),
        Remove(String),
    }

    #[test]
    fn stories_match_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "resize-redraws") {
            let mut manager = ResizeManager::default();
            let mut story = Vec::new();
            for step in crate::testing::steps::<Step>(&case) {
                let mut answer = None;
                match step {
                    Step::Data(session_id, data, activity, now_ms) => {
                        answer = Some(manager.should_notify_on_data(
                            &session_id,
                            &data,
                            activity,
                            now_ms,
                        ));
                    }
                    Step::Resize(session_id, now_ms) => manager.notify_resize(&session_id, now_ms),
                    Step::Remove(session_id) => manager.remove_session(&session_id),
                }
                story.push(answer);
            }
            case.assert_returns(&story);
        }
    }
}
