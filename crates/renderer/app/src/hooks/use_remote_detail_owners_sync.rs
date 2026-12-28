//! Keeps the list of tasks that other windows show.

use std::collections::HashSet;

use kangentic_artifact_viewer::bridge::messages::task_detail_ownership::OnRemoteOwnersChanged;
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores_board::Shared;

use crate::frame::use_frame;

pub fn use_remote_detail_owners_sync() {
    let frame = use_frame();
    use_effect_with((), move |()| {
        let sessions = frame.sessions.clone();
        Some(frame.hear(move |push: OnRemoteOwnersChanged| {
            let task_ids: Vec<String> =
                push.owners.into_iter().map(|owner| owner.task_id).collect();
            let state = sessions.get();
            let current = &state.remote_detail_task_ids;
            let is_same = {
                let incoming: HashSet<&String> = task_ids.iter().collect();
                current.len() == task_ids.len()
                    && current.iter().all(|task_id| incoming.contains(task_id))
            };
            if !is_same {
                sessions.set(|state| state.remote_detail_task_ids = Shared::new(task_ids));
            }
        }))
    });
}
