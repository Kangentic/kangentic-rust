//! What the page holds now: all of its stores, and a short summary of the ones that matter most.

use std::cell::RefCell;
use std::collections::VecDeque;

use kangentic_ui_stores::accounts::AccountsState;
use kangentic_ui_stores::agent_drive::AgentDriveState;
use kangentic_ui_stores::announcements::AnnouncementsState;
use kangentic_ui_stores::backlog::BacklogState;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::dictation::DictationState;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraphState;
use kangentic_ui_stores::leftover_processes::LeftoverProcessesState;
use kangentic_ui_stores::local_artifacts::LocalArtifactsState;
use kangentic_ui_stores::mobile::MobileState;
use kangentic_ui_stores::monitor::MonitorState;
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::pr_sign_in::PrSignInState;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::ssh::SshState;
use kangentic_ui_stores::toasts::ToastsState;
use kangentic_ui_stores::updater::UpdaterState;
use kangentic_ui_stores::usage_dashboard::UsageDashboardState;
use kangentic_ui_stores::workflows::WorkflowsState;
use kangentic_ui_stores::workflows_page::WorkflowsPageState;
use kangentic_ui_stores::{BoardState, State, Store};
use serde::Serialize;
use serde_json::{Value, json};

use super::store_state::{ReadState, StateValue, StoreStateResult, read_store_state_from};

const RECENT_TOASTS: usize = 50;

/// How the original keeps a field that is a plain object or a list in the state's JSON.
#[derive(Clone, Copy)]
enum Kept {
    Map,
    Set,
    /// An object with a `Set` for each key.
    SetsByKey,
    /// An object with `true` for each key.
    Flags,
}

type KeptFields = &'static [(&'static str, Kept)];

const BACKLOG: KeptFields = &[
    ("selectedIds", Kept::Set),
    ("backlogPriorityFilters", Kept::Set),
    ("backlogLabelFilters", Kept::Set),
];
const BOARD: KeptFields = &[
    ("completingTaskIds", Kept::Set),
    ("completionGates", Kept::Map),
    ("priorityFilters", Kept::Set),
    ("labelFilters", Kept::Set),
    ("lanePins", Kept::Map),
];
const POP_OUT: KeptFields = &[("openInstanceKeys", Kept::Flags)];
const SESSION: KeptFields = &[
    ("_sessionByTaskId", Kept::Map),
    ("changesOpenTasks", Kept::Set),
    ("changesViewedFiles", Kept::SetsByKey),
    ("artifactsOpenTasks", Kept::Set),
    ("browserOpenTasks", Kept::Set),
    ("browserHeldTasks", Kept::Set),
    ("browserGuestTasks", Kept::Map),
    ("browserCrashedTasks", Kept::Map),
    ("browserOffscreenTasks", Kept::Set),
    ("browserOffscreenDrivenTasks", Kept::Set),
    ("maximizedTasks", Kept::Set),
    ("hydratedDetailViewTasks", Kept::Set),
    ("shellOpenEntities", Kept::Set),
];

fn kept_as(value: StateValue, kept: Kept) -> StateValue {
    match (value, kept) {
        (StateValue::Object(members), Kept::Map) => StateValue::Map(members),
        (StateValue::List(items), Kept::Set) => StateValue::Set(items),
        (StateValue::Object(members), Kept::SetsByKey) => {
            let member = |(name, value)| (name, kept_as(value, Kept::Set));
            StateValue::Object(members.into_iter().map(member).collect())
        }
        (StateValue::List(items), Kept::Flags) => {
            let flag = |item| match item {
                StateValue::Plain(Value::String(key)) => {
                    Some((key, StateValue::Plain(true.into())))
                }
                _ => None,
            };
            StateValue::Object(items.into_iter().filter_map(flag).collect())
        }
        (value, _) => value,
    }
}

fn read<S: State + Serialize>(store: &Store<S>, fields: KeptFields) -> Result<StateValue, String> {
    let state = serde_json::to_value(&*store.get()).map_err(|error| error.to_string())?;
    let mut state = StateValue::from(state);
    if let StateValue::Object(members) = &mut state {
        for (name, kept) in fields {
            if let Some(member) = members.get_mut(*name) {
                let value = std::mem::replace(member, StateValue::Plain(Value::Null));
                *member = kept_as(value, *kept);
            }
        }
    }
    Ok(state)
}

/// Every store of the page. A store that is not in here cannot be read from outside.
#[derive(Clone, Default)]
pub struct PreviewStores {
    pub accounts: Store<AccountsState>,
    pub agent_drive: Store<AgentDriveState>,
    pub announcements: Store<AnnouncementsState>,
    pub backlog: Store<BacklogState>,
    pub board: Store<BoardState>,
    pub config: Store<ConfigState>,
    pub dictation: Store<DictationState>,
    pub knowledge_graph: Store<KnowledgeGraphState>,
    pub leftover_processes: Store<LeftoverProcessesState>,
    pub local_artifacts: Store<LocalArtifactsState>,
    pub mobile: Store<MobileState>,
    pub monitor: Store<MonitorState>,
    pub pop_out: Store<PopOutState>,
    pub pr_sign_in: Store<PrSignInState>,
    pub project: Store<ProjectsState>,
    pub session: Store<SessionState>,
    pub ssh: Store<SshState>,
    pub toast: Store<ToastsState>,
    pub updater: Store<UpdaterState>,
    pub usage_dashboard: Store<UsageDashboardState>,
    pub workflow: Store<WorkflowsState>,
    pub workflows_page: Store<WorkflowsPageState>,
}

impl PreviewStores {
    fn registry(&self) -> [(&'static str, ReadState<'_>); 22] {
        [
            ("accounts", Box::new(|| read(&self.accounts, &[]))),
            ("agent-drive", Box::new(|| read(&self.agent_drive, &[]))),
            ("announcements", Box::new(|| read(&self.announcements, &[]))),
            ("backlog", Box::new(|| read(&self.backlog, BACKLOG))),
            ("board", Box::new(|| read(&self.board, BOARD))),
            ("config", Box::new(|| read(&self.config, &[]))),
            ("dictation", Box::new(|| read(&self.dictation, &[]))),
            (
                "knowledge-graph",
                Box::new(|| read(&self.knowledge_graph, &[])),
            ),
            (
                "leftover-processes",
                Box::new(|| read(&self.leftover_processes, &[])),
            ),
            (
                "local-artifacts",
                Box::new(|| read(&self.local_artifacts, &[])),
            ),
            ("mobile", Box::new(|| read(&self.mobile, &[]))),
            ("monitor", Box::new(|| read(&self.monitor, &[]))),
            ("pop-out", Box::new(|| read(&self.pop_out, POP_OUT))),
            ("pr-sign-in", Box::new(|| read(&self.pr_sign_in, &[]))),
            ("project", Box::new(|| read(&self.project, &[]))),
            ("session", Box::new(|| read(&self.session, SESSION))),
            ("ssh", Box::new(|| read(&self.ssh, &[]))),
            ("toast", Box::new(|| read(&self.toast, &[]))),
            ("updater", Box::new(|| read(&self.updater, &[]))),
            (
                "usage-dashboard",
                Box::new(|| read(&self.usage_dashboard, &[])),
            ),
            ("workflow", Box::new(|| read(&self.workflow, &[]))),
            (
                "workflows-page",
                Box::new(|| read(&self.workflows_page, &[])),
            ),
        ]
    }

    /// `readStoreState`: one store by its name, or the part of it at `path`.
    #[must_use]
    pub fn read(&self, store_name: &str, path: Option<&str>) -> StoreStateResult {
        read_store_state_from(&self.registry(), store_name, path)
    }

    /// One store as the original keeps it.
    #[must_use]
    pub fn state(&self, store_name: &str) -> Option<Result<StateValue, String>> {
        let registry = self.registry();
        let store = registry.iter().find(|(name, _)| *name == store_name);
        store.map(|(_, read)| read())
    }
}

/// The element that has the keyboard.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveElement {
    #[serde(rename = "activeElementSelector")]
    pub selector: Option<String>,
    #[serde(rename = "activeElementTag")]
    pub tag: Option<String>,
}

impl ActiveElement {
    /// `describeActiveElement`: a selector that finds the element. The page's body gets none.
    #[must_use]
    pub fn describe(tag: String, id: &str, test_id: Option<&str>, is_body: bool) -> Self {
        let selector = if is_body {
            None
        } else if !id.is_empty() {
            Some(format!("#{id}"))
        } else if let Some(test_id) = test_id.filter(|test_id| !test_id.is_empty()) {
            Some(format!("[data-testid=\"{test_id}\"]"))
        } else {
            Some(tag.to_lowercase())
        };
        Self {
            selector,
            tag: Some(tag),
        }
    }
}

/// How far the page is scrolled.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageScroll {
    pub active_scroll_y: f64,
    pub page_height: Option<i32>,
}

/// The answer of `__kangenticPreviewSnapshot`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererStateSnapshot {
    pub ts: String,
    pub board: Value,
    pub session: Value,
    pub project: Value,
    pub config: Value,
    pub backlog: Value,
    pub toast: Value,
    pub transient: Value,
    pub scroll: PageScroll,
    pub focus: ActiveElement,
    pub recent_toasts: Vec<Value>,
}

/// How long the list of this name is, or `null` for a state without one.
fn count(state: &Value, name: &str) -> Value {
    state[name]
        .as_array()
        .map_or(Value::Null, |items| items.len().into())
}

fn summarize_board(state: &Value) -> Value {
    json!({
        "taskCount": count(state, "tasks"),
        "swimlaneCount": count(state, "swimlanes"),
        "archivedTaskCount": count(state, "archivedTasks"),
        "activeView": state["activeView"],
        // As in the original, always `null`: the board's store has no such field.
        "boardConfig": state["boardConfig"],
    })
}

fn summarize_session(state: &Value) -> Value {
    let dialogs = Some(&state["dialogSessionIds"]).filter(|dialogs| !dialogs.is_null());
    json!({
        "sessionCount": state["sessions"].as_array().map_or(0, Vec::len),
        "activeSessionId": state["activeSessionId"],
        "detailTaskId": state["detailTaskId"],
        "dialogSessionIds": dialogs.cloned().unwrap_or_else(|| json!([])),
        "scrollToEventKey": state["scrollToEventKey"],
        "latestRateLimits": state["latestRateLimits"],
    })
}

fn summarize_backlog(state: &Value) -> Value {
    json!({
        "itemCount": count(state, "items"),
        "selectedCount": count(state, "selectedIds"),
        "hydrated": state["hydrated"],
        "showNewDialog": state["showNewDialog"],
    })
}

/// The stores, and the toasts that came lately. A toast is gone from its store after some seconds.
#[derive(Default)]
pub struct StateMirror {
    pub stores: PreviewStores,
    recent_toasts: RefCell<VecDeque<Value>>,
}

impl StateMirror {
    #[must_use]
    pub fn new(stores: PreviewStores) -> Self {
        Self {
            stores,
            recent_toasts: RefCell::default(),
        }
    }

    /// `pushToastEntry`
    pub fn push_toast_entry(&self, entry: Value) {
        let mut recent = self.recent_toasts.borrow_mut();
        recent.push_back(entry);
        if recent.len() > RECENT_TOASTS {
            recent.pop_front();
        }
    }

    /// `buildPreviewSnapshot`
    ///
    /// # Errors
    /// When a store's state has no JSON.
    pub fn build_preview_snapshot(
        &self,
        ts: String,
        scroll: PageScroll,
        focus: ActiveElement,
    ) -> Result<RendererStateSnapshot, serde_json::Error> {
        let stores = &self.stores;
        let mut session = serde_json::to_value(&*stores.session.get())?;
        Ok(RendererStateSnapshot {
            ts,
            board: summarize_board(&serde_json::to_value(&*stores.board.get())?),
            project: serde_json::to_value(&*stores.project.get())?,
            config: serde_json::to_value(&*stores.config.get())?,
            backlog: summarize_backlog(&serde_json::to_value(&*stores.backlog.get())?),
            toast: serde_json::to_value(&*stores.toast.get())?,
            transient: session["transientSessions"].take(),
            session: summarize_session(&session),
            scroll,
            focus,
            recent_toasts: self.recent_toasts.borrow().iter().cloned().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;

    use super::*;
    use crate::renderer::store_state::sanitize_for_serialization;

    /// The original keeps such a field as an object with `true` under each name.
    #[test]
    fn flags_are_read_as_an_object_of_the_names_that_are_set() {
        let listed = StateValue::from(serde_json::json!(["one", 2, "two"]));
        let flags = kept_as(listed, Kept::Flags);
        assert_eq!(
            sanitize_for_serialization(&flags),
            serde_json::json!({ "one": true, "two": true })
        );
        // A field that is not kept in that way stays as it is.
        let number = StateValue::from(serde_json::json!(1));
        let kept = kept_as(number, Kept::Flags);
        assert_eq!(sanitize_for_serialization(&kept), serde_json::json!(1));
    }

    #[test]
    fn a_summary_has_what_the_original_picks() {
        type Summarize = fn(&Value) -> Value;
        let summaries: [(&str, Summarize); 3] = [
            ("snapshot-board", summarize_board),
            ("snapshot-session", summarize_session),
            ("snapshot-backlog", summarize_backlog),
        ];
        for (name, summarize) in summaries {
            for case in load(env!("CARGO_MANIFEST_DIR"), name) {
                case.assert_returns(&summarize(&case.argument(0)));
            }
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "snapshot-transient") {
            case.assert_returns(&case.argument::<Value>(0)["transientSessions"]);
        }
    }
}
