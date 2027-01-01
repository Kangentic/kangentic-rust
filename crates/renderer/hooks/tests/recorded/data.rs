//! What screens read from the stores and ask the main process: labels, models, git, programs and new projects.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AgentDetectionInfo, GitWorkState, GitWorkStateInput, LeftoverStopOutcome, Number,
    ProjectEnsureGitResult, ProjectPathProbe, SelectFolderOptions,
};
use kangentic_ui_hooks::agents::use_agent_capability_resolution::{
    AgentCapabilityResolution, use_agent_capability_resolution,
};
use kangentic_ui_hooks::agents::use_known_models::{
    known_models, model_aliases, model_context_windows, model_display_names, use_known_models,
    use_model_aliases, use_model_context_windows, use_model_display_names,
};
use kangentic_ui_hooks::git::use_git_work_state::{
    GitWorkBadge, GitWorkStateRequest, GitWorkStates, GitWorkWindow, is_working, use_git_work_state,
};
use kangentic_ui_hooks::projects::use_add_project::{
    AddProject, AddProjectWindow, use_add_project,
};
use kangentic_ui_hooks::tasks::use_all_existing_labels::{
    all_existing_labels, use_all_existing_labels,
};
use kangentic_ui_hooks::tasks::use_label_usage::{LabelledItems, use_label_usage};
use kangentic_ui_hooks::use_leftover_recheck::{
    LeftoverRecheckPage, recheck_leftovers, use_leftover_recheck,
};
use kangentic_ui_hooks::window::Answer;
use kangentic_ui_stores::backlog::BacklogState;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::leftover_processes::{LeftoverProcesses, LeftoverProcessesWindow};
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::ssh::{AddProjectDialog, SshState};
use kangentic_ui_stores::toasts::{NewToast, Toast, ToastsState};
use kangentic_ui_stores::window::{
    FailureText, OpenProject, Toast as WindowToast, ToastVariant, Window,
};
use kangentic_ui_stores::{Shared, Store, Subscription, rows};
use kangentic_ui_stores_board::board::BoardState;
use kangentic_ui_utils_board::page::Spawn as _;
use serde_json::{Value, json};

use super::check;
use super::drawing::draw_twice;
use super::play::{FakeWindow, maybe_text, play, read};
use super::samples::{backlog_task, task};

#[test]
fn labels_are_counted_as_they_were() {
    check("label-usage", |case| {
        let input: Value = case.argument(0);
        let with_labels = |name: &str| -> Vec<Value> {
            let lists = input[name].as_array().unwrap();
            lists
                .iter()
                .map(|labels| json!({ "labels": labels }))
                .collect()
        };
        let tasks = |name: &str| Shared::new(rows(with_labels(name).iter().map(task).collect()));
        let backlog = BacklogState {
            items: Shared::new(rows(
                with_labels("backlog").iter().map(backlog_task).collect(),
            )),
            ..BacklogState::default()
        };
        let board = BoardState {
            tasks: tasks("tasks"),
            archived_tasks: tasks("archived"),
            older_label_counts: read(&input["older"]),
            ..BoardState::default()
        };
        let mut config = ConfigState::default();
        config
            .config
            .change(|config| config.backlog.label_colors = read(&input["colors"]));
        let usage = LabelledItems::read(&backlog, &board).label_usage(&config.config);
        let counts: Vec<_> = usage.iter().collect();
        json!({ "usage": counts, "names": all_existing_labels(&usage) })
    });
}

fn agents(list: Vec<AgentDetectionInfo>) -> ConfigState {
    ConfigState {
        agent_list: Shared::new(list),
        ..ConfigState::default()
    }
}

#[test]
fn an_agent_has_the_models_it_had() {
    check("known-models", |case| {
        let agent: Option<String> = case.argument(0);
        let agent = agent.as_deref();
        let mut state = agents(case.argument(1));
        state.config.change(|config| {
            config.discovered_models_by_agent = case.argument(2);
            config.discovered_context_windows_by_agent = case.argument(3);
        });
        json!({
            "models": known_models(&state, agent),
            "aliases": model_aliases(&state, agent),
            "names": model_display_names(&state, agent),
            "windows": model_context_windows(&state, agent),
        })
    });
}

#[test]
fn an_agent_offers_what_it_did() {
    check("agent-capabilities", |case| {
        let (agent, model): (Option<String>, Option<String>) = (case.argument(0), case.argument(1));
        let state = agents(case.argument(2));
        let offered = AgentCapabilityResolution::read(&state, agent.as_deref(), model.as_deref());
        let available = offered.available_agents.iter().map(|agent| &agent.name);
        json!({
            "info": offered.info.as_ref().map(|info| &info.name),
            "available": available.collect::<Vec<_>>(),
            "models": offered.models,
            "effortLevels": offered.effort_levels,
            "supportsModelOverride": offered.supports_model_override,
            "canPickAgent": offered.can_pick_agent,
        })
    });
}

impl GitWorkWindow for FakeWindow {
    fn work_state(&self, input: &GitWorkStateInput) -> Answer<Option<GitWorkState>> {
        self.call("git.workState", &[json!(input)])
    }

    fn subscribe_diff(&self, folder: &str) {
        self.note(json!(["call", "git.subscribeDiff", folder]));
    }

    fn unsubscribe_diff(&self, folder: &str) {
        self.note(json!(["call", "git.unsubscribeDiff", folder]));
    }

    fn on_diff_changed(&self, run: Box<dyn Fn(&str)>) -> Subscription {
        self.follow(
            "git.onDiffChanged",
            Rc::new(move |folder| run(folder.as_str().unwrap())),
        )
    }
}

fn checkout(value: &Value) -> Option<GitWorkStateRequest> {
    value.is_object().then(|| GitWorkStateRequest {
        worktree_path: read(&value["worktreePath"]),
        project_path: read(&value["projectPath"]),
        base_branch: read(&value["baseBranch"]),
        cut_from_branch: read(&value["cutFromBranch"]),
        pushed_branch: read(&value["pushedBranch"]),
        pr_merged: read(&value["prMerged"]),
        pr_head: read(&value["prHead"]),
        session_id: read(&value["sessionId"]),
        on_host: read(&value["onHost"]),
    })
}

/// A badge with a checkout's state.
struct Badge {
    badge: GitWorkBadge,
    sessions: Store<SessionState>,
    request: RefCell<Option<GitWorkStateRequest>>,
    shown: RefCell<Option<GitWorkState>>,
    following: OnceCell<Subscription>,
}

impl Badge {
    fn mount(
        window: &Rc<FakeWindow>,
        states: &GitWorkStates,
        sessions: &Store<SessionState>,
        request: Option<GitWorkStateRequest>,
    ) -> Rc<Self> {
        let badge = Rc::new_cyclic(|badge: &std::rc::Weak<Self>| {
            let badge = badge.clone();
            let redraw =
                window.redraws(move || badge.upgrade().iter().for_each(|badge| badge.draw()));
            Self {
                badge: GitWorkBadge::new(states.clone(), redraw),
                sessions: sessions.clone(),
                request: RefCell::new(request),
                shown: RefCell::default(),
                following: OnceCell::new(),
            }
        });
        let draws = Rc::downgrade(&badge);
        let redraw = window.redraws(move || draws.upgrade().iter().for_each(|badge| badge.draw()));
        let _ = badge
            .following
            .set(sessions.subscribe(move |_, _| redraw()));
        badge.draw();
        badge
    }

    fn draw(&self) {
        let request = self.request.borrow().clone();
        self.shown.replace(self.badge.draw(request.as_ref()));
        self.badge
            .after_draw(is_working(&self.sessions.get(), request.as_ref()));
    }
}

#[test]
fn a_checkout_is_read_when_it_was() {
    check("git-work-state", |case| {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        let states = GitWorkStates::new(
            Rc::<FakeWindow>::clone(&window),
            Rc::<FakeWindow>::clone(&window),
        );
        let sessions = Store::<SessionState>::default();
        let badges: RefCell<IndexMap<String, Rc<Badge>>> = RefCell::default();
        play(&window, &steps, |name, values| {
            let text = |index: usize| values.get(index).and_then(maybe_text);
            match name {
                "show" => {
                    let enabled = values.get(2) != Some(&json!(false));
                    let request = checkout(&values[1]).filter(|_| enabled);
                    let known = badges.borrow().get(&text(0).unwrap()).cloned();
                    if let Some(badge) = known {
                        badge.request.replace(request);
                        badge.draw();
                    } else {
                        let badge = Badge::mount(&window, &states, &sessions, request);
                        badges.borrow_mut().insert(text(0).unwrap(), badge);
                    }
                }
                "hide" => drop(badges.borrow_mut().shift_remove(&text(0).unwrap())),
                "activity" => {
                    let activity = [(text(0).unwrap(), read(&values[1]))];
                    sessions.set(|state| {
                        state
                            .session_activity
                            .change(|known| known.extend(activity))
                    });
                }
                "changed" => window.push("git.onDiffChanged", &values[0]),
                "focus" => window.focus(),
                "refresh" => states.refresh(&text(0).unwrap()),
                "look" => {
                    let badges = badges.borrow();
                    let shown = badges.iter().map(|(name, badge)| {
                        let shown = badge.shown.borrow();
                        json!([name, shown.as_ref().map(|state| state.branch.clone())])
                    });
                    window.note(json!(["shown", shown.collect::<Vec<_>>()]));
                }
                other => unreachable!("{other}"),
            }
        })
    });
}

/// The window as the stores see it.
struct StoreWindow(Rc<FakeWindow>);

impl Window for StoreWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.spawn(work);
    }
    fn now(&self) -> i64 {
        unreachable!()
    }
    fn current_project(&self) -> Option<OpenProject> {
        unreachable!()
    }
    fn add_toast(&self, _toast: WindowToast) {
        unreachable!()
    }
    fn report_failure(&self, _area: &'static str, _operation: &'static str, _error: &CaughtError) {
        unreachable!()
    }
    fn describe_error(&self, _error: &CaughtError) -> String {
        unreachable!()
    }
    fn failure_text(&self, _error: &CaughtError, _reason_fallback: Option<&str>) -> FailureText {
        unreachable!()
    }
    fn as_sentence(&self, _reason: &str) -> String {
        unreachable!()
    }
}

impl LeftoverProcessesWindow for StoreWindow {
    fn stop_leftover_process(&self, _process_id: &str) -> Answer<LeftoverStopOutcome> {
        unreachable!()
    }
    fn check_leftover_processes(&self, process_ids: &[String]) -> Answer<Vec<String>> {
        self.0
            .call("leftoverProcesses.check", &[json!(process_ids)])
    }
}

#[test]
fn programs_are_asked_about_when_they_were() {
    check("leftover-recheck", |case| {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        let toasts = Store::<ToastsState>::default();
        let leftovers =
            LeftoverProcesses::new(Store::default(), Rc::new(StoreWindow(Rc::clone(&window))));
        let page = LeftoverRecheckPage {
            leftovers: leftovers.clone(),
            toasts: toasts.clone(),
            timers: Rc::<FakeWindow>::clone(&window),
            clock: Rc::<FakeWindow>::clone(&window),
            spawn: Rc::<FakeWindow>::clone(&window),
        };
        let running: RefCell<Option<Subscription>> = RefCell::default();
        play(&window, &steps, |name, values| match name {
            "mount" => drop(running.replace(Some(recheck_leftovers(page.clone())))),
            "unmount" => drop(running.take()),
            "leftover" => {
                leftovers.set(|state| {
                    for (name, value) in values[0].as_object().unwrap() {
                        match name.as_str() {
                            "reports" => state.reports = read(value),
                            "reportToasts" => state.report_toasts = read(value),
                            "openReportId" => state.open_report_id = read(value),
                            "stopStates" => state.stop_states = read(value),
                            other => unreachable!("{other}"),
                        }
                    }
                });
            }
            "toasts" => {
                let shown = values.iter().map(|id| {
                    let toast = NewToast::timed(ToastVariant::Info, String::new(), String::new());
                    Toast::resolve(toast, read(id), Number::ZERO, Number::ZERO)
                });
                toasts.set(|state| state.toasts = Shared::new(rows(shown.collect())));
            }
            "look" => {
                let (leftover, toasts) = (leftovers.get(), toasts.get());
                let toasts = toasts.toasts.iter().map(|toast| &toast.id);
                window.note(json!(["shown", {
                    "reportToasts": leftover.report_toasts,
                    "openReportId": leftover.open_report_id,
                    "stopStates": leftover.stop_states,
                    "toasts": toasts.collect::<Vec<_>>(),
                }]));
            }
            other => unreachable!("{other}"),
        })
    });
}

impl AddProjectWindow for FakeWindow {
    fn select_folder(&self, options: &SelectFolderOptions) -> Answer<Option<String>> {
        self.call("dialog.selectFolder", &[json!(options)])
    }

    fn probe_path(&self, path: &str) -> Answer<ProjectPathProbe> {
        self.call("projects.probePath", &[json!(path)])
    }

    fn ensure_git(&self, path: &str) -> Answer<ProjectEnsureGitResult> {
        self.call("projects.ensureGit", &[json!(path)])
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool> {
        let opened = self.call::<Value>("projects.open", &[json!(project_id)]);
        Box::pin(async move { opened.await.is_ok_and(|outcome| outcome == "opened") })
    }

    fn open_project_by_path(&self, path: &str, name: &str) -> Answer<Option<String>> {
        let project = self.call::<Value>(
            "projects.openByPath",
            &[json!(path), json!({ "name": name })],
        );
        Box::pin(async move {
            let id = |project: Value| project["id"].as_str().map(str::to_owned);
            project.await.map(id)
        })
    }

    fn is_group_collapsed(&self, group_id: &str) -> Option<bool> {
        self.groups.borrow().get(group_id).copied()
    }

    fn set_project_group(&self, project_id: &str, group_id: &str) -> LocalBoxFuture<'static, ()> {
        let given = [json!(project_id), json!(group_id)];
        let saved = self.call::<Value>("projects.setGroup", &given);
        Box::pin(async move { drop(saved.await) })
    }

    fn toggle_group_collapsed(&self, group_id: &str) -> LocalBoxFuture<'static, ()> {
        let saved = self.call::<Value>("projectGroups.setCollapsed", &[json!(group_id)]);
        Box::pin(async move { drop(saved.await) })
    }
}

fn play_adding(recording: &str) {
    check(recording, |case| {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        let ssh = Store::<SshState>::default();
        let notes = Rc::clone(&window);
        let _following = ssh.subscribe(move |state, _| {
            if let AddProjectDialog::Chooser { group_id } = &state.add_project_dialog {
                let group_id = group_id.as_ref().map(|group_id| json!(group_id));
                notes.note(Value::Array(
                    [json!("chooser")].into_iter().chain(group_id).collect(),
                ));
            }
        });
        let adding = AddProject {
            window: Rc::<FakeWindow>::clone(&window),
            ssh: ssh.clone(),
        };
        play(&window, &steps, |name, values| match name {
            "start" => adding.start_add_project(values.first().map(read)),
            "start here" => adding.start_local_add_project(values.first().map(read)),
            "groups" => *window.groups.borrow_mut() = read(&values[0]),
            "hosts" => {
                let count: usize = read(&values[0]);
                let host = json!({
                    "host": {
                        "id": "h", "name": "Host", "destination": "host", "key_path": null, "key_created": false,
                        "created_at": "", "removed_at": null, "reveal_pending": false,
                    },
                    "state": "connected", "detail": null, "since": null, "projectCount": 0,
                });
                let hosts = (0..count).map(|_| read(&host)).collect();
                ssh.set(|state| {
                    state.add_project_dialog = AddProjectDialog::default();
                    state.hosts = Shared::new(hosts);
                });
            }
            other => unreachable!("{other}"),
        })
    });
}

#[test]
fn a_project_is_added_as_it_was() {
    play_adding("add-project");
}

/// From the desktop app after 0.74.0, where the menu of a group adds one too.
#[test]
fn a_project_is_added_to_the_group_whose_menu_asked() {
    play_adding("newer/add-project");
}

#[test]
fn the_hooks_of_data_are_drawn() {
    let window = Rc::new(FakeWindow::default());
    let adding = AddProject {
        window: Rc::<FakeWindow>::clone(&window),
        ssh: Store::default(),
    };
    draw_twice(
        |dom| dom.with_root_context(adding),
        || use_add_project().start_local_add_project(None),
    );

    let recheck = LeftoverRecheckPage {
        leftovers: LeftoverProcesses::new(
            Store::default(),
            Rc::new(StoreWindow(Rc::clone(&window))),
        ),
        toasts: Store::default(),
        timers: Rc::<FakeWindow>::clone(&window),
        clock: Rc::<FakeWindow>::clone(&window),
        spawn: Rc::<FakeWindow>::clone(&window),
    };
    draw_twice(|dom| dom.with_root_context(recheck), use_leftover_recheck);

    let sessions = Store::<SessionState>::default();
    let request = checkout(&json!({
        "worktreePath": "/work/a", "projectPath": "/work", "baseBranch": "main", "prMerged": false, "onHost": false,
    }));
    let states = GitWorkStates::new(Rc::<FakeWindow>::clone(&window), window);
    let of_badge = sessions.clone();
    draw_twice(
        |dom| dom.with_root_context(states),
        move || assert!(use_git_work_state(&of_badge, request.clone(), true).is_none()),
    );

    let (backlog, board, config) = (Store::default(), Store::default(), Store::default());
    draw_twice(
        |dom| dom,
        move || {
            assert_eq!(use_label_usage(&backlog, &board, &config).iter().count(), 0);
            assert!(use_all_existing_labels(&backlog, &board, &config).is_empty());
            let agent = Some("claude");
            assert!(use_known_models(&config, agent).is_empty());
            assert!(use_model_aliases(&config, agent).is_empty());
            assert!(use_model_display_names(&config, agent).is_empty());
            assert!(use_model_context_windows(&config, agent).is_empty());
            assert!(
                use_agent_capability_resolution(&config, agent, None)
                    .info
                    .is_none()
            );
        },
    );
}
