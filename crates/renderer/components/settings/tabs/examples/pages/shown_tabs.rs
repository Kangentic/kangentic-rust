//! The tabs of the settings with all they ask for around them, and what the stores hold when they are drawn.
//! `../../fixtures/record/state.ts` fills the original the same way. The tests use this too.
#![allow(dead_code, reason = "each test and the pages use a part of it")]

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_core_link::{Failure, Request};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::keybindings::registry::effective_combo;
use kangentic_shared_domain::js;
use kangentic_shared_types::*;
use kangentic_ui_artifacts::app::{ArtifactsApp, ArtifactsParts, use_artifacts_app_provider};
use kangentic_ui_common::outside::{
    DescriptionMentions, DescriptionMentionsOptions, KeybindingOptions, LinkOpener, Outside,
    SplicedText, SuggestionMenuOptions, SuggestionMenuState, TemplateSegment,
    TemplateVariableTrigger, use_outside_provider,
};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_dialogs::app::DialogPieces;
use kangentic_ui_dialogs::icon_picker_dialog::IconPickerDialog;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefs;
use kangentic_ui_hooks::git::use_branch_settings::BranchSettingsPage;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::knowledge_graph_support::Computer;
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::drag::provide_drag_help;
use kangentic_ui_kit::icon::{CALENDAR, CLOCK};
use kangentic_ui_kit::link::{
    Answer as CoreAnswer, Core, CoreLink, Following, RawUpdate, use_core_provider,
};
use kangentic_ui_settings_panel::app::{
    OpenParts, StatsAccountsApp, StatsAccountsParts, use_stats_accounts_app_provider,
};
use kangentic_ui_settings_panel::settings::app_settings_panel::{
    SettingsContent, SettingsTabContext,
};
use kangentic_ui_settings_panel::settings::settings_registry::registry_of;
use kangentic_ui_settings_panel::settings::settings_search::{
    SettingsSearchProvider, compute_search_results,
};
use kangentic_ui_settings_panel::settings::settings_tabs::SettingsTab;
use kangentic_ui_settings_tabs::app::{
    OpenTabParts, ProjectRelocation, SettingsTabsApp, SettingsTabsParts,
    use_settings_tabs_app_provider,
};
use kangentic_ui_settings_tabs::tabs::settings_tab;
use kangentic_ui_settings_tabs::terminal_tab::TerminalColorKey;
use kangentic_ui_stores::accounts::Accounts;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::mobile::Mobile;
use kangentic_ui_stores::projects::{Projects, ProjectsState};
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::usage_dashboard::UsageDashboard;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Shared, Store};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::board::Board;
use kangentic_ui_utils_board::format::format_session::format_duration;
use kangentic_ui_utils_board::git_branches::GitBranches;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant as ShownVariant};
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;
use kangentic_ui_utils_text::look::progress_color::progress_color;
use kangentic_ui_utils_text::projects::project_probe::ProjectProbes;
use kangentic_ui_utils_text::rate_limit_window::window_elapsed_percentage;
use kangentic_window_api::messages::{
    Call, Push, accounts, agents, analytics, board_config, browser, config, dialog, dictation,
    gpu_health, keybindings, knowledge_graph, language, mcp_server, mobile, notifications, shell,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::artifacts::FakeApp;
use super::board_desk::{Help, use_prompt_files};
use super::desk::{Answers, Desk, MainProcess, merged};
use super::dialogs::{FakePieces, StillPage};
use super::keyboard::FocusWay;
use super::outside::Example;

macro_rules! methods {
    ($($message:ty),* $(,)?) => {
        /// The messages the tabs send, with their methods in `window.electronAPI`.
        const METHODS: &[(&str, &str)] = &[$((<$message as Request>::NAME, <$message as Call>::METHOD)),*];
    };
}

methods![
    accounts::AddKeyFile,
    agents::List,
    agents::ProbeExecutionServer,
    analytics::GetClientId,
    board_config::SetDefaultBaseBranch,
    board_config::SetShortcuts,
    board_config::SetStopScript,
    browser::ClearStorage,
    config::Get,
    dialog::SelectFile,
    dictation::GetInfo,
    gpu_health::SetAccelerationAndRestart,
    keybindings::ProbeGlobal,
    knowledge_graph::GetStatus,
    knowledge_graph::RebuildIndex,
    knowledge_graph::RebuildPlan,
    language::GetInfo,
    language::SetLanguageAndRestart,
    mcp_server::CheckConnection,
    mobile::CancelPairing,
    mobile::TestRelay,
    notifications::PickSound,
    shell::OpenExternal,
    shell::ShowItemInFolder,
];

/// The pushes the tabs hear, by their methods in `window.electronAPI`.
const PUSHES: &[(&str, &str)] = &[
    (mobile::OnPairingSas::CHANNEL, mobile::OnPairingSas::METHOD),
    (
        mobile::OnPairingConfirmed::CHANNEL,
        mobile::OnPairingConfirmed::METHOD,
    ),
    (
        mobile::OnPairingEnded::CHANNEL,
        mobile::OnPairingEnded::METHOD,
    ),
    (
        mobile::OnStateChanged::CHANNEL,
        mobile::OnStateChanged::METHOD,
    ),
];

/// The core, over the same main process as the stores.
struct DeskCore(Rc<MainProcess>);

impl CoreLink for DeskCore {
    fn request(&self, name: &'static str, params: Value) -> CoreAnswer {
        let method = METHODS.iter().find(|(channel, _)| *channel == name);
        let method = method.map_or(name, |(_, method)| *method);
        let given = match params {
            Value::Object(fields) => fields.into_iter().map(|(_, value)| value).collect(),
            other => other,
        };
        let answer = self.0.ask(method, given);
        // A walk gives the settings only the part a tab reads. The main process sends them whole.
        let settings = (method == "config.get").then(|| self.0.global.borrow().clone());
        Box::pin(async move {
            let answer = answer
                .await
                .map_err(|error| Failure::new("Error", error.message))?;
            Ok(match (settings, answer) {
                (Some(settings), Value::Object(own)) => json!(merged(&settings, &own)),
                (_, answer) => answer,
            })
        })
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

/// What other crates have, as the original draws it or as `../original/main.tsx` stands in for it.
struct Elsewhere {
    main: Rc<MainProcess>,
    now: Rc<dyn Fn() -> i64>,
    /// The first drawing has the prompts already.
    has_prompts: bool,
}

impl OpenParts for Elsewhere {
    fn settings_tab(&self, tab: SettingsTab, settings: SettingsTabContext) -> Element {
        settings_tab(tab, settings)
    }

    fn icon_picker(
        &self,
        selected_icon: String,
        onselect: Callback<Option<String>>,
        onclose: Callback<()>,
    ) -> Element {
        rsx! {
            IconPickerDialog { selected_icon, hide_none: true, onselect, onclose }
        }
    }

    fn rate_limit_icon(&self, kind: RateLimitWindowIconKind) -> Option<IconData> {
        Some(match kind {
            RateLimitWindowIconKind::Session => CLOCK,
            RateLimitWindowIconKind::Period => CALENDAR,
        })
    }

    fn rate_limit_track(
        &self,
        limit_window: Option<&RateLimitWindow>,
        now: f64,
        class: &str,
    ) -> Element {
        let used = limit_window.map_or(0.0, |window| js::round(window.used_percentage.get()));
        let marker = limit_window.and_then(|window| {
            let duration = window.window_duration_seconds?.get();
            window_elapsed_percentage(window.resets_at.get(), duration, now)
        });
        rsx! {
            span { class: "relative h-1.5 bg-surface-hover rounded-full {class}", "data-meter-track": "",
                span {
                    class: "block h-full rounded-full transition-[width,background-color] duration-300",
                    width: "{used.min(100.0)}%",
                    min_width: (used > 0.0).then_some("2px"),
                    background_color: progress_color(used),
                }
                if let Some(marker) = marker {
                    span {
                        "data-testid": "rate-limit-time-marker",
                        aria_hidden: "true",
                        class: "absolute inset-y-0 w-px -translate-x-1/2 bg-fg/70",
                        left: "{marker}%",
                        span {
                            aria_hidden: "true",
                            class: "absolute -top-1 left-1/2 -translate-x-1/2 w-1.5 h-1 bg-fg/70",
                            clip_path: "polygon(50% 100%, 0 0, 100% 0)",
                        }
                    }
                }
            }
        }
    }

    /// As it is between an hour and a day. The states have no other.
    fn format_reset_moment(&self, epoch_seconds: f64, now: f64) -> String {
        format_duration((epoch_seconds.mul_add(1000.0, -now) / 60_000.0).floor() * 60_000.0)
    }

    fn format_reset_time(&self, epoch_seconds: f64) -> String {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a time in milliseconds is below 2^53"
        )]
        let now = (self.now)() as f64;
        let left = format_duration(epoch_seconds.mul_add(1000.0, -now));
        format!("Resets in {left}")
    }
}

impl OpenTabParts for Elsewhere {
    fn use_project_board_prompt_files(&self, _: &str) -> Option<Shared<BoardPromptFiles>> {
        use_prompt_files(&self.main, self.has_prompts)
    }

    fn use_project_relocation(&self, onrelocated: Callback<Shared<Project>>) -> ProjectRelocation {
        let main = self.main.clone();
        main.relocated.replace(Some(onrelocated));
        ProjectRelocation {
            request_move: use_callback(move |project: Shared<Project>| {
                main.tell("move", json!([project.id]));
            }),
            dialog: VNode::empty(),
        }
    }

    fn terminal_default_color(&self, key: TerminalColorKey) -> &'static str {
        match key {
            TerminalColorKey::Background => "#0c0c0c",
            TerminalColorKey::Foreground | TerminalColorKey::Cursor => "#e4e4e7",
        }
    }

    fn to_live_scope(&self, saved: &OrUnknown<GitDiffScope>) -> GitDiffScope {
        if *saved == GitDiffScope::Branch {
            GitDiffScope::Branch
        } else {
            GitDiffScope::Working
        }
    }
}

/// What a state says about one thing, or nothing when it leaves it as it is.
fn said<T: DeserializeOwned>(state: &Value, name: &str) -> Option<T> {
    let value = state.get(name)?.clone();
    match serde_json::from_value(value) {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::error!(%error, name, "a state could not be read");
            None
        }
    }
}

/// An app with the tabs of the settings in it.
#[derive(Clone)]
pub struct ShownTabs {
    pub main: Rc<MainProcess>,
    pub app: StatsAccountsApp,
    pub tabs: SettingsTabsApp,
    artifacts: ArtifactsApp,
    branches: BranchSettingsPage,
    outside: Rc<Around>,
    _appearance: Rc<Subscription>,
}

impl ShownTabs {
    /// Call it inside a component.
    pub fn new(state: &Value, answers: Answers, now: Rc<dyn Fn() -> i64>) -> Self {
        let main = Rc::new(MainProcess::default());
        main.answers.replace(answers);
        let projects = Store::<ProjectsState>::default();
        let desk = Rc::new(Desk::new(main.clone(), projects.clone(), now.clone()));
        let configs = Configs::new(Store::default(), desk.clone());
        let toasts = Toasts::new(Store::default(), desk.clone(), configs.clone());
        desk.toasts.replace(Some(toasts.clone()));
        let still = Rc::new(StillPage);
        let branches = BranchSettingsPage {
            window: desk.clone(),
            branches: Rc::new(GitBranches::new(desk.clone(), still.clone(), desk.clone())),
            probes: ProjectProbes::new(desk.clone(), still, desk.clone()),
            base_refs: BaseRefs::new(desk.clone()),
        };
        let open = Rc::new(Elsewhere {
            main: main.clone(),
            now,
            has_prompts: said(state, "promptsRead").unwrap_or_default(),
        });
        let sessions = Store::default();
        let board = Board::new(Store::default(), sessions.clone(), desk.clone());
        let app = StatsAccountsApp::new(StatsAccountsParts {
            dashboard: UsageDashboard::new(Store::default(), desk.clone(), configs.clone()),
            projects: Projects::new(projects, desk.clone(), configs.clone()),
            sessions,
            accounts: Accounts::new(Store::default(), desk.clone()),
            toasts,
            configs,
            window: desk.clone(),
            open: open.clone(),
        });
        app.configs.set(|configs| configs.settings_open = true);
        let tabs = SettingsTabsApp::new(SettingsTabsParts {
            computer: Computer {
                platform: said(state, "platform").unwrap_or_else(|| "win32".to_owned()),
                arch: said(state, "arch").unwrap_or_else(|| "x64".to_owned()),
            },
            preview_event_sound: {
                let main = main.clone();
                Rc::new(move |event, sound| match sound {
                    // The player asks for the user's own file, and plays the app's.
                    NotificationSound::Custom => {
                        drop(main.ask("notifications.readSound", json!([event])));
                    }
                    sound => main.tell("play", json!([sound])),
                })
            },
            dictation: Store::default(),
            mobile: Mobile::new(Store::default(), desk.clone()),
            ssh: SshHosts::new(Store::default(), desk.clone(), app.projects.clone()),
            pushes: main.clone(),
            is_dev: said(state, "isDev").unwrap_or_default(),
            is_ephemeral_preview: said(state, "isEphemeralPreview").unwrap_or_default(),
            board,
            ids: desk,
            open,
        });
        let outside = Rc::new(Around {
            example: Example::default(),
            app: app.clone(),
            main: main.clone(),
        });
        // The language tab needs three of its parts. The rest is a window with nothing in it.
        let around = FakeApp::new(Box::new(|_| {})).app;
        let artifacts = ArtifactsApp::new(ArtifactsParts {
            core: Core::new(DeskCore(main.clone())),
            configs: app.configs.clone(),
            toasts: app.toasts.clone(),
            ids: tabs.ids.clone(),
            projects: around.projects.clone(),
            sessions: around.sessions.clone(),
            board: around.board.clone(),
            replica: around.replica.clone(),
            session_window: around.session_window.clone(),
            local_artifacts: around.local_artifacts.clone(),
            accounts: around.accounts.clone(),
            storage: around.storage.clone(),
            pop_out: around.pop_out.clone(),
            typing_page: around.typing_page.clone(),
            terminal_typing: around.terminal_typing.clone(),
            last_terminal: around.last_terminal.clone(),
            navigation_targets: around.navigation_targets.clone(),
            elsewhere: around.elsewhere.clone(),
        });
        let shown = Self {
            artifacts,
            _appearance: Rc::new(app.configs.follow_appearance()),
            main,
            app,
            tabs,
            branches,
            outside,
        };
        shown.fill(state);
        shown
    }

    /// Puts what a state says the stores hold in them, and leaves the rest as it is.
    pub fn fill(&self, state: &Value) {
        let app = &self.app;
        if let Some(rows) = said::<Vec<Project>>(state, "projects") {
            app.projects.set(|projects| {
                projects.projects = Shared::new(rows.into_iter().map(Shared::from).collect());
                projects.hydrated = true;
            });
        }
        if let Some(id) = said::<Option<String>>(state, "openProject") {
            app.projects.set(|projects| {
                let mut rows = projects.projects.iter();
                projects.current_project = rows
                    .find(|project| Some(&project.id) == id.as_ref())
                    .cloned();
            });
        }
        if let Some(change) = state.get("global").and_then(Value::as_object) {
            let next = merged(&*app.configs.get().global_config, change);
            self.main.global.replace(next.clone());
            app.configs
                .set(|configs| configs.global_config = next.into());
        }
        if let Some(rows) = said::<Vec<Value>>(state, "shortcuts") {
            self.main.keep_shortcuts(&rows);
            if let Some(shortcuts) =
                said::<Vec<BoardConfigGetShortcutsResultItem>>(state, "shortcuts")
            {
                self.tabs
                    .board
                    .set(|board| board.shortcuts = shortcuts.into());
            }
        }
        if let Some(prompts) = said::<BoardPromptFiles>(state, "prompts") {
            self.main.files.borrow_mut().prompts = prompts;
            self.main.push_prompts();
        }
        if let Some(prefers) = said::<bool>(state, "systemPrefersDark") {
            app.configs
                .set(|configs| configs.system_prefers_dark = prefers);
        }
        if let Some(path) = said::<Option<String>>(state, "settingsPath") {
            app.configs
                .set(|configs| configs.project_settings_path = path);
        }
        if let Some(own) = said::<Option<ConfigPatch>>(state, "overrides") {
            let path = app.configs.get().project_settings_path.clone();
            if let Some((path, own)) = path.zip(own.clone()) {
                self.main.overrides.borrow_mut().insert(path, own);
            }
            app.configs
                .set(|configs| configs.project_overrides = own.map(Shared::from));
        }
        app.configs.set(|configs| {
            let global = &configs.global_config;
            configs.config = match &configs.project_overrides {
                Some(own) => merged(&**global, &own.0).into(),
                None => global.clone(),
            };
        });
        if let Some(accounts) = state.get("accounts") {
            app.accounts.set(|shown| {
                shown.cards = said::<Vec<AgentAccountsCard>>(accounts, "cards")
                    .unwrap_or_default()
                    .into();
                shown.loaded = said(accounts, "loaded").unwrap_or_default();
                shown.checked = said(accounts, "checked").unwrap_or_default();
                shown.usage_reads = said(accounts, "usageReads").unwrap_or_default();
                let checking = said::<Vec<String>>(accounts, "checkingAccountIds");
                shown.checking_account_ids = checking.unwrap_or_default().into();
            });
        }
        if let Some(progress) = said::<Option<DictationModelProgress>>(state, "modelProgress") {
            let progress = progress.map(Shared::from);
            self.tabs
                .dictation
                .set(|shown| shown.model_progress = progress);
        }
        if let Some(phones) = state.get("phones") {
            self.tabs.mobile.set(|shown| {
                if let Some(status) = said::<Option<MobileBridgeStatus>>(phones, "status") {
                    shown.status = status.map(Shared::from);
                }
                if let Some(devices) = said::<Vec<MobilePairedDevice>>(phones, "devices") {
                    shown.devices = devices.into();
                }
                if let Some(loading) = said(phones, "loading") {
                    shown.loading = loading;
                }
                if let Some(sas) = said::<Option<MobilePairingSasPayload>>(phones, "pairingSas") {
                    shown.pairing_sas = sas.map(Shared::from);
                }
                if let Some(confirmed) =
                    said::<Option<MobilePairingConfirmedPayload>>(phones, "pairingConfirmed")
                {
                    shown.pairing_confirmed = confirmed.map(Shared::from);
                }
                if let Some(reason) = said(phones, "pairingEndedReason") {
                    shown.pairing_ended_reason = reason;
                }
            });
        }
        if let Some(ssh) = state.get("ssh") {
            self.tabs.ssh.set(|shown| {
                if let Some(hosts) = said::<Vec<SshHostStatus>>(ssh, "hosts") {
                    shown.hosts = hosts.into();
                }
                if let Some(loaded) = said(ssh, "hostsLoaded") {
                    shown.hosts_loaded = loaded;
                }
                if let Some(error) = said(ssh, "hostsError") {
                    shown.hosts_error = error;
                }
                if let Some(client) = said::<Option<SshClientStatus>>(ssh, "client") {
                    shown.client = client.map(Shared::from);
                }
            });
        }
        if let Some(pushes) = said::<Vec<(String, Value)>>(state, "push") {
            for (method, told) in pushes {
                match PUSHES.iter().find(|(_, own)| *own == method) {
                    Some((channel, _)) => self.main.push(channel, &json!({ "payload": told })),
                    None => tracing::error!(method, "there is no such push"),
                }
            }
        }
        if let Some(agents) = said::<Vec<AgentDetectionInfo>>(state, "agents") {
            app.configs.set(|configs| {
                configs.agent_list = agents.into();
                configs.agent_list_loaded = true;
            });
        }
    }

    /// Gives a page all it asks for.
    pub fn provide(&self) {
        use_context_provider(|| self.main.clone());
        use_outside_provider(|| self.outside.clone());
        provide_drag_help(use_hook(|| Rc::new(Help(FocusWay::follow()))));
        use_core_provider(|| Core::new(DeskCore(self.main.clone())));
        use_context_provider(|| self.branches.clone());
        use_context_provider(|| self.branches.base_refs.clone());
        use_context_provider(|| DialogPieces(Rc::new(FakePieces)));
        use_stats_accounts_app_provider(|| self.app.clone());
        use_settings_tabs_app_provider(|| self.tabs.clone());
        use_artifacts_app_provider(|| self.artifacts.clone());
    }

    /// What was asked since the last call, and the toasts that show.
    pub fn heard(&self) -> Value {
        let toasts = self.app.toasts.get();
        let toasts = toasts.toasts.iter();
        let toasts: Vec<Value> = toasts
            .map(|toast| json!([toast.variant, toast.title, toast.message]))
            .collect();
        json!({ "asked": self.main.heard(), "toasts": toasts })
    }
}

/// One tab, as the settings panel draws it. With a `search` it is the only tab that has something to find.
#[component]
pub fn OneTab(tab: String, state: Value, #[props(default)] search: String) -> Element {
    let shells = use_hook(|| Rc::new(said::<Vec<_>>(&state, "shells").unwrap_or_default()));
    let fonts = use_hook(|| Rc::new(said::<Vec<String>>(&state, "fonts").unwrap_or_default()));
    let main = use_context::<Rc<MainProcess>>();
    let navigate_to_tab = use_callback(move |tab: SettingsTab| {
        main.tell("navigate", json!([tab.as_str()]));
    });
    let Some(active_tab) = SettingsTab::from_id(&tab) else {
        return rsx! { "There is no such tab" };
    };
    let found = compute_search_results(&search, registry_of(false));
    rsx! {
        SettingsSearchProvider { query: search.clone(), matching_ids: found.matching_ids,
            SettingsContent {
                active_tab,
                is_searching: !search.is_empty(),
                search_query: search,
                matching_tabs: vec![active_tab],
                navigate_to_tab,
                shells,
                fonts,
            }
        }
    }
}

/// What is around the tabs: that of `ui-common`'s own pages, with what the stores hold.
struct Around {
    example: Example,
    app: StatsAccountsApp,
    main: Rc<MainProcess>,
}

impl Outside for Around {
    fn effective_combo(&self, action_id: &str) -> String {
        let configs = self.app.configs.get();
        effective_combo(action_id, Some(&configs.global_config.hotkey_overrides)).to_owned()
    }

    fn overlay_gate(&self) -> OverlayGate {
        self.example.overlay_gate()
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        self.example.use_keybinding(action_id, options, handle);
    }

    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        self.example.icon_catalog()
    }

    fn use_spinner_wait(&self) -> bool {
        self.example.use_spinner_wait()
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        self.example.place_popover(trigger, popover, options)
    }

    fn use_suggestion_menu(&self, options: SuggestionMenuOptions) -> SuggestionMenuState {
        self.example.use_suggestion_menu(options)
    }

    fn use_description_mentions(&self, options: DescriptionMentionsOptions) -> DescriptionMentions {
        self.example.use_description_mentions(options)
    }

    fn use_link_opener(&self, task_id: Option<&str>) -> LinkOpener {
        self.example.use_link_opener(task_id)
    }

    fn template_variable_trigger(
        &self,
        value: &str,
        start: usize,
        end: usize,
    ) -> Option<TemplateVariableTrigger> {
        self.example.template_variable_trigger(value, start, end)
    }

    fn splice_at_range(
        &self,
        value: &str,
        start: usize,
        end: usize,
        inserted: &str,
    ) -> SplicedText {
        self.example.splice_at_range(value, start, end, inserted)
    }

    fn split_template_segments(&self, value: &str) -> Vec<TemplateSegment> {
        self.example.split_template_segments(value)
    }

    fn input_class(&self) -> &'static str {
        self.example.input_class()
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.app.configs.get().agent_list.to_vec()
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.app.configs.get().global_config.automation.clone()
    }

    fn current_project_id(&self) -> Option<String> {
        self.app.projects.get().current_id().map(str::to_owned)
    }

    fn describe_ipc_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
    ) {
        self.main.report(area, operation, error);
    }

    fn add_toast(&self, toast: TimedToastInput) {
        // Two crates have these kinds, each its own.
        let variant = match toast.variant {
            ShownVariant::Info => ToastVariant::Info,
            ShownVariant::Warning => ToastVariant::Warning,
            ShownVariant::Error => ToastVariant::Error,
        };
        let message = toast.message.unwrap_or_default();
        self.app
            .toasts
            .add_toast(NewToast::timed(variant, toast.title, message));
    }

    fn info_tip(&self, label: &str, text: &str) -> Element {
        self.example.info_tip(label, text)
    }
}
