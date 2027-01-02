//! Every store a scenario can act on, under its name in the recordings.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_ui_stores::accounts::{Accounts, AccountsState};
use kangentic_ui_stores::agent_drive::AgentDriveState;
use kangentic_ui_stores::announcements::{Announcements, AnnouncementsState};
use kangentic_ui_stores::backlog::{Backlog, BacklogState};
use kangentic_ui_stores::config::{ConfigState, Configs};
use kangentic_ui_stores::dictation::DictationState;
use kangentic_ui_stores::knowledge_graph::{KnowledgeGraph, KnowledgeGraphState};
use kangentic_ui_stores::leftover_processes::{LeftoverProcesses, LeftoverProcessesState};
use kangentic_ui_stores::local_artifacts::{LocalArtifacts, LocalArtifactsState};
use kangentic_ui_stores::mobile::{Mobile, MobileState};
use kangentic_ui_stores::monitor::{Monitor, MonitorState};
use kangentic_ui_stores::pop_out::{PopOutState, PopOuts};
use kangentic_ui_stores::pr_sign_in::{PrSignInState, PrSignIns};
use kangentic_ui_stores::projects::{Projects, ProjectsState};
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica, SessionState};
use kangentic_ui_stores::ssh::{SshHosts, SshState};
use kangentic_ui_stores::toasts::{Toasts, ToastsState};
use kangentic_ui_stores::updater::{Updater, UpdaterState};
use kangentic_ui_stores::usage_dashboard::{UsageDashboard, UsageDashboardState};
use kangentic_ui_stores::workflows::{DetailWatch, Workflows, WorkflowsState};
use kangentic_ui_stores::workflows_page::{WorkflowsPage, WorkflowsPageState};
use kangentic_ui_stores::{Board, BoardState, Shared, State, Store, Subscription};
use kangentic_ui_utils_board::board::activity_reason_start::ReasonStarts;
use serde_json::{Map, Value};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, Shown, fields, read, settings_of};
use crate::{artifacts, graph, pages, projects, sessions, settings, small_stores, workflows};

/// Lists the stores once: how the stage holds each, and how its changes are written.
macro_rules! stage {
    ($($name:ident $text:literal: $kind:ty, $state:ty, $shown:expr;)+) => {
        pub struct Stage {
            $(pub $name: $kind,)+
            pub window: Rc<FakeWindow>,
            _appearance: Subscription,
            _usage_settings: Subscription,
            pub reasons: Rc<ReasonStarts>,
            /// The windows that watch a workflow, the oldest first.
            pub watches: RefCell<Vec<DetailWatch>>,
        }

        /// The states of one moment.
        pub struct Moment {
            $($name: Rc<$state>,)+
        }

        impl Stage {
            pub fn now(&self) -> Moment {
                Moment { $($name: self.$name.get(),)+ }
            }

            pub fn changes_since(&self, before: &Moment, part: &mut Map<String, Value>) {
                $({
                    let now = self.$name.get();
                    let changed = now.changes_since(&before.$name);
                    let names: Vec<_> = changed.into_iter().map(|field| field.as_str()).collect();
                    if !names.is_empty() {
                        let shown: Shown<$state> = $shown;
                        part.insert($text.to_owned(), fields(&*now, &*before.$name, &names, &shown));
                    }
                })+
            }

            /// Every field of every store, as `start-state` has them.
            pub fn everything(&self) -> Value {
                let mut everything = Map::new();
                $({
                    let now = self.$name.get();
                    let written = serde_json::to_value(&*now).unwrap();
                    let names: Vec<&str> = written.as_object().unwrap().keys().map(String::as_str).collect();
                    let shown: Shown<$state> = $shown;
                    everything.insert($text.to_owned(), all_fields(&*now, &names, &shown));
                })+
                everything.into()
            }
        }
    };
}

/// The fields as they are, with nothing to compare them with.
fn all_fields<S: State + serde::Serialize>(now: &S, names: &[&str], shown: &Shown<S>) -> Value {
    let whole = Shown {
        ordered: shown.ordered,
        ..Shown::default()
    };
    fields(now, now, names, &whole)
}

fn ordered<S>(ordered: &'static [&'static str]) -> Shown<S> {
    Shown {
        ordered,
        ..Shown::default()
    }
}

stage! {
    agent_drive "agentDrive": Store<AgentDriveState>, AgentDriveState, ordered(&["driveReasons", "userInterrupts"]);
    announcements "announcements": Announcements, AnnouncementsState, ordered(&[]);
    leftover_processes "leftoverProcesses": LeftoverProcesses, LeftoverProcessesState,
        ordered(&["reports", "reportToasts", "stopStates"]);
    mobile "mobile": Mobile, MobileState, ordered(&[]);
    pop_out "popOut": PopOuts, PopOutState, ordered(&[]);
    pr_sign_in "prSignIn": PrSignIns, PrSignInState, ordered(&["missingByUrl", "askInFlight"]);
    updater "updater": Updater, UpdaterState, ordered(&[]);
    config "config": Configs, ConfigState,
        Shown { differences: &["config", "globalConfig"], ..Shown::default() };
    toasts "toasts": Toasts, ToastsState, Shown { rows: Some(settings::toast_rows), ..Shown::default() };
    accounts "accounts": Accounts, AccountsState, ordered(&[]);
    projects "projects": Projects, ProjectsState,
        Shown { ordered: &["pausedTasksByProject", "boardsByProject"], rows: Some(projects::project_rows), ..Shown::default() };
    ssh "ssh": SshHosts, SshState, ordered(&[]);
    workflows "workflows": Workflows, WorkflowsState, Shown {
        ordered: &[
            "supersededBy",
            "homeSummaries",
            "watchedDetails",
            "agentUnavailable",
            "agentSetupNeeded",
            "agentStartsOnRequest",
        ],
        rows: Some(workflows::workflow_rows),
        ..Shown::default()
    };
    workflows_page "workflowsPage": WorkflowsPage, WorkflowsPageState, ordered(&[]);
    backlog "backlog": Backlog, BacklogState, Shown { rows: Some(pages::backlog_rows), ..Shown::default() };
    dictation "dictation": Store<DictationState>, DictationState, ordered(&[]);
    monitor "monitor": Monitor, MonitorState, Shown { rows: Some(pages::monitor_rows), ..Shown::default() };
    usage_dashboard "usageDashboard": UsageDashboard, UsageDashboardState, ordered(&["cache"]);
    local_artifacts "localArtifacts": LocalArtifacts, LocalArtifactsState, ordered(&["byKey", "publishing"]);
    knowledge_graph "knowledgeGraph": KnowledgeGraph, KnowledgeGraphState,
        Shown { ordered: &["scopeSnapshots"], rows: Some(graph::graph_rows), ..Shown::default() };
    sessions "sessions": SessionReplica, SessionState,
        Shown { ordered: &["_sessionByTaskId"], rows: Some(sessions::session_rows), ..Shown::default() };
    board "board": Board, BoardState, ordered(&[]);
}

/// Puts what a scenario starts with in the fields of a state, by their names in the original.
macro_rules! started {
    ($start:expr, $state:ty; $($field:ident $name:literal),* $(,)?) => {{
        #[allow(unused_mut, reason = "most stores always start empty")]
        let mut state = <$state>::default();
        for (name, value) in $start.as_object().into_iter().flatten() {
            match name.as_str() {
                $($name => state.$field = crate::play::read(value.clone()),)*
                _ => panic!("nothing fills {name}"),
            }
        }
        Store::new(state)
    }};
}

impl Stage {
    pub fn new(window: &Rc<FakeWindow>, scenario: &Value) -> Self {
        let start = &scenario["start"];
        let mut settings = ConfigState::default();
        if let Some(named) = scenario.get("settings") {
            settings.config = Shared::new(read(settings_of(named)));
            settings.global_config = settings.config.clone();
        }
        let config = Configs::new(Store::new(settings), window.clone());
        let toasts = Toasts::new(Store::default(), window.clone(), config.clone());
        window.toasts.replace(Some(toasts.clone()));
        let projects = Projects::new(Store::default(), window.clone(), config.clone());
        window.projects.replace(Some(projects.clone()));
        let pop_out = PopOuts::new(Store::default(), window.clone());
        let reasons = Rc::new(ReasonStarts::default());
        let usage_dashboard = UsageDashboard::new(Store::default(), window.clone(), config.clone());
        let updater = Updater::new(Store::default(), window.clone());
        let neighbors = SessionNeighbors {
            configs: config.clone(),
            updater: updater.clone(),
            reasons: reasons.clone(),
        };
        let sessions = SessionReplica::new(Store::default(), window.clone(), neighbors);
        window.sessions.replace(Some(sessions.clone()));
        let workflows = Workflows::new(Store::default(), window.clone(), sessions.clone());
        let board = Board::new(Store::default(), sessions.store().clone(), window.clone());
        let stage = Self {
            sessions,
            board: board.clone(),
            backlog: Backlog::new(Store::default(), window.clone(), board),
            dictation: Store::default(),
            local_artifacts: LocalArtifacts::new(Store::default(), window.clone()),
            knowledge_graph: KnowledgeGraph::new(Store::default(), window.clone()),
            monitor: Monitor::new(Store::default(), window.clone(), reasons.clone()),
            reasons,
            _usage_settings: usage_dashboard.follow_settings(),
            usage_dashboard,
            agent_drive: Store::default(),
            announcements: Announcements::new(Store::default(), window.clone()),
            leftover_processes: LeftoverProcesses::new(Store::default(), window.clone()),
            mobile: Mobile::new(Store::default(), window.clone()),
            workflows_page: WorkflowsPage::new(
                Store::default(),
                window.clone(),
                (workflows.clone(), pop_out.clone()),
            ),
            workflows,
            watches: RefCell::default(),
            pop_out,
            pr_sign_in: PrSignIns::new(
                started!(start["prSignIn"], PrSignInState; missing_by_url "missingByUrl"),
                window.clone(),
            ),
            updater,
            _appearance: config.follow_appearance(),
            config,
            toasts,
            accounts: Accounts::new(Store::default(), window.clone()),
            ssh: SshHosts::new(Store::default(), window.clone(), projects.clone()),
            projects,
            window: window.clone(),
        };
        projects::log_ended_terminals(&stage);
        stage
    }

    pub fn act(&self, name: &str, arguments: &Arguments) -> Gave {
        small_stores::act(self, name, arguments)
            .or_else(|| settings::act(self, name, arguments))
            .or_else(|| projects::act(self, name, arguments))
            .or_else(|| workflows::act(self, name, arguments))
            .or_else(|| pages::act(self, name, arguments))
            .or_else(|| artifacts::act(self, name, arguments))
            .or_else(|| graph::act(self, name, arguments))
            .or_else(|| sessions::act(self, name, arguments))
            .unwrap_or_else(|| panic!("no action {name}"))
    }
}
