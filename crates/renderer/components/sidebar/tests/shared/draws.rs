//! The components a walk can draw, and how a walk's state gets into their stores: `examples/original/draws.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::automations::describe::{AutomationRowMark, AutomationRowMarkKind};
use kangentic_shared_types::{AutomationTaskFilter, AutomationTrigger, Number, Swimlane};
use kangentic_ui_board_manager::automation::add_automation_picker::{
    AddAutomationPicker, ColumnDrafts,
};
use kangentic_ui_board_manager::automation::automation_drafts::{
    AutomationDraft, move_row, set_enabled,
};
use kangentic_ui_board_manager::automation::automation_icons::{AutomationIcon, AutomationMarks};
use kangentic_ui_board_manager::automation::automations_pane::{
    AutomationMove, AutomationsPane, FirstMessageRowState,
};
use kangentic_ui_board_manager::automation::edit_automation_dialog::{
    EditAutomationDialog, FirstMessageDialog, FirstMessageEdit,
};
use kangentic_ui_board_manager::automation::pattern_lines_field::PatternLinesField;
use kangentic_ui_board_manager::automation::text_match_patterns_tip::TextMatchPatternsTip;
use kangentic_ui_board_manager::board_manager_dialog::BoardManagerDialog;
use kangentic_ui_board_manager::column::column_rail::{ALL_COLUMNS_ID, ColumnRail, RailRow};
use kangentic_ui_board_manager::column::columns_overview::{
    ColumnsOverview, OverviewFlag, OverviewRow, OverviewValue,
};
use kangentic_ui_board_manager::form_layout::{
    DisabledSectionNotice, GroupHeading, SECTION_FULL_SPAN, SECTION_GRID_CLASS, SectionCard,
    SettingField,
};
use kangentic_ui_board_manager::profile::profile_bar::ProfileBar;
use kangentic_ui_board_manager::profile::profile_name_dialog::{
    ProfileNameDialog, ProfileNameMode,
};
use kangentic_ui_common::column_picker::ColumnPickerChoice;
use kangentic_ui_common::marks::swimlane_icons::ColumnIcon;
use kangentic_ui_common::page::{self, Listener, use_element_ref};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_completed_tasks::completed_tasks_dialog::CompletedTasksDialog;
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over};
use kangentic_ui_kit::icon::{BOT, ZAP};
use kangentic_ui_sidebar::sidebar::project_sidebar::ProjectSidebar;
use kangentic_ui_stores::Shared;
use kangentic_ui_utils_board::input::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text,
    drag_started_text, sortable_role_description,
};
use kangentic_ui_utils_text::input::intent_keyboard_sensor::{
    FocusOrigin, FocusOriginEvent, moves_focus_by_default, next_focus_origin,
};
use kangentic_ui_utils_text::page::Timers;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, KeyboardEvent as WebKeyboardEvent};

use super::FakeApp;

/// Writes down that a component called one of its callbacks, and with what.
pub type Tell = Callback<(&'static str, Value)>;

/// A property of the original, or its default when the walk leaves it out.
pub fn given<T: DeserializeOwned + Default>(props: &Value, name: &str) -> T {
    match props.get(name) {
        Some(value) => serde_json::from_value(value.clone()).unwrap(),
        None => T::default(),
    }
}

/// One the walk has to give.
fn needed<T: DeserializeOwned>(props: &Value, name: &str) -> T {
    serde_json::from_value(props[name].clone()).unwrap()
}

fn rows<Row: DeserializeOwned>(state: &Value, name: &str) -> Shared<Vec<Shared<Row>>> {
    let rows: Vec<Row> = given(state, name);
    Shared::new(rows.into_iter().map(Shared::new).collect())
}

/// Puts what a walk says the stores hold in them, and leaves the rest as it is.
pub fn fill(app: &FakeApp, state: &Value) {
    let has = |name: &str| state.get(name).is_some();
    let stores = &app.app;
    stores.projects.set(|projects| {
        if has("projects") {
            projects.projects = rows(state, "projects");
        }
        if has("groups") {
            projects.groups = rows(state, "groups");
        }
        if has("open") {
            let id: String = given(state, "open");
            projects.current_project = projects.project(&id).cloned();
        }
        if has("paused") {
            projects.apply_paused_tasks(given(state, "paused"));
        }
        if has("boards") {
            projects.apply_boards(given(state, "boards"));
        }
    });
    stores.sessions.set(|sessions| {
        if has("sessions") {
            sessions.sessions = rows(state, "sessions");
        }
        if has("activity") {
            sessions.session_activity = Shared::new(given(state, "activity"));
        }
    });
    stores.configs.set(|configs| {
        if has("backlog") {
            let mut config = serde_json::to_value(&*configs.config).unwrap();
            for (name, value) in state["backlog"].as_object().unwrap() {
                config["backlog"][name] = value.clone();
            }
            configs.config = Shared::new(serde_json::from_value(config).unwrap());
        }
        if has("folded") || has("openBoards") {
            let mut config = (*configs.global_config).clone();
            config.folded_projects = given(state, "folded");
            config.open_board_by_project = given(state, "openBoards");
            configs.global_config = Shared::new(config);
        }
        if has("agents") {
            configs.agent_list = Shared::new(given(state, "agents"));
        }
        if has("models") {
            let mut config = (*configs.config).clone();
            config.discovered_models_by_agent = given(state, "models");
            configs.config = Shared::new(config);
        }
        if has("skipDeleteConfirm") {
            let mut config = (*configs.config).clone();
            config.skip_delete_confirm = needed(state, "skipDeleteConfirm");
            configs.config = Shared::new(config);
        }
        if has("permissionMode") {
            let mut config = (*configs.config).clone();
            config.agent.permission_mode = needed(state, "permissionMode");
            configs.config = Shared::new(config);
        }
    });
    stores.board.set(|board| {
        if has("swimlanes") {
            board.swimlanes = rows(state, "swimlanes");
        }
        if has("tasks") {
            let tasks: Vec<Value> = given(state, "tasks");
            board.tasks = Shared::new(tasks.iter().map(super::dialogs::task).collect());
        }
        if has("archivedTasks") {
            let tasks: Vec<Value> = given(state, "archivedTasks");
            board.archived_tasks = Shared::new(tasks.iter().map(super::dialogs::task).collect());
        }
        if has("archivedTotalCount") {
            board.archived_total_count = needed(state, "archivedTotalCount");
        }
        if has("archivedFullyLoaded") {
            board.archived_fully_loaded = needed(state, "archivedFullyLoaded");
        }
        if has("bulkDeleteProgress") {
            board.bulk_delete_progress = given(state, "bulkDeleteProgress");
        }
        if has("automations") {
            board.automations = Shared::new(given(state, "automations"));
            board.automations_loaded = true;
        }
        if has("profiles") {
            board.board_profiles = Shared::new(given(state, "profiles"));
            board.board_profiles_loaded = true;
        }
    });
    stores.hosts.set(|ssh| {
        if has("hosts") {
            ssh.hosts = Shared::new(given(state, "hosts"));
        }
    });
}

type Focus = Rc<RefCell<FocusOrigin<WebElement>>>;

/// What a drag says to a screen reader, and which elements the keyboard may pick up, as `crates/app` gives it.
pub struct Help {
    focus: Focus,
    _listeners: Vec<Listener>,
}

fn hear(focus: &Focus, event: FocusOriginEvent<WebElement>) {
    let origin = focus.take();
    focus.replace(next_focus_origin(origin, event));
}

impl Help {
    /// Follows the focus of the page for as long as it is kept.
    pub fn follow() -> Self {
        let focus = Focus::default();
        let mut listeners = Vec::new();
        if let Some(document) = page::document() {
            let (keys, timers) = (Rc::clone(&focus), PageTimers::default());
            listeners.push(Listener::capture(&document, "keydown", move |event| {
                let Some(key) = event
                    .dyn_ref::<WebKeyboardEvent>()
                    .map(WebKeyboardEvent::key)
                else {
                    return;
                };
                let moves = moves_focus_by_default(&key);
                hear(&keys, FocusOriginEvent::KeyDown { key });
                if moves {
                    let keys = Rc::clone(&keys);
                    timers.set_timeout(
                        0.0,
                        Box::new(move || hear(&keys, FocusOriginEvent::PendingExpired)),
                    );
                }
            }));
            let moved = Rc::clone(&focus);
            listeners.push(Listener::capture(&document, "focusin", move |event| {
                let target = event.target().and_then(|target| target.dyn_into().ok());
                hear(&moved, FocusOriginEvent::FocusIn { target });
            }));
            let pressed = Rc::clone(&focus);
            listeners.push(Listener::capture(&document, "pointerdown", move |_| {
                hear(&pressed, FocusOriginEvent::PointerDown);
            }));
        }
        Self {
            focus,
            _listeners: listeners,
        }
    }
}

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match &over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, element: &WebElement) -> bool {
        self.focus.borrow().keyboard_focused.as_ref() == Some(element)
    }
}

fn marks(props: &Value) -> Vec<AutomationRowMark> {
    let marks: Vec<Value> = given(props, "marks");
    let marks = marks.iter().map(|mark| AutomationRowMark {
        kind: AutomationRowMarkKind::ALL
            .iter()
            .copied()
            .find(|kind| mark["kind"] == kind.as_str())
            .unwrap(),
        label: given(mark, "label"),
        phrase: String::new(),
        count: given::<Option<Number>>(mark, "count"),
    });
    marks.collect()
}

#[component]
fn Layout() -> Element {
    rsx! {
        SectionCard {
            id: "trigger",
            label: "Trigger",
            icon: ZAP,
            info: "Runs when a task enters.",
            actions: rsx! {
                button { r#type: "button", "Add" }
            },
            class: "mt-1",
            div { class: SECTION_GRID_CLASS,
                SettingField {
                    label: "Agent",
                    description: "Which agent runs",
                    hint: rsx! {
                        span { "Reset" }
                    },
                    input {}
                }
                SettingField { label: "Model", class: SECTION_FULL_SPAN, input {} }
            }
            DisabledSectionNotice { reason: "Not for this column." }
            GroupHeading { label: "On enter",
                AutomationIcon { name: "bell", size: 16.0, class: "text-fg-muted" }
            }
            GroupHeading { label: "On exit",
                AutomationIcon { name: "none", size: 16.0, stroke_width: 1.75 }
            }
            SectionCard { id: "plain", label: "Plain", icon: BOT, "Text" }
        }
    }
}

#[component]
fn Patterns(tell: Tell, props: Rc<Value>) -> Element {
    let mut value = use_signal(|| given::<String>(&props, "value"));
    let insert = use_hook(|| CopyValue::new(None::<Callback<String>>));
    let has_tip: bool = given(&props, "tip");
    rsx! {
        PatternLinesField {
            value: value(),
            onchange: move |next: String| {
                tell.call(("change", json!(next)));
                value.set(next);
            },
            placeholder: "Ready for review",
            disabled: given::<bool>(&props, "disabled"),
            test_id: "patterns",
            joined_right: has_tip,
            end_adornment: has_tip.then(|| rsx! {
                TextMatchPatternsTip {}
            }),
            insert,
            aria_label: given::<Option<String>>(&props, "name"),
        }
        button {
            r#type: "button",
            "data-testid": "insert",
            onclick: move |_| {
                let place = insert();
                if let Some(insert) = place {
                    insert.call("{{title}}".to_owned());
                }
            },
            "Insert"
        }
    }
}

#[component]
fn Profiles(tell: Tell, props: Rc<Value>) -> Element {
    let mut active = use_signal(|| given::<Option<String>>(&props, "activeProfileId"));
    let tells = move |name: &'static str| move |()| tell.call((name, Value::Null));
    rsx! {
        ProfileBar {
            profiles: given::<Vec<_>>(&props, "profiles"),
            active_profile_id: active(),
            disabled: given::<bool>(&props, "disabled"),
            onselect: move |id: Option<String>| {
                tell.call(("select", json!(id)));
                active.set(id);
            },
            onnew: tells("new"),
            onduplicate: tells("duplicate"),
            onrename: tells("rename"),
            ondelete: tells("delete"),
        }
    }
}

#[component]
fn ProfileName(tell: Tell, props: Rc<Value>) -> Element {
    let mut value = use_signal(|| given::<String>(&props, "value"));
    rsx! {
        ProfileNameDialog {
            mode: match given::<String>(&props, "mode").as_str() {
                "rename" => ProfileNameMode::Rename,
                "duplicate" => ProfileNameMode::Duplicate,
                _ => ProfileNameMode::New,
            },
            value: value(),
            existing_names: given::<Vec<String>>(&props, "existingNames"),
            source_name: given::<String>(&props, "sourceName"),
            onchange: move |next| value.set(next),
            onconfirm: move |name: String| tell.call(("confirm", json!(name))),
            oncancel: move |()| tell.call(("cancel", Value::Null)),
        }
    }
}

fn choice(column: &Value) -> ColumnPickerChoice {
    ColumnPickerChoice {
        value: given(column, "value"),
        name: given(column, "name"),
        color: given(column, "color"),
        icon: ColumnIcon {
            icon: given(column, "icon"),
            role: given(column, "role"),
        },
    }
}

#[component]
fn EditAutomation(tell: Tell, props: Rc<Value>) -> Element {
    let columns: Vec<Value> = given(&props, "columns");
    rsx! {
        EditAutomationDialog {
            draft: needed::<AutomationDraft>(&props, "draft"),
            column: needed::<Swimlane>(&props, "column"),
            reports_turn_end: given::<Option<bool>>(&props, "reportsTurnEnd"),
            reports_user_messages: given::<Option<bool>>(&props, "reportsUserMessages"),
            columns: columns.iter().map(choice).collect::<Vec<_>>(),
            automation_agent_ready: given::<bool>(&props, "automationAgentReady"),
            onopenautomationsettings: move |()| tell.call(("settings", Value::Null)),
            is_new: given::<bool>(&props, "isNew"),
            taken_names: given::<Vec<String>>(&props, "takenNames"),
            ondone: move |draft: AutomationDraft| tell.call(("done", json!(draft))),
            oncancel: move |()| tell.call(("cancel", Value::Null)),
        }
    }
}

#[component]
fn FirstMessage(tell: Tell, props: Rc<Value>) -> Element {
    rsx! {
        FirstMessageDialog {
            message: given::<Option<String>>(&props, "message"),
            filter: given::<Option<AutomationTaskFilter>>(&props, "filter"),
            condition: given::<Option<String>>(&props, "condition"),
            automation_agent_ready: given::<bool>(&props, "automationAgentReady"),
            onopenautomationsettings: move |()| tell.call(("settings", Value::Null)),
            ondone: move |edit: FirstMessageEdit| {
                let FirstMessageEdit { message, filter, condition } = edit;
                tell.call(("done", json!({ "message": message, "filter": filter, "condition": condition })));
            },
            oncancel: move |()| tell.call(("cancel", Value::Null)),
        }
    }
}

#[component]
fn Automations(tell: Tell, props: Rc<Value>) -> Element {
    let mut drafts = use_signal(|| given::<Vec<AutomationDraft>>(&props, "drafts"));
    let first: Option<Value> = given(&props, "firstMessage");
    let mut is_first_on =
        use_signal(|| first.as_ref().is_some_and(|first| given(first, "enabled")));
    let first_message = first.map(|first| FirstMessageRowState {
        enabled: is_first_on(),
        message: given(&first, "message"),
        filter: given(&first, "filter"),
        condition: given(&first, "condition"),
        dirty: given(&first, "dirty"),
        onedit: EventHandler::new(move |()| tell.call(("editFirst", Value::Null))),
        ontoggle: EventHandler::new(move |is_on| {
            tell.call(("toggleFirst", json!(is_on)));
            is_first_on.set(is_on);
        }),
        onreset: EventHandler::new(move |()| tell.call(("resetFirst", Value::Null))),
    });
    let height = given::<Option<f64>>(&props, "height")
        .map(|height| format!(";height:{height}px"))
        .unwrap_or_default();
    rsx! {
        div { style: "display:flex;flex-direction:column{height}",
            AutomationsPane {
                column: needed::<Swimlane>(&props, "column"),
                reports_turn_end: given::<Option<bool>>(&props, "reportsTurnEnd"),
                reports_user_messages: given::<Option<bool>>(&props, "reportsUserMessages"),
                drafts: drafts(),
                read_only: given::<bool>(&props, "readOnly"),
                dirty_ids: given::<Vec<String>>(&props, "dirty"),
                onadd: move |(trigger, button): (AutomationTrigger, kangentic_ui_common::page::ElementRef)| {
                    let button = button.get().and_then(|button| button.get_attribute("data-testid"));
                    tell.call(("add", json!([trigger, button])));
                },
                onedit: move |draft: AutomationDraft| tell.call(("edit", json!(draft.id))),
                ondelete: move |draft: AutomationDraft| tell.call(("delete", json!(draft.id))),
                ontoggle: move |(draft, is_on): (AutomationDraft, bool)| {
                    tell.call(("toggle", json!([draft.id, is_on])));
                    let next = set_enabled(&drafts.peek(), &draft.id, is_on);
                    drafts.set(next);
                },
                onreorder: move |moved: AutomationMove| {
                    tell.call(("reorder", json!([moved.id, moved.trigger, moved.index])));
                    let next = move_row(&drafts.peek(), &moved.id, moved.trigger, moved.index);
                    drafts.set(next);
                },
                first_message,
            }
        }
    }
}

#[component]
fn AddAutomation(tell: Tell, props: Rc<Value>) -> Element {
    let anchor = use_element_ref();
    let mut open = use_signal(|| false);
    let others: Vec<Value> = given(&props, "otherColumns");
    let others = others.iter().map(|other| ColumnDrafts {
        column: needed(other, "column"),
        drafts: needed(other, "drafts"),
    });
    let kept = anchor.clone();
    rsx! {
        button {
            onmounted: move |event| kept.keep(&event),
            r#type: "button",
            "data-testid": "anchor",
            onclick: move |_| open.toggle(),
            style: "width:100%",
            "Add"
        }
        if open() {
            AddAutomationPicker {
                anchor,
                column: needed::<Swimlane>(&props, "column"),
                trigger: needed::<AutomationTrigger>(&props, "trigger"),
                other_columns: others.collect::<Vec<_>>(),
                onpicktype: move |automation_type| tell.call(("type", json!(automation_type))),
                onpickcopy: move |draft: AutomationDraft| tell.call(("copy", json!(draft.id))),
                onclose: move |()| {
                    tell.call(("close", Value::Null));
                    open.set(false);
                },
            }
        }
    }
}

fn rail_row(row: &Value) -> RailRow {
    RailRow {
        id: given(row, "id"),
        name: given(row, "name"),
        tab_name: given(row, "tabName"),
        color: given(row, "color"),
        icon: given(row, "icon"),
        role: given(row, "role"),
        dirty: given(row, "dirty"),
        agent_override_label: given(row, "agentOverrideLabel"),
        isolated: given(row, "isolated"),
        automation_count: given(row, "automationCount"),
    }
}

#[component]
fn Rail(tell: Tell, props: Rc<Value>) -> Element {
    let mut rows = use_signal(|| {
        let rows: Vec<Value> = given(&props, "rows");
        rows.iter().map(rail_row).collect::<Vec<_>>()
    });
    let mut active_id = use_signal(|| given::<String>(&props, "activeId"));
    let has_bar: bool = given(&props, "bar");
    rsx! {
        div { style: "display:flex;height:420px",
            ColumnRail {
                rows: rows(),
                active_id: active_id(),
                onselect: move |id: String| {
                    tell.call(("select", json!(id)));
                    active_id.set(id);
                },
                onselectoverview: move |()| {
                    tell.call(("overview", Value::Null));
                    active_id.set(ALL_COLUMNS_ID.to_owned());
                },
                onreorder: move |order: Vec<String>| {
                    tell.call(("reorder", json!(order)));
                    let next = order.iter().filter_map(|id| rows.peek().iter().find(|row| row.id == *id).cloned());
                    let next = next.collect();
                    rows.set(next);
                },
                onaddcolumn: move |()| tell.call(("add", Value::Null)),
                profile_bar: has_bar.then(|| rsx! {
                    p { "Profile" }
                }),
                structure_locked: given::<bool>(&props, "locked"),
            }
        }
    }
}

fn overview_value(row: &Value, name: &str) -> OverviewValue {
    let value = &row[name];
    OverviewValue {
        label: given(value, "label"),
        changed: given(value, "changed"),
        applicable: given(value, "applicable"),
        reason: given(value, "reason"),
        tip: given(value, "tip"),
        newer: given(value, "newer"),
        is_isolated: name == "session" && given(row, "isIsolated"),
    }
}

fn overview_flag(row: &Value, name: &str) -> OverviewFlag {
    let flag = &row[name];
    OverviewFlag {
        on: given(flag, "on"),
        applicable: given(flag, "applicable"),
        reason: given(flag, "reason"),
        aria_label: given(flag, "ariaLabel"),
    }
}

fn overview_row(row: &Value) -> OverviewRow {
    OverviewRow {
        id: given(row, "id"),
        name: given(row, "name"),
        color: given(row, "color"),
        icon: given(row, "icon"),
        role: given(row, "role"),
        dirty: given(row, "dirty"),
        auto_spawn: overview_flag(row, "autoSpawn"),
        agent: overview_value(row, "agent"),
        model: overview_value(row, "model"),
        effort: overview_value(row, "effort"),
        permission: overview_value(row, "permission"),
        handoff: overview_flag(row, "handoff"),
        session: overview_value(row, "session"),
        one_at_a_time: overview_flag(row, "oneAtATime"),
        on_enter: overview_value(row, "onEnter"),
        on_turn_end: overview_value(row, "onTurnEnd"),
        on_exit: overview_value(row, "onExit"),
    }
}

#[component]
fn Overview(tell: Tell, props: Rc<Value>) -> Element {
    let rows: Vec<Value> = given(&props, "rows");
    rsx! {
        div { style: "display:flex;height:420px",
            ColumnsOverview {
                rows: rows.iter().map(overview_row).collect::<Vec<_>>(),
                onselect: move |id: String| tell.call(("select", json!(id))),
            }
        }
    }
}

/// Every walk's component. Its page has given it all it asks for.
#[component]
pub fn Draw(name: String, props: Rc<Value>, tell: Tell) -> Element {
    match name.as_str() {
        "addAutomation" => rsx! {
            AddAutomation { props, tell }
        },
        "automations" => rsx! {
            Automations { props, tell }
        },
        "boardManager" => rsx! {
            BoardManagerDialog {
                initial_column_id: given::<Option<String>>(&props, "initialColumnId"),
                onclose: move |()| tell.call(("close", Value::Null)),
            }
        },
        "columnRail" => rsx! {
            Rail { props, tell }
        },
        "columnsOverview" => rsx! {
            Overview { props, tell }
        },
        "completedTasks" => rsx! {
            CompletedTasksDialog { onclose: move |()| tell.call(("close", Value::Null)) }
        },
        "editAutomation" => rsx! {
            EditAutomation { props, tell }
        },
        "firstMessage" => rsx! {
            FirstMessage { props, tell }
        },
        "layout" => rsx! {
            Layout {}
        },
        "marks" => rsx! {
            div { class: "flex gap-2",
                AutomationMarks { marks: marks(&props) }
            }
        },
        "patterns" => rsx! {
            Patterns { props, tell }
        },
        "profileBar" => rsx! {
            Profiles { props, tell }
        },
        "profileName" => rsx! {
            ProfileName { props, tell }
        },
        "sidebar" => rsx! {
            ProjectSidebar { ontogglesidebar: move |()| tell.call(("hide", Value::Null)) }
        },
        other => rsx! {
            "There is no {other}"
        },
    }
}
