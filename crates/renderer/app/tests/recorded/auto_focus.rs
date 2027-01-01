//! Which session the bottom panel turns to when another one changes its state.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{ActivityState, Session};
use kangentic_ui_app::app::auto_focus::*;
use serde::Deserialize;

use crate::check;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    session_id: String,
    new_state: ActivityState,
    previous_state: Option<ActivityState>,
    current_active_session_id: Option<String>,
    owned_session_ids: IndexSet<String>,
    session_activity: IndexMap<String, ActivityState>,
    sessions: Vec<Session>,
}

#[test]
fn the_session_to_turn_to() {
    check("auto-focus-target", |case| {
        let change: Change = case.argument(0);
        let input = AutoFocusInput {
            session_id: &change.session_id,
            new_state: change.new_state,
            previous_state: change.previous_state,
            current_active_session_id: change.current_active_session_id.as_deref(),
            owned_session_ids: &change.owned_session_ids,
            session_activity: &change.session_activity,
            sessions: &change.sessions,
        };
        resolve_auto_focus_target(&input).map(str::to_owned)
    });
}
