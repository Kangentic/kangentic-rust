//! What an app starts from, what changes in it meanwhile, and what of it a recording shows.

use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_artifact_viewer::bridge::messages::browser::{OnPaneCloseRequest, OnPaneOpenRequest};
use kangentic_artifact_viewer::bridge::messages::git::OnDiffChanged;
use kangentic_artifact_viewer::bridge::messages::sessions::{
    OnCommandTerminalHistoryChanged, OnExit, OnRemoved,
};
use kangentic_shared_types::{
    ActivityState, AgentDetectionInfo, AppConfig, BoardConfigGetShortcutsResultItem,
    BrowserCrashKind, Number, Session,
};
use kangentic_ui_command_bar::command_terminal_page::CommandTerminalPage;
use kangentic_ui_stores_board::sessions::{
    CommandTerminalReveal, TransientSessionEntry, build_session_by_task_id, transient_key,
};
use kangentic_ui_stores_board::{Ids, Shared};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::project;

/// The pushes, and their parameters in their order.
const PUSHES: [(&str, &str, &[&str]); 6] = [
    (
        OnRemoved::METHOD,
        OnRemoved::CHANNEL,
        &["sessionId", "session", "projectId"],
    ),
    (
        OnDiffChanged::METHOD,
        OnDiffChanged::CHANNEL,
        &["worktreePath"],
    ),
    (
        OnExit::METHOD,
        OnExit::CHANNEL,
        &["sessionId", "exitCode", "projectId", "intentional"],
    ),
    (
        OnPaneOpenRequest::METHOD,
        OnPaneOpenRequest::CHANNEL,
        &["projectId", "taskId", "purpose"],
    ),
    (
        OnPaneCloseRequest::METHOD,
        OnPaneCloseRequest::CHANNEL,
        &["projectId", "taskIds"],
    ),
    (
        OnCommandTerminalHistoryChanged::METHOD,
        OnCommandTerminalHistoryChanged::CHANNEL,
        &["projectId"],
    ),
];

/// The channel of a push, and what it says there.
pub fn push_of(method: &str, values: &[Value]) -> Option<(&'static str, Value)> {
    let (_, channel, names) = PUSHES.iter().find(|(name, ..)| *name == method)?;
    let names = names.iter().map(|name| (*name).to_owned());
    let push: Map<String, Value> = names.zip(values.iter().cloned()).collect();
    Some((channel, push.into()))
}

/// What a scene starts from, and what a `state` step changes.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct World {
    #[serde(deserialize_with = "given")]
    project: Option<Option<String>>,
    sessions: Option<Vec<Session>>,
    pairs: Option<Vec<Pair>>,
    open: Option<Vec<String>>,
    held: Option<Vec<String>>,
    guests: Option<Vec<String>>,
    offscreen: Option<Vec<String>>,
    /// The pages out of sight that an agent works in.
    driven: Option<Vec<String>>,
    crashed: Option<Vec<(String, BrowserCrashKind)>>,
    changes: Option<Vec<String>>,
    shell: Option<Vec<String>>,
    ratio: Option<IndexMap<String, Number>>,
    is_visible: Option<bool>,
    /// The panel waits for terminals that come back.
    opening: Option<bool>,
    popped_out: Option<Vec<String>>,
    config: Option<Value>,
    updates: Option<Updates>,
    usage_page: Option<bool>,
    activity: Option<IndexMap<String, ActivityState>>,
    /// The sessions whose agent has drawn something.
    first_output: Option<Vec<String>>,
    shortcuts: Option<Vec<BoardConfigGetShortcutsResultItem>>,
    agents: Option<Vec<AgentDetectionInfo>>,
    /// A session to bring to the front.
    reveal: Option<String>,
    /// Prompts that wait for a terminal of their own.
    launches: Option<Vec<String>>,
}

/// Tells `null` from a value that is not there.
fn given<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    source: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(source).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    project_id: String,
    slot: String,
    session_id: String,
    branch: Option<String>,
}

impl Pair {
    pub fn keyed(self) -> (String, Shared<TransientSessionEntry>) {
        let key = transient_key(&self.project_id, &self.slot);
        let entry = TransientSessionEntry {
            project_id: self.project_id,
            slot: self.slot,
            session_id: self.session_id,
            branch: self.branch,
        };
        (key, Shared::new(entry))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Updates {
    launch_checked: Option<bool>,
    landing: Option<bool>,
    page_open: Option<bool>,
}

/// The settings with some of them changed.
fn merged(config: &AppConfig, change: &Value) -> Shared<AppConfig> {
    let mut whole = serde_json::to_value(config).unwrap();
    let change = change.as_object().unwrap().clone();
    whole.as_object_mut().unwrap().extend(change);
    Shared::new(serde_json::from_value(whole).unwrap())
}

pub fn change(page: &CommandTerminalPage, world: World) {
    if let Some(id) = &world.project {
        page.projects
            .set(|state| state.current_project = id.as_deref().map(project));
    }
    page.sessions.set(|state| {
        if let Some(sessions) = world.sessions {
            let sessions: Vec<_> = sessions.into_iter().map(Shared::new).collect();
            state.session_by_task_id = build_session_by_task_id(&sessions);
            state.sessions = Shared::new(sessions);
        }
    });
    // One after the other, as the original's: a window takes a terminal that has no pair yet.
    page.sessions.set(|state| {
        let put = |ids: &mut Ids, value: Option<Vec<String>>| {
            if let Some(value) = value {
                *ids = Shared::new(value.into_iter().collect());
            }
        };
        if let Some(pairs) = world.pairs {
            state.transient_sessions = Shared::new(pairs.into_iter().map(Pair::keyed).collect());
        }
        put(&mut state.browser_open_tasks, world.open);
        put(&mut state.browser_held_tasks, world.held);
        put(&mut state.browser_offscreen_tasks, world.offscreen);
        put(&mut state.browser_offscreen_driven_tasks, world.driven);
        put(&mut state.changes_open_tasks, world.changes);
        put(&mut state.shell_open_entities, world.shell);
        if let Some(guests) = world.guests {
            state.browser_guest_tasks = Shared::new(guests.into_iter().map(|id| (id, 1)).collect());
        }
        if let Some(crashed) = world.crashed {
            state.browser_crashed_tasks = Shared::new(crashed.into_iter().collect());
        }
        if let Some(ratio) = world.ratio {
            state.divider_ratio = Shared::new(ratio);
        }
        if let Some(is_visible) = world.is_visible {
            state.command_bar_visible = is_visible;
        }
        if let Some(opening) = world.opening {
            state.command_bar_opening = opening;
        }
        if let Some(activity) = world.activity {
            state.session_activity = Shared::new(activity);
        }
        if let Some(ready) = world.first_output {
            state.session_first_output =
                Shared::new(ready.into_iter().map(|id| (id, true)).collect());
        }
        if let Some(session_id) = world.reveal {
            state.command_terminal_reveal = Some(Shared::new(CommandTerminalReveal {
                project_id: "p".to_owned(),
                session_id,
            }));
        }
        for prompt_id in world.launches.iter().flatten() {
            state.request_command_terminal_prompt_launch("p", prompt_id);
        }
    });
    if let Some(shortcuts) = world.shortcuts {
        page.windows
            .board
            .set(|state| state.shortcuts = Shared::new(shortcuts));
    }
    if let Some(agents) = world.agents {
        page.configs
            .set(|state| state.agent_list = Shared::new(agents));
    }
    if let Some(open) = world.popped_out {
        page.windows.pop_outs.set(|state| state.set_open(open));
    }
    if let Some(config) = world.config {
        page.configs.set(|state| {
            state.config = merged(&state.config, &config);
            state.global_config = merged(&state.global_config, &config);
        });
    }
    if let Some(updates) = world.updates {
        page.pages.updater.set(|state| {
            state.launch_checked = updates.launch_checked.unwrap_or(state.launch_checked);
            state.landing = updates.landing.unwrap_or(state.landing);
            state.page_open = updates.page_open.unwrap_or(state.page_open);
        });
    }
    if let Some(is_open) = world.usage_page {
        page.pages.usage.set(|state| state.stats_open = is_open);
    }
}

/// The parts a scene shows.
pub fn parts(page: &CommandTerminalPage) -> Vec<(&'static str, Value)> {
    let state = page.sessions.get();
    let configs = page.configs.get();
    let pairs = state.transient_sessions.values();
    let pairs = pairs.map(|pair| json!([pair.slot, pair.session_id, pair.branch]));
    let sessions = state.sessions.iter().map(|session| json!(session.id));
    let layer = page.windows.layers.command.get();
    let windows = layer.windows.values();
    let windows = windows.map(|window| json!([window.id, window.anchor]));
    let resumes = state.pending_command_terminal_resumes.iter();
    let resumes = resumes.map(|(key, asked)| (key.clone(), json!(asked.agent_session_id)));
    vec![
        ("open", json!(*state.browser_open_tasks)),
        ("held", json!(*state.browser_held_tasks)),
        ("changes", json!(*state.changes_open_tasks)),
        ("shell", json!(*state.shell_open_entities)),
        ("ratio", json!(*state.divider_ratio)),
        ("refreshes", json!(*state.browser_url_refresh_tokens)),
        ("pairs", pairs.collect()),
        ("sessions", sessions.collect()),
        ("opening", json!(state.command_bar_opening)),
        ("isVisible", json!(state.command_bar_visible)),
        ("opens", json!(state.pending_open_command_terminal)),
        ("hides", json!(state.command_bar_hide_nonce)),
        ("rail", json!(configs.config.command_terminal_rail)),
        (
            "openProject",
            json!(configs.global_config.command_terminal_open_project_id),
        ),
        ("windows", windows.collect()),
        ("focused", json!(layer.focused_window_id)),
        ("expanded", json!(layer.expanded_window_id)),
        ("resumes", resumes.collect::<Map<String, Value>>().into()),
        ("prompts", json!(*state.pending_command_terminal_prompts)),
    ]
}
