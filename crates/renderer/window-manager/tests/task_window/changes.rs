//! What changes around a task window, by the names that the recorder and the walks have for it.

use indexmap::IndexSet;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::Ids;
use kangentic_ui_stores_board::sessions::TaskRequest;
use serde_json::Value;

use crate::stage::{Stage, put_sessions, read};

pub const TASK: &str = "task-1";

/// Does one of them, or says that it knows none of this name.
pub fn change(stage: &Stage, name: &str, values: &[Value]) -> bool {
    let sessions = &stage.fake.app.replica;
    match name {
        "sessions" => put_sessions(stage, values),
        "opens" => {
            let set = |name: &str| -> Ids {
                let is_named = values.iter().any(|value| value == name);
                let ids: IndexSet<String> = is_named.then(|| TASK.to_owned()).into_iter().collect();
                Shared::new(ids)
            };
            sessions.set(|state| {
                state.browser_open_tasks = set("browser");
                state.changes_open_tasks = set("changes");
                state.shell_open_entities = set("shell");
                state.artifacts_open_tasks = set("artifacts");
            });
        }
        "guest" => {
            sessions.set(|state| {
                let page = (values[0] == true).then(|| (TASK.to_owned(), 7));
                state.browser_guest_tasks = Shared::new(page.into_iter().collect());
            });
        }
        "edit" => sessions.request_task_edit(TASK),
        "asks for artifacts" => {
            sessions.set(|state| {
                state.artifacts_view_request = Some(Shared::new(TaskRequest {
                    task_id: TASK.to_owned(),
                }));
            });
        }
        "label" => {
            sessions.set(|state| {
                let label = values[0].as_str();
                let label = label.map(|label| (TASK.to_owned(), label.to_owned()));
                state.pending_command_label = Shared::new(label.into_iter().collect());
            });
        }
        "skipDeleteConfirm" => {
            stage.fake.configs.store().set(|state| {
                let mut config = (*state.config).clone();
                config.skip_delete_confirm = values[0] == true;
                state.config = Shared::new(config);
            });
        }
        "popOuts" => {
            stage.fake.app.pages.pop_outs.set(|state| {
                state.open_instance_keys = Shared::new(read(&values[0]));
            });
        }
        _ => return false,
    }
    true
}
