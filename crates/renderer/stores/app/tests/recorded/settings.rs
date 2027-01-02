//! The settings, the toasts and the accounts.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_types::{
    AgentAccountLoginRequest, AgentAccountLoginStart, AgentAccountPlanCheckResult,
    AgentAccountSwitchResult, AgentAccountsCard, AgentAccountsList, AgentDetectionInfo, AppConfig,
    ConfigPatch, ConfigSetResult, DesignGuideEdit, GitDetectResult, Number, OrUnknown,
    SerializedWorkspace, ThemeMode,
};
use kangentic_ui_stores::accounts::{AccountsWindow, account_name_for, artifact_account_name_for};
use kangentic_ui_stores::config::{ConfigState, ConfigWindow, OverrideEdit};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::toasts::{
    Callback, NewToast, ToastAction, ToastActionIcon, ToastPatch, ToastStay, ToastsState,
};
use kangentic_ui_stores::window::{Answer, Toast, ToastVariant};
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, later, nothing, now, or_error, plain, read, rows_since};
use crate::recorded;
use crate::stage::Stage;

pub fn act(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    act_on_config(stage, name, given)
        .or_else(|| act_on_toasts(stage, name, given))
        .or_else(|| act_on_accounts(stage, name, given))
}

fn act_on_config(Stage { config, .. }: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    let force = || given.has(0).then(|| given.flag(0));
    Some(match name {
        "config.loadConfig" => or_error(config.load_config()),
        "config.updateConfig" => or_error(config.update_config(given.at(0))),
        "config.saveDesignGuide" => or_error(config.save_design_guide(&given.at(0))),
        "config.markProjectOnboarded" => nothing(config.mark_project_onboarded(given.text(0))),
        "config.captureOnboardingBaseline" => {
            nothing(config.capture_onboarding_baseline(given.text(0), given.at(1)))
        }
        "config.resetOnboarding" => or_error(config.reset_onboarding(given.text(0))),
        "config.saveWorkspaceForProject" => {
            nothing(config.save_workspace_for_project(given.text(0), given.at(1)))
        }
        "config.flushWorkspaceForProject" => {
            nothing(config.flush_workspace_for_project(given.text(0), given.at(1)))
        }
        "config.setColumnCollapsed" => {
            nothing(config.set_column_collapsed(given.text(0), given.text(1), given.flag(2)))
        }
        "config.setOpenBoard" => nothing(config.set_open_board(given.text(0), given.text(1))),
        "config.setProjectFolded" => {
            nothing(config.set_project_folded(given.text(0), given.flag(1)))
        }
        "config.saveCommandTerminalWorkspace" => {
            nothing(config.save_command_terminal_workspace(&given.at(0)))
        }
        "config.flushCommandTerminalWorkspace" => {
            nothing(config.flush_command_terminal_workspace(&given.at(0)))
        }
        "config.saveCommandTerminalPanelPlaces" => {
            nothing(config.save_command_terminal_panel_places(given.at(0)))
        }
        "config.saveCommandTerminalRail" => nothing(config.save_command_terminal_rail(given.at(0))),
        "config.adoptCommandTerminalRail" => {
            nothing(config.set(|state| state.adopt_command_terminal_rail(given.at(0))))
        }
        "config.saveCommandTerminalOpenProject" => {
            nothing(config.save_command_terminal_open_project(given.maybe_text(0)))
        }
        "config.saveMonitorWorkspace" => {
            nothing(config.save_monitor_workspace(&given.at::<SerializedWorkspace>(0)))
        }
        "config.flushMonitorWorkspace" => {
            nothing(config.flush_monitor_workspace(&given.at::<SerializedWorkspace>(0)))
        }
        "config.loadAppVersion" => or_error(config.load_app_version()),
        "config.detectGit" => or_error(config.detect_git(force())),
        "config.loadAgentList" => or_error(config.load_agent_list(force())),
        "config.rememberDiscoveredModel" => {
            nothing(config.remember_discovered_model(given.text(0), given.text(1)))
        }
        "config.rememberModelContextWindow" => {
            nothing(config.remember_model_context_window(given.text(0), given.text(1), given.at(2)))
        }
        "config.rescanModels" => nothing(config.rescan_models()),
        "config.setOnboardingChecklistOpen" => {
            nothing(config.set(|state| state.set_onboarding_checklist_open(given.flag(0))))
        }
        "config.setWalkthroughStep" => {
            nothing(config.set(|state| state.set_walkthrough_step(given.at(0))))
        }
        "config.markOnboardingStepCompleted" => nothing(
            config.set(|state| state.mark_onboarding_step_completed(given.text(0), given.at(1))),
        ),
        "config.setSettingsOpen" => nothing(config.set_settings_open(given.flag(0))),
        "config.leaveSettings" => now(config.leave_settings()),
        "config.setLastSettingsTab" => {
            nothing(config.set(|state| state.set_last_settings_tab(given.text(0))))
        }
        "config.setThemePreview" => {
            nothing(config.set(|state| state.set_theme_preview(given.at(0))))
        }
        "config.setSystemPrefersDark" => {
            nothing(config.set(|state| state.system_prefers_dark = given.flag(0)))
        }
        "config.openProjectSettings" => {
            nothing(config.open_project_settings(given.text(0), given.text(1), given.maybe_text(2)))
        }
        "config.clearProjectSettingsTarget" => {
            nothing(config.set(ConfigState::clear_project_settings_target))
        }
        "config.loadProjectOverrides" => or_error(config.load_project_overrides()),
        "config.updateProjectOverride" => or_error(
            config.update_project_override(OverrideEdit::Patch(given.at(0)), given.maybe_text(1)),
        ),
        "config.addHotkeys" => {
            let added: IndexMap<String, String> = given.at(0);
            let edit = move |current: &ConfigPatch| {
                let held = current.0.get("hotkeyOverrides").cloned();
                let mut hotkeys: IndexMap<String, String> = held.map(read).unwrap_or_default();
                hotkeys.extend(added);
                read(json!({ "hotkeyOverrides": hotkeys }))
            };
            or_error(config.update_project_override(
                OverrideEdit::FromSaved(Box::new(edit)),
                given.maybe_text(1),
            ))
        }
        _ => return None,
    })
}

fn callback(window: &Rc<FakeWindow>, happened: &'static str, about: Value) -> Callback {
    let window = Rc::clone(window);
    Callback::new(move || window.log.borrow_mut().push(json!([happened, about])))
}

/// The parts of a toast a scenario can name, with a callback for each `true`.
fn patch_of(window: &Rc<FakeWindow>, given: &Value) -> ToastPatch {
    let text = |key: &str| given[key].as_str().map(str::to_owned);
    ToastPatch {
        title: text("title"),
        message: text("message"),
        variant: text("variant").map(|variant| match &*variant {
            "info" => ToastVariant::Info,
            "success" => ToastVariant::Success,
            "warning" => ToastVariant::Warning,
            _ => ToastVariant::Error,
        }),
        since: text("since"),
        action: given.get("action").map(|action| ToastAction {
            label: read(action["label"].clone()),
            icon: action.get("icon").map(|_| ToastActionIcon::Retry),
            tip: None,
            on_click: callback(window, "clicked", action["label"].clone()),
        }),
        on_open: given
            .get("onOpen")
            .map(|_| callback(window, "opened", given["title"].clone())),
        reported: given["reported"].as_bool(),
    }
}

fn act_on_toasts(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    let toasts = &stage.toasts;
    Some(match name {
        "toasts.add" => {
            let toast: Value = given.at(0);
            let patch = patch_of(&stage.window, &toast);
            let stay = if toast["persistent"] == true {
                let on_dismiss = toast.get("onDismiss");
                ToastStay::Persistent {
                    action: patch.action,
                    on_dismiss: on_dismiss
                        .map(|_| callback(&stage.window, "dismissed", toast["title"].clone())),
                }
            } else {
                ToastStay::Timed {
                    duration_ms: toast["durationMs"].as_f64().map(Number::new),
                }
            };
            now(toasts.add_toast(NewToast {
                title: patch.title.unwrap(),
                title_tag: toast["titleTag"].as_str().map(str::to_owned),
                message: patch.message.unwrap(),
                variant: patch.variant.unwrap_or(ToastVariant::Info),
                since: patch.since,
                on_open: patch.on_open,
                reported: patch.reported == Some(true),
                stay,
            }))
        }
        "toasts.update" => {
            let patch = patch_of(&stage.window, &given.at(1));
            nothing(toasts.set(|state| state.update_toast(given.text(0), patch)))
        }
        "toasts.click" => {
            let state = toasts.get();
            let toast = state.toasts.iter().find(|toast| toast.id == given.text(0));
            if let Some(toast) = toast {
                let clicked = toast.action.as_ref().map(|action| &action.on_click);
                let ran = [clicked, toast.on_open.as_ref(), toast.on_dismiss.as_ref()];
                ran.into_iter().flatten().for_each(Callback::run);
            }
            nothing(())
        }
        "toasts.dismissToast" => nothing(toasts.set(|state| state.dismiss_toast(given.text(0)))),
        "toasts.holdCountdown" => {
            nothing(toasts.set(|state| state.hold_countdown(given.text(0), given.at(1))))
        }
        "toasts.releaseCountdown" => {
            nothing(toasts.set(|state| state.release_countdown(given.text(0), given.at(1))))
        }
        _ => return None,
    })
}

pub fn toast_rows(now: &ToastsState, before: &ToastsState, _: &str) -> Option<Value> {
    Some(rows_since(&now.toasts, &before.toasts, |toast| &toast.id))
}

fn act_on_accounts(Stage { accounts, .. }: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    Some(match name {
        "accounts.loadAccounts" => later(accounts.load_accounts()),
        "accounts.refreshUsage" => later(accounts.refresh_usage()),
        "accounts.startLogin" => later(accounts.start_login(given.text(0))),
        "accounts.startLoginAgain" => later(accounts.start_login_again(&given.at(0))),
        "accounts.receiveLoginEnded" => nothing(accounts.receive_login_ended(given.at(0))),
        "accounts.closeLogin" => nothing(accounts.close_login()),
        "accounts.reorder" => later(accounts.reorder(given.text(0), given.at(1))),
        "accounts.switchTo" => later(accounts.switch_to(given.text(0))),
        "accounts.remove" => later(accounts.remove(given.text(0))),
        "accounts.checkPlan" => later(accounts.check_plan(given.text(0))),
        "accounts.nameFor" => {
            let cards: Vec<AgentAccountsCard> = given.at(0);
            now(account_name_for(&cards, given.maybe_text(1)))
        }
        "accounts.artifactNameFor" => {
            let cards: Vec<AgentAccountsCard> = given.at(0);
            now(artifact_account_name_for(
                &cards,
                &given.at(1),
                given.text(2),
            ))
        }
        _ => return None,
    })
}

recorded! {
    config "config",
    toasts "toasts",
    accounts "accounts",
    the_open_board_and_a_folded_project_are_kept "newer/board-settings",
}

/// The original shows the value of the wrong kind too, so this cannot be compared with a recording.
#[test]
fn a_value_of_the_wrong_kind_does_not_hold_up_the_others() {
    let window = Rc::new(FakeWindow::new(Value::Null));
    let config = Stage::new(&window, &json!({})).config;
    config.open_project_settings("/work/one", "One", None);
    let saved = json!({ "animationsEnabled": "often", "agent": { "maxConcurrentSessions": 3, "cliPaths": 7 } });
    window.settle_call("config.getProjectOverridesByPath", 0, Ok(saved));
    window.run();

    drop(
        config.update_project_override(OverrideEdit::Patch(read(json!({ "theme": "mint" }))), None),
    );
    window.run();
    window.settle_call(
        "config.setProjectOverridesByPath",
        0,
        Ok(json!({ "persisted": true })),
    );
    window.run();

    let shown = json!(config.get().config);
    let defaults = json!(AppConfig::default());
    assert_eq!(shown["theme"], "mint");
    assert_eq!(shown["agent"]["maxConcurrentSessions"], 3);
    assert_eq!(shown["agent"]["cliPaths"], defaults["agent"]["cliPaths"]);
    assert_eq!(shown["animationsEnabled"], defaults["animationsEnabled"]);
}

/// The original shows a setting once it is saved, so this has no recording.
#[test]
fn a_setting_shows_at_once_and_goes_back_when_it_was_not_saved() {
    let window = Rc::new(FakeWindow::new(Value::Null));
    let config = Stage::new(&window, &json!({})).config;
    let file = |change: Value| {
        let mut file = json!(AppConfig::default());
        let members = change.as_object().unwrap().clone();
        file.as_object_mut().unwrap().extend(members);
        file
    };
    let answer = |change: Value| {
        window.run();
        for name in ["config.get", "config.getGlobal"] {
            window.settle_call(name, 0, Ok(file(change.clone())));
        }
        window.run();
    };
    let shows = |motion: bool, rail: bool| {
        let state = config.get();
        for shown in [&state.config, &state.global_config] {
            assert_eq!(
                (shown.animations_enabled, shown.status_bar_visible),
                (motion, rail)
            );
        }
    };
    let ask = |change: Value| drop(config.update_setting(read(change)));

    shows(true, true);
    ask(json!({ "animationsEnabled": false }));
    ask(json!({ "statusBarVisible": false }));
    shows(false, false);
    window.run();

    // The answer to the first is from before the second was saved.
    window.settle_call("config.set", 0, Ok(json!({ "persisted": true })));
    answer(json!({ "animationsEnabled": false }));
    shows(false, false);

    window.settle_call("config.set", 0, Err("the disk is full".to_owned()));
    answer(json!({ "animationsEnabled": false }));
    shows(false, true);

    ask(json!({ "animationsEnabled": true }));
    shows(true, true);
    window.run();
    window.settle_call("config.set", 0, Ok(json!({ "persisted": false })));
    answer(json!({ "animationsEnabled": false }));
    shows(false, true);
}

/// The same for a setting of a project. Two changes of one setting show the last, whichever was saved.
#[test]
fn a_project_setting_shows_at_once_and_goes_back_when_it_was_not_saved() {
    let window = Rc::new(FakeWindow::new(Value::Null));
    let config = Stage::new(&window, &json!({})).config;
    let write = "config.setProjectOverridesByPath";
    config.open_project_settings("/work/one", "One", None);
    let saved = json!({ "agent": { "maxConcurrentSessions": 3 } });
    window.settle_call("config.getProjectOverridesByPath", 0, Ok(saved.clone()));
    window.run();
    let shows = |theme: Option<&str>| {
        let state = config.get();
        let overrides = json!(state.project_overrides);
        assert_eq!(overrides.get("theme"), theme.map(Value::from).as_ref());
        assert_eq!(overrides["agent"], saved["agent"]);
        let defaults = json!(AppConfig::default());
        let shown = theme.map_or(defaults["theme"].clone(), Value::from);
        assert_eq!(json!(state.config)["theme"], shown);
    };
    let ask = |theme: &str| {
        drop(config.update_project_setting(read(json!({ "theme": theme })), None));
    };

    ask("mint");
    shows(Some("mint"));
    ask("rust");
    shows(Some("rust"));
    window.run();
    window.settle_call(write, 0, Ok(json!({ "persisted": true })));
    window.run();
    shows(Some("rust"));
    window.settle_call(write, 0, Err("the disk is full".to_owned()));
    window.run();
    shows(Some("mint"));

    // The panel closes before the change is written.
    ask("sky");
    config.set_settings_open(false);
    window.run();
    window.settle_call(write, 0, Ok(json!({ "persisted": true })));
    window.run();
    let log = window.log.borrow();
    let written = log.iter().rfind(|entry| entry.to_string().contains(write));
    assert!(written.unwrap().to_string().contains(r#""theme":"sky""#));
    assert_eq!(config.get().project_overrides, None);
}

/// Two changes that are made before the first is written. Each is written over what was saved when it was asked for. So
/// the second takes along none that failed, and once the panel closed none that was saved. The original loses that too.
#[test]
fn a_project_setting_is_written_without_one_that_was_on_its_way() {
    let write = "config.setProjectOverridesByPath";
    for (first, closes) in [(Err("the disk is full".to_owned()), false), (Ok(()), true)] {
        let window = Rc::new(FakeWindow::new(Value::Null));
        let config = Stage::new(&window, &json!({})).config;
        config.open_project_settings("/work/one", "One", None);
        window.settle_call("config.getProjectOverridesByPath", 0, Ok(Value::Null));
        window.run();
        for change in [
            json!({ "theme": "mint" }),
            json!({ "statusBarVisible": false }),
        ] {
            drop(config.update_project_setting(read(change), None));
        }
        if closes {
            config.set_settings_open(false);
        }
        window.run();
        window.settle_call(write, 0, first.map(|()| json!({ "persisted": true })));
        window.run();
        let log = window.log.borrow();
        let written = log.iter().rfind(|entry| entry.to_string().contains(write));
        let written = written.unwrap().to_string();
        assert!(
            written.contains(r#"{"statusBarVisible":false}"#),
            "{written}"
        );
    }
}

/// Settings that are read while a project's change is on its way do not take it off the screen. After one that was not
/// saved they are read again, because the project's shared file sets some that the page cannot put together.
#[test]
fn settings_that_are_read_keep_a_project_setting_on_its_way() {
    let window = Rc::new(FakeWindow::new(Value::Null));
    let config = Stage::new(&window, &json!({})).config;
    config.open_project_settings("/work/one", "One", None);
    window.settle_call("config.getProjectOverridesByPath", 0, Ok(json!({})));
    window.run();
    let answer = || {
        let global = json!(AppConfig::default());
        let mut in_project = global.clone();
        in_project["git"]["stopScript"] = "npm stop".into();
        window.settle_call("config.get", 0, Ok(in_project));
        window.settle_call("config.getGlobal", 0, Ok(global));
        window.run();
    };
    let theme = || json!(config.get().config)["theme"].clone();
    let before = theme();

    drop(config.update_project_setting(read(json!({ "theme": "mint" })), None));
    drop(config.load_config());
    window.run();
    answer();
    assert_eq!(theme(), "mint");

    let failed = Err("the disk is full".to_owned());
    window.settle_call("config.setProjectOverridesByPath", 0, failed);
    window.run();
    assert_eq!(theme(), before);
    answer();
    assert_eq!(theme(), before);
    assert_eq!(json!(config.get().config)["git"]["stopScript"], "npm stop");
}

impl FakeWindow {
    fn note(&self, entry: Value) {
        self.log.borrow_mut().push(entry);
    }
}

impl ConfigWindow for FakeWindow {
    fn config(&self) -> Answer<AppConfig> {
        self.call("config.get", Vec::new())
    }

    fn global_config(&self) -> Answer<AppConfig> {
        self.call("config.getGlobal", Vec::new())
    }

    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.call("config.set", vec![json!(patch)])
    }

    fn set_config_now(&self, patch: &ConfigPatch) {
        drop(self.call::<()>("config.setSync", vec![json!(patch)]));
    }

    fn project_overrides(&self, project_path: &str) -> Answer<Option<ConfigPatch>> {
        self.call(
            "config.getProjectOverridesByPath",
            vec![json!(project_path)],
        )
    }

    fn set_project_overrides(
        &self,
        project_path: &str,
        overrides: &ConfigPatch,
    ) -> Answer<ConfigSetResult> {
        self.call(
            "config.setProjectOverridesByPath",
            vec![json!(project_path), json!(overrides)],
        )
    }

    fn save_design_guide(&self, edit: &DesignGuideEdit) -> Answer<ConfigSetResult> {
        self.call("localArtifacts.saveDesignGuide", vec![json!(edit)])
    }

    fn app_version(&self) -> Answer<String> {
        self.call("app.getVersion", Vec::new())
    }

    fn detect_git(&self, force_refresh: Option<bool>) -> Answer<GitDetectResult> {
        self.call("git.detect", vec![json!(force_refresh)])
    }

    fn agents(&self, force_refresh: Option<bool>) -> Answer<Vec<AgentDetectionInfo>> {
        self.call("agents.list", vec![json!(force_refresh)])
    }

    fn leave_settings_field(&self) {
        self.note(json!(["blur"]));
    }

    fn remember_theme(&self, theme: &OrUnknown<ThemeMode>) {
        self.note(json!(["remember", "kng-resolved-theme", theme]));
    }

    fn paint_theme(&self, theme: &OrUnknown<ThemeMode>) {
        // The original puts no class on for the dark theme, and a class is what the recording has.
        let class = (*theme != ThemeMode::Dark).then(|| json!(theme));
        if let Some(before) = self.painted.replace(class.clone()) {
            self.note(json!(["unpaint", before]));
        }
        if let Some(class) = class {
            self.note(json!(["paint", class]));
        }
    }

    fn turn_motion(&self, on: bool) {
        self.note(json!(["motion", on]));
    }
}

impl IdWindow for FakeWindow {
    fn new_id(&self) -> String {
        self.next_id.set(self.next_id.get() + 1);
        format!("id-{}", self.next_id.get())
    }
}

impl AccountsWindow for FakeWindow {
    fn accounts(&self) -> Answer<AgentAccountsList> {
        self.call("accounts.list", Vec::new())
    }

    fn refresh_account_usage(&self) -> Answer<()> {
        self.call("accounts.refreshUsage", Vec::new())
    }

    fn start_account_login(
        &self,
        request: &AgentAccountLoginRequest,
    ) -> Answer<AgentAccountLoginStart> {
        self.call("accounts.startLogin", vec![plain(json!(request))])
    }

    fn cancel_account_login(&self, login_id: &str) -> Answer<()> {
        self.call("accounts.cancelLogin", vec![json!(login_id)])
    }

    fn reorder_accounts(&self, agent: &str, ordered_ids: &[String]) -> Answer<()> {
        self.call("accounts.reorder", vec![json!(agent), json!(ordered_ids)])
    }

    fn switch_account(&self, account_id: &str) -> Answer<AgentAccountSwitchResult> {
        self.call("accounts.switchTo", vec![json!(account_id)])
    }

    fn remove_account(&self, account_id: &str) -> Answer<()> {
        self.call("accounts.remove", vec![json!(account_id)])
    }

    fn check_account_plan(&self, account_id: &str) -> Answer<AgentAccountPlanCheckResult> {
        self.call("accounts.checkPlan", vec![json!(account_id)])
    }

    /// The words of `account-toasts.ts` for the two results in the scenarios. Another crate has the rest.
    fn account_switch_toast(&self, result: &AgentAccountSwitchResult) -> Toast {
        let (title, message) = if result.ok {
            let failed = result.failed;
            (
                "Couldn't move every session",
                format!("{failed} running sessions could not move."),
            )
        } else {
            (
                "Couldn't switch account",
                "That account can't take a session now.".to_owned(),
            )
        };
        Toast::new(ToastVariant::Error, title.to_owned(), message)
    }

    fn plan_still_refused_toast(&self, result: &AgentAccountPlanCheckResult) -> Toast {
        let (agent, account) = (result.agent.as_deref(), result.account_name.as_deref());
        let agent = if agent == Some("claude") {
            "Claude Code"
        } else {
            "?"
        };
        Toast::new(
            ToastVariant::Warning,
            "Still no subscription".to_owned(),
            format!("{agent} still refuses {}.", account.unwrap_or(agent)),
        )
    }
}
