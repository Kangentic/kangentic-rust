//! What the settings say when a change is not saved: the cases of `tests/ui/settings-write-failure-toast.spec.ts`, and
//! what opening the two pages reports, of `tests/ui/feature-usage-telemetry.spec.ts`. Then what opening the settings
//! asks for, of `settings-panel-agent-gate.spec.ts`, and whose settings they are, of `settings-project-target.spec.ts`.
//! Last, an edit that is still in its field when the settings close, of `setting-text-input-commit.spec.ts`. The texts
//! are those the specs expect.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use dioxus::core::{ElementId, Mutation, Mutations, NoOpMutations};
use dioxus::prelude::*;
use dioxus_html::{
    PlatformEventData, SerializedFocusData, SerializedFormData, SerializedHtmlEventConverter,
    SerializedMouseData, set_event_converter,
};
use kangentic_shared_types::{
    AgentDetectionInfo, BoardPromptChange, ConfigPatch, DesignGuideEdit, Number, Project,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_settings_panel::app::{
    OpenParts, StatsAccountsApp, use_stats_accounts_app_provider,
};
use kangentic_ui_settings_panel::settings::app_settings_panel::SettingsTabContext;
use kangentic_ui_settings_panel::settings::lazy_settings_panel::SettingsPanel;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_tabs::SettingsTab;
use kangentic_ui_settings_panel::settings::shared::SettingTextInput;
use serde_json::{Value, json};

use super::quiet_window::{Answers, Talk, quiet_app_with};

const PROJECT: &str = "/work/sample";
const COOLDOWN_MS: i64 = 60_000;

fn patch_of(change: Value) -> ConfigPatch {
    serde_json::from_value(change).expect("a change is an object")
}

/// What the tab on screen can do, for a test to call.
#[derive(Clone, Copy)]
struct Saves(Callback<(SettingScope, Value)>);

/// A tab that saves what a test tells it to, and what is typed in its field.
#[derive(Clone, Default)]
struct SavingTab {
    saves: Rc<RefCell<Option<Saves>>>,
    /// What the panel gives every tab.
    given: Rc<RefCell<Option<SettingsTabContext>>>,
    /// Whether the field is a setting of the app, not of the project.
    is_global: Rc<Cell<bool>>,
}

impl OpenParts for SavingTab {
    fn icon_picker(&self, _: String, _: Callback<Option<String>>, _: Callback<()>) -> Element {
        VNode::empty()
    }

    fn settings_tab(&self, _: SettingsTab, given: SettingsTabContext) -> Element {
        self.given.replace(Some(given));
        let global = use_scoped_update(SettingScope::Global);
        let project = use_scoped_update(SettingScope::Project);
        let save = use_callback(move |(scope, change): (SettingScope, Value)| {
            let patch = patch_of(change);
            match scope {
                SettingScope::Global => global.save(patch),
                SettingScope::Project => project.save(patch),
            }
        });
        self.saves.replace(Some(Saves(save)));
        let is_global = Rc::clone(&self.is_global);
        rsx! {
            SettingTextInput {
                value: "",
                oncommit: move |text: String| {
                    let scope = if is_global.get() { global } else { project };
                    scope.save(patch_of(json!({ "git": { "initScript": text } })));
                },
            }
        }
    }
}

/// The settings panel on its own, with a disk that answers what a test says.
pub(super) struct Panel {
    page: VirtualDom,
    app: Rc<RefCell<Option<StatsAccountsApp>>>,
    tab: SavingTab,
    talk: Rc<Talk>,
    clock: Rc<Cell<i64>>,
    /// The search of the panel, and the field of the tab.
    search: ElementId,
    field: ElementId,
}

type Shown = Rc<RefCell<Option<StatsAccountsApp>>>;

/// The elements that began to listen for an event of this name, in the order they were drawn.
fn listeners(drawn: &Mutations, event: &str) -> Vec<ElementId> {
    let listeners = drawn.edits.iter().filter_map(|edit| match edit {
        Mutation::NewEventListener { name, id } if name == event => Some(*id),
        _ => None,
    });
    listeners.collect()
}

#[derive(Clone, Props)]
struct RootProps {
    make: Rc<dyn Fn() -> StatsAccountsApp>,
    shown: Shown,
}

impl PartialEq for RootProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Root(RootProps { make, shown }: RootProps) -> Element {
    let app = use_stats_accounts_app_provider(|| make());
    // As `AppLayout` draws it.
    let is_open = use_store(app.configs.store(), |state| state.settings_open);
    shown.replace(Some(app));
    rsx! {
        if is_open {
            SettingsPanel {}
        }
    }
}

impl Panel {
    fn open(disk: &Value) -> Self {
        Self::open_after(disk, |app| {
            app.configs
                .set(|state| state.project_settings_path = Some(PROJECT.to_owned()));
        })
    }

    /// Opens the settings of an app that something happened to before.
    pub(super) fn open_after(disk: &Value, before: fn(&StatsAccountsApp)) -> Self {
        let (tab, talk) = (SavingTab::default(), Rc::new(Talk::default()));
        let clock = Rc::new(Cell::new(1_000_000));
        let shown = Shown::default();
        let answer = |name: &str| {
            let given = serde_json::from_value(disk.clone()).expect("an answer");
            talk.says.borrow_mut().insert(name.to_owned(), given);
        };
        answer("config.set");
        answer("config.setProjectOverridesByPath");
        answer("localArtifacts.saveDesignGuide");
        answer("boardConfig.applyPromptChange");
        let make = {
            let (tab, talk, clock) = (tab.clone(), talk.clone(), clock.clone());
            move || {
                let clock = clock.clone();
                let answers = Answers {
                    talk: Some(talk.clone()),
                    now: Some(Rc::new(move || clock.get())),
                    ..Answers::default()
                };
                let app = quiet_app_with(answers, Rc::new(tab.clone()));
                app.configs.set(|state| state.settings_open = true);
                before(&app);
                app
            }
        };
        let props = RootProps {
            make: Rc::new(make),
            shown: shown.clone(),
        };
        let mut page = VirtualDom::new_with_props(Root, props);
        let mut drawn = Mutations::default();
        page.rebuild(&mut drawn);
        // The tab comes after the search field.
        let [search, field] = listeners(&drawn, "input").try_into().expect("two fields");
        let mut panel = Self {
            page,
            app: shown,
            tab,
            talk,
            clock,
            search,
            field,
        };
        panel.settle();
        panel
    }

    fn settle(&mut self) {
        let mut context = Context::from_waker(Waker::noop());
        while pin!(self.page.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            self.page.render_immediate(&mut NoOpMutations);
        }
    }

    fn save(&mut self, scope: SettingScope, change: Value) {
        let Saves(save) = self.tab.saves.borrow().expect("a tab on screen");
        self.page
            .in_scope(ScopeId::ROOT, || save.call((scope, change)));
        self.settle();
    }

    fn tell<Told: 'static>(&self, name: &str, told: Told, element: ElementId) {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let event = PlatformEventData::new(Box::new(told));
        let event = Event::new(Rc::new(event) as Rc<dyn Any>, true);
        self.page.runtime().handle_event(name, event, element);
    }

    fn type_in_the_field(&mut self, text: &str) {
        self.tell(
            "input",
            SerializedFormData::new(text.to_owned(), Vec::new()),
            self.field,
        );
        self.settle();
    }

    /// Types in the search of the panel. Gives the buttons that came with what it found.
    pub(super) fn search(&mut self, query: &str) -> Vec<ElementId> {
        self.tell(
            "input",
            SerializedFormData::new(query.to_owned(), Vec::new()),
            self.search,
        );
        let mut drawn = Mutations::default();
        self.page.render_immediate(&mut drawn);
        self.settle();
        listeners(&drawn, "click")
    }

    pub(super) fn click(&mut self, button: ElementId) {
        self.tell("click", SerializedMouseData::default(), button);
        self.settle();
    }

    pub(super) fn app(&self) -> StatsAccountsApp {
        self.app.borrow().clone().expect("an app")
    }

    fn given(&self) -> SettingsTabContext {
        self.tab.given.borrow().clone().expect("a tab on screen")
    }

    pub(super) fn html(&self) -> String {
        dioxus_ssr::render(&self.page)
    }

    /// Something of the app changes meanwhile.
    pub(super) fn inside(&mut self, change: impl FnOnce()) {
        self.page.in_scope(ScopeId::ROOT, change);
        self.settle();
    }

    /// The field has the keyboard, so closing the settings takes it away and the page hears of that at once.
    fn focus_the_field(&self) {
        let (runtime, field) = (self.page.runtime(), self.field);
        let leave = move || {
            let event = PlatformEventData::new(Box::new(SerializedFocusData::default()));
            let event = Event::new(Rc::new(event) as Rc<dyn Any>, false);
            runtime.handle_event("blur", event, field);
        };
        self.talk.leave_field.replace(Some(Rc::new(leave)));
    }

    fn close(&mut self) {
        let app = self.app.borrow().clone().expect("an app");
        let close = || app.configs.set_settings_open(false);
        self.page.in_scope(ScopeId::ROOT, close);
        self.settle();
    }

    fn toasts(&self) -> Vec<(String, String, Number)> {
        let app = self.app.borrow();
        let toasts = app.as_ref().expect("an app").toasts.get().toasts.clone();
        let read = toasts.iter();
        read.map(|toast| {
            (
                toast.title.clone(),
                toast.message.clone(),
                toast.duration_ms,
            )
        })
        .collect()
    }

    fn asked(&self, name: &str) -> Vec<Value> {
        let asked = self.talk.asked.borrow();
        let asked = asked.iter().filter(|(asked, _)| *asked == name);
        asked.map(|(_, with)| with.clone()).collect()
    }
}

fn full_disk() -> Value {
    json!({ "ok": { "persisted": false } })
}

fn not_saved(message: &str) -> (String, String, Number) {
    (
        "Setting not saved".to_owned(),
        message.to_owned(),
        Number::from(12_000),
    )
}

fn no_file() -> (String, String, Number) {
    not_saved("Kangentic could not write its settings file.")
}

#[test]
fn each_setting_that_does_not_reach_the_disk_says_so() {
    let mut panel = Panel::open(&full_disk());
    panel.save(
        SettingScope::Global,
        json!({ "skipBoardConfigConfirm": true }),
    );
    assert_eq!(panel.toasts(), [no_file()]);
    panel.save(SettingScope::Global, json!({ "animationsEnabled": false }));
    assert_eq!(panel.toasts(), [no_file(), no_file()]);
}

#[test]
fn a_setting_of_a_project_says_so_too() {
    let mut panel = Panel::open(&full_disk());
    panel.save(
        SettingScope::Project,
        json!({ "git": { "worktreesEnabled": false } }),
    );
    assert_eq!(panel.toasts(), [no_file()]);
    let asked = panel.asked("config.setProjectOverridesByPath");
    assert_eq!(
        asked,
        [json!([PROJECT, { "git": { "worktreesEnabled": false } }])]
    );
    assert!(panel.asked("config.set").is_empty());
}

#[test]
fn two_settings_of_one_group_both_say_so() {
    let mut panel = Panel::open(&full_disk());
    panel.save(
        SettingScope::Project,
        json!({ "git": { "autoFetch": false } }),
    );
    panel.save(
        SettingScope::Project,
        json!({ "git": { "initScript": "npm install" } }),
    );
    assert_eq!(panel.toasts(), [no_file(), no_file()]);
}

#[test]
fn a_setting_that_changes_many_times_says_so_once_a_minute() {
    let mut panel = Panel::open(&full_disk());
    for count in 3..6 {
        panel.save(
            SettingScope::Global,
            json!({ "agent": { "maxConcurrentSessions": count } }),
        );
    }
    assert_eq!(panel.asked("config.set").len(), 3);
    assert_eq!(panel.toasts(), [no_file()]);
    // `FAILED_WRITE_TOAST_COOLDOWN_MS` of the original.
    panel.clock.set(panel.clock.get() + COOLDOWN_MS - 1);
    panel.save(
        SettingScope::Global,
        json!({ "agent": { "maxConcurrentSessions": 6 } }),
    );
    assert_eq!(panel.toasts().len(), 1);
    panel.clock.set(panel.clock.get() + 1);
    panel.save(
        SettingScope::Global,
        json!({ "agent": { "maxConcurrentSessions": 7 } }),
    );
    assert_eq!(panel.toasts().len(), 2);
}

#[test]
fn a_refused_change_says_why_and_is_reported() {
    let mut panel = Panel::open(&json!({ "error": "Unknown project path" }));
    panel.save(
        SettingScope::Project,
        json!({ "git": { "worktreesEnabled": false } }),
    );
    assert_eq!(panel.toasts(), [not_saved("Unknown project path.")]);
    let reported = panel.asked("report");
    assert!(
        reported.contains(&json!(["settings", "write"])),
        "{reported:?}"
    );
}

fn removed_prompt() -> BoardPromptChange {
    serde_json::from_value(json!({ "kind": "delete", "id": "one" })).expect("a change")
}

#[test]
fn a_design_guide_that_is_not_saved_says_so() {
    for (disk, toast) in [
        (full_disk(), no_file()),
        (
            json!({ "error": "The guide is locked" }),
            not_saved("The guide is locked."),
        ),
    ] {
        let mut panel = Panel::open(&disk);
        let save = panel.given().save_design_guide;
        let edit = DesignGuideEdit {
            opened: Vec::new(),
            changes: Vec::new(),
        };
        panel.inside(|| save.call(edit));
        assert_eq!(panel.asked("localArtifacts.saveDesignGuide").len(), 1);
        assert_eq!(panel.toasts(), [toast]);
    }
}

/// The toast is for the project whose settings show. Another one's failure is only reported.
#[test]
fn a_prompt_that_is_not_saved_says_so_while_its_project_shows() {
    for (project, toasts) in [
        (PROJECT, vec![not_saved("The file is locked.")]),
        ("/work/other", Vec::new()),
    ] {
        let mut panel = Panel::open(&json!({ "error": "The file is locked" }));
        let save = panel.given().save_board_prompt;
        panel.inside(|| drop(save.call((project.to_owned(), removed_prompt()))));
        assert_eq!(panel.asked("boardConfig.applyPromptChange").len(), 1);
        assert_eq!(panel.toasts(), toasts);
        let reported = panel.asked("report");
        assert!(
            reported.contains(&json!(["settings", "write"])),
            "{reported:?}"
        );
    }
}

#[test]
fn a_change_that_is_saved_says_nothing() {
    let mut panel = Panel::open(&json!({ "ok": { "persisted": true } }));
    panel.save(
        SettingScope::Global,
        json!({ "skipBoardConfigConfirm": true }),
    );
    let asked = panel.asked("config.set");
    assert_eq!(asked, [json!([{ "skipBoardConfigConfirm": true }])]);
    assert!(panel.toasts().is_empty());
}

#[test]
fn opening_the_settings_and_the_usage_reports_the_feature_once() {
    let panel = Panel::open(&full_disk());
    assert_eq!(
        panel.asked("analytics.trackFeatureUsed"),
        [json!(["settings"])]
    );
    let app = panel.app.borrow().clone().expect("an app");
    panel.page.in_scope(ScopeId::ROOT, || {
        app.dashboard.open();
        // It is open already.
        app.dashboard.open();
    });
    assert_eq!(
        panel.asked("analytics.trackFeatureUsed"),
        [json!(["settings"]), json!(["usage_dashboard"])]
    );
}

#[test]
fn opening_the_settings_asks_for_the_agents_only_when_none_are_known() {
    let panel = Panel::open(&full_disk());
    assert_eq!(panel.asked("agents.list").len(), 1);
    let panel = Panel::open_after(&full_disk(), |app| {
        let agent: AgentDetectionInfo = serde_json::from_value(json!({
            "name": "one", "displayName": "One", "found": true, "path": null, "version": null,
            "permissions": [], "defaultPermission": "default",
        }))
        .expect("an agent");
        app.configs
            .set(|state| state.agent_list = vec![agent].into());
    });
    assert!(panel.asked("agents.list").is_empty());
}

#[test]
fn a_project_that_opens_under_the_settings_becomes_the_one_they_change() {
    let mut panel = Panel::open_after(&json!({ "ok": { "persisted": true } }), |_| {});
    let app = panel.app.borrow().clone().expect("an app");
    let target = || app.configs.get().project_settings_path.clone();
    assert_eq!(target(), None);
    let project: Project = serde_json::from_value(json!({
        "id": "one", "name": "Sample", "path": PROJECT, "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0, "last_opened": "",
        "created_at": "",
    }))
    .expect("a project");
    panel.page.in_scope(ScopeId::ROOT, || {
        app.projects.store().set(|state| {
            state.projects = vec![project.clone().into()].into();
            state.current_project = Some(project.into());
            state.hydrated = true;
        });
    });
    panel.settle();
    assert_eq!(target().as_deref(), Some(PROJECT));
    panel.save(
        SettingScope::Project,
        json!({ "git": { "prAutoRefresh": true } }),
    );
    let asked = panel.asked("config.setProjectOverridesByPath");
    assert_eq!(
        asked,
        [json!([PROJECT, { "git": { "prAutoRefresh": true } }])]
    );
}

#[test]
fn an_edit_that_is_still_in_its_field_is_saved_when_the_settings_close() {
    let mut panel = Panel::open(&json!({ "ok": { "persisted": true } }));
    panel.save(
        SettingScope::Project,
        json!({ "git": { "autoFetch": false } }),
    );
    panel.type_in_the_field("npm run build");
    assert_eq!(panel.asked("config.setProjectOverridesByPath").len(), 1);
    panel.focus_the_field();
    panel.close();
    let asked = panel.asked("config.setProjectOverridesByPath");
    let saved = json!({ "git": { "autoFetch": false, "initScript": "npm run build" } });
    assert_eq!(asked[1..], [json!([PROJECT, saved])]);
}

/// Nothing tells the field that it was left, so it saves as it goes away with everything around it.
#[test]
fn an_edit_is_saved_by_a_field_that_goes_away_with_the_settings() {
    let mut panel = Panel::open(&json!({ "ok": { "persisted": true } }));
    panel.tab.is_global.set(true);
    panel.type_in_the_field("npm run build");
    assert!(panel.asked("config.set").is_empty());
    panel.close();
    let saved = json!([{ "git": { "initScript": "npm run build" } }]);
    assert_eq!(panel.asked("config.set"), [saved]);
}

/// The answer comes when the panel is gone. The original's `updateSetting` still waits for it then.
#[test]
fn an_edit_that_is_lost_while_the_settings_close_says_so() {
    let mut panel = Panel::open(&full_disk());
    panel.type_in_the_field("npm run build");
    panel.focus_the_field();
    panel.close();
    assert_eq!(panel.asked("config.setProjectOverridesByPath").len(), 1);
    assert_eq!(panel.toasts(), [no_file()]);
}
