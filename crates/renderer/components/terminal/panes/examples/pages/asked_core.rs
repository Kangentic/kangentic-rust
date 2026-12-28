//! The core of a page: a question by its channel goes to the main process of the walk by its name in
//! `window.electronAPI`, so both pages say the same.

use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::{
    Call, backlog, git, monitor, sessions, task_detail_ownership, tasks,
};
use kangentic_core_link::{Failure, Request};
use kangentic_ui_kit::link::{Answer, CoreLink, Following, RawUpdate};
use serde_json::Value;

use super::board::main_process::MainProcess;

macro_rules! names {
    ($($message:ty),* $(,)?) => { [$((<$message>::NAME, <$message>::METHOD)),*] };
}

/// What the terminals and the monitor ask the core themselves.
const NAMES: [(&str, &str); 14] = names![
    backlog::Demote,
    git::CheckPendingChanges,
    monitor::GetTaskDetail,
    monitor::SetPeekSubscribed,
    sessions::GetActivityStats,
    sessions::GetToolBreakdown,
    sessions::GetToolResultTokens,
    sessions::SetFocused,
    task_detail_ownership::RequestOpen,
    task_detail_ownership::SyncOwned,
    tasks::Delete,
    tasks::Move,
    tasks::Unarchive,
    tasks::Update,
];

pub struct AskedCore(pub Rc<MainProcess>);

impl CoreLink for AskedCore {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let known = NAMES.iter().find(|(channel, _)| *channel == name);
        let method = known.map_or(name, |(_, method)| *method);
        // A message has the parameters of its method, in their order.
        let given = match params {
            Value::Object(params) => params.into_iter().map(|(_, value)| value).collect(),
            _ => Vec::new(),
        };
        let answer = self.0.answer::<Value>(method, Value::Array(given));
        Box::pin(async move {
            let Some(answer) = answer else {
                return Err(Failure::new("NoAnswer", "Nothing answers here"));
            };
            let answer = answer.await;
            answer.map_err(|error| Failure::new("Error", error.message))
        })
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}
