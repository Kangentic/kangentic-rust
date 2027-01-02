//! The Column Manager: the columns of a board, their automations and the board's profiles in one dialog. All edits
//! stay in it until Save.
//!
//! The original's bug: the dialog of the built-in first message does not count as one over this dialog. While it is
//! open, Escape also asks to close the Column Manager, and the keys for the next column still work.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::core::CapturedError;
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::retrieval::answer_agent::automation_agent_ready;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentDetectionInfo, AutomationType, Swimlane};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::column_picker::ColumnPickerChoice;
use kangentic_ui_common::dialogs::base_dialog::{
    BaseDialog, DialogFooterActions, DialogSaveAction,
};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::dialogs::dialog_maximize::{
    MaximizeToggleButton, maximized_dialog_layout,
};
use kangentic_ui_common::outside::{self, use_outside};
use kangentic_ui_common::page::{self, use_document_bubble, use_element_ref};
use kangentic_ui_dialogs::icon_picker_dialog::IconPickerDialog;
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::input::{InputEvent, InputTarget};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{SETTINGS_2, TRASH_2, X};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_ui_utils_text::look::swimlane_icons::used_icons;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::automation::add_automation_picker::{AddAutomationPicker, ColumnDrafts};
use crate::automation::automation_drafts::{
    AutomationDraft, append_row, copy_automation, make_new_automation, remove_row, replace_row,
    taken_names_for,
};
use crate::automation::edit_automation_dialog::{
    EditAutomationDialog, FirstMessageDialog, FirstMessageEdit,
};
use crate::column::column_page::{ColumnPage, EditedRow, Overlays};
use crate::column::column_rail::{ALL_COLUMNS_ID, ColumnRail};
use crate::column::columns_overview::ColumnsOverview;
use crate::dialog_parts::{RemoveColumnTarget, is_terminal};
use crate::discard_changes::DiscardChanges;
use crate::manager_rows::{RowSources, agent_named, default_agent_of};
use crate::manager_save::BoardSave;
use crate::manager_state::{ManagerState, MissingName, RemovalRefusal};
use crate::profile::profile_bar::ProfileBar;
use crate::profile::profile_name_dialog::{ProfileNameDialog, ProfileNameMode};
use kangentic_ui_hooks::projects::sidebar_app::{SidebarApp, use_sidebar_app};

/// Under this name the session store knows whether the dialog fills the window.
const BOARD_MANAGER_ENTITY_ID: &str = "board-manager-dialog";

/// A profile's name while it is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProfileNaming {
    mode: ProfileNameMode,
    value: String,
}

fn error_toast(title: String, message: String) -> NewToast {
    NewToast::timed(ToastVariant::Error, title, message)
}

fn refusal_toast(refusal: RemovalRefusal) -> NewToast {
    error_toast(refusal.title, refusal.message)
}

/// The board whose columns the dialog shows: the one of the column asked for, else the open one. It stays the same
/// while the dialog is open. Another board can open under it, by an agent's move or a click on a notification, and
/// the columns with the user's changes must not go away then.
fn use_managed_board(app: &SidebarApp, initial_column_id: Option<&str>) -> Option<String> {
    use_hook(|| {
        let board = app.board.get();
        let asked_for = board
            .swimlanes
            .iter()
            .find(|lane| Some(lane.id.as_str()) == initial_column_id);
        let board_id = asked_for.map_or_else(|| board.open_board(), |lane| Some(&lane.board_id));
        board_id.map(str::to_owned)
    })
}

/// The columns of that board.
fn lanes_of(swimlanes: &[Shared<Swimlane>], board_id: Option<&str>) -> Vec<Shared<Swimlane>> {
    let on_board = swimlanes
        .iter()
        .filter(|lane| Some(lane.board_id.as_str()) == board_id);
    on_board.cloned().collect()
}

/// What the dialog holds, in step with the board for as long as it is open.
fn use_manager(
    app: &SidebarApp,
    initial_column_id: Option<&str>,
    board_id: Option<&str>,
) -> Signal<ManagerState> {
    let manager = use_signal(|| {
        let board = app.board.get();
        ManagerState::new(
            initial_column_id,
            &lanes_of(&board.swimlanes, board_id),
            &board.board_profiles,
            &board.automations,
        )
    });
    use_hook(|| {
        let screens = Screens::here();
        let board = app.board.get();
        let board_id = board_id.map(str::to_owned);
        let followed = RefCell::new((
            board.swimlanes.clone(),
            board.board_profiles.clone(),
            board.automations.clone(),
        ));
        Rc::new(app.board.store().subscribe(move |board, _| {
            let _screens = screens.enter();
            let (swimlanes, profiles, automations) = followed.replace((
                board.swimlanes.clone(),
                board.board_profiles.clone(),
                board.automations.clone(),
            ));
            let mut manager = manager;
            if swimlanes != board.swimlanes {
                let lanes = lanes_of(&board.swimlanes, board_id.as_deref());
                manager.write().follow_columns(&lanes);
            }
            if profiles != board.board_profiles {
                manager.write().follow_profiles(&board.board_profiles);
            }
            if automations != board.automations {
                manager.write().follow_automations(&board.automations);
            }
        }))
    });
    manager
}

#[component]
pub fn BoardManagerDialog(
    /// The column to show first. `None` is the overview of all.
    initial_column_id: Option<String>,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_sidebar_app();
    let outside = use_outside();
    let screens = use_hook(Screens::here);
    let life = use_hook(Life::default);
    use_hook(|| Rc::new(life.clone().end_on_drop()));
    let board_id = use_managed_board(&app, initial_column_id.as_deref());
    let mut manager = use_manager(&app, initial_column_id.as_deref(), board_id.as_deref());
    let mut overlays = Overlays {
        picker: use_signal(|| None),
        edited_row: use_signal(|| None),
        first_message_of: use_signal(|| None),
        is_icon_picker_open: use_signal(|| false),
    };
    let mut is_saving = use_signal(|| false);
    let mut asks_to_discard = use_signal(|| false);
    let mut removal_asked_for = use_signal(|| None::<String>);
    let mut naming = use_signal(|| None::<ProfileNaming>);
    let is_custom_open = use_signal(|| false);
    let mut hex_input = use_signal(String::new);
    let name_field = use_element_ref();
    // The edits belong to it, also when another project is open before a save is over.
    let edited_project_id = use_hook(|| app.projects.get().current_id().map(str::to_owned));

    let project = use_store(app.projects.store(), |projects| {
        projects.current_project.clone()
    });
    let agents = use_store(app.configs.store(), |configs| configs.agent_list.clone());
    let config = use_store(app.configs.store(), |configs| configs.config.clone());
    let are_profiles_loaded = use_store(app.board.store(), |board| board.board_profiles_loaded);
    let is_maximized = use_store(&app.sessions, |sessions| {
        sessions.maximized_tasks.contains(BOARD_MANAGER_ENTITY_ID)
    });

    use_effect_on((), {
        let app = app.clone();
        move |()| {
            if app.configs.get().agent_list.is_empty() {
                drop(app.configs.load_agent_list(None));
            }
            drop(app.board.load_automations());
            // Also another try after one that failed, which leaves the profiles' controls disabled.
            drop(app.board.load_board_profiles());
        }
    });

    let state = manager.read();
    // A bug of the original that is kept: one such row takes the whole window down to its error page.
    state.check_types().map_err(CapturedError::from_display)?;
    let draft = state.active_column();
    let is_overview = state.is_overview();
    let has_changes = state.has_changes();
    use_effect_on(
        (state.auto_focus_name_id.clone(), state.active_id.clone()),
        {
            let name_field = name_field.clone();
            move |(wanted, active)| {
                let is_due = wanted.as_ref() == Some(active);
                is_due.then(|| {
                    page::Frame::new(move || {
                        if let Some(field) = name_field.get() {
                            page::focus(&field);
                            if let Some(field) = field.dyn_ref::<HtmlInputElement>() {
                                field.select();
                            }
                        }
                        manager.write().auto_focus_name_id = None;
                    })
                })
            }
        },
    );
    // Only another color takes away what is being typed there.
    use_effect_on(
        draft.as_ref().map(|draft| draft.color.clone()),
        move |color| {
            if let Some(color) = color {
                hex_input.set(color.to_lowercase());
            }
        },
    );

    let toggle_maximized = use_callback({
        let sessions = app.sessions.clone();
        move |()| {
            sessions.set(|sessions| sessions.toggle_maximized(BOARD_MANAGER_ENTITY_ID));
        }
    });
    let request_cancel = use_callback(move |()| {
        if *is_saving.peek() {
            return;
        }
        let has_changes = manager.peek().has_changes();
        if has_changes {
            asks_to_discard.set(true);
        } else {
            onclose.call(());
        }
    });
    let request_save = use_callback({
        let (app, screens) = (app.clone(), screens.clone());
        move |()| {
            if *is_saving.peek() {
                return;
            }
            let start = manager.peek().clone();
            match start.missing_name() {
                Some(MissingName::Column { column_id }) => {
                    let mut manager = manager.write();
                    manager.active_id.clone_from(&column_id);
                    manager.auto_focus_name_id = Some(column_id);
                    let toast =
                        error_toast(t!("Column needs a name"), t!("Name it before saving."));
                    app.toasts.add_toast(toast);
                    return;
                }
                Some(MissingName::Automation { column_id, row_id }) => {
                    manager.write().active_id.clone_from(&column_id);
                    overlays.edited_row.set(Some(EditedRow {
                        column_id,
                        row_id,
                        is_new: false,
                    }));
                    let toast =
                        error_toast(t!("Automation needs a name"), t!("Name it before saving."));
                    app.toasts.add_toast(toast);
                    return;
                }
                None => {}
            }
            if !start.has_changes() {
                onclose.call(());
                return;
            }
            is_saving.set(true);
            let save = BoardSave {
                board: app.board.clone(),
                toasts: app.toasts.clone(),
                project_id: edited_project_id.clone(),
            };
            let life = life.clone();
            // The original also catches an error of the save itself, and says "Couldn't save". There is none here:
            // every failure comes back as an answer.
            screens.spawn(async move {
                let take = |change: Box<dyn FnOnce(&mut ManagerState)>| {
                    if !life.is_over() {
                        let mut manager = manager;
                        change(&mut manager.write());
                    }
                };
                let is_saved = save.run(&start, &take).await;
                if life.is_over() {
                    return;
                }
                is_saving.set(false);
                if is_saved {
                    onclose.call(());
                }
            });
        }
    });
    let request_remove = use_callback({
        let app = app.clone();
        move |()| {
            let state = manager.peek().clone();
            let id = state.active_id.clone();
            if state.new_draft_ids.contains(&id) {
                manager.write().remove_locally(&id);
            } else if let Some(refusal) = state.removal_refusal(&id, &app.board.get().tasks) {
                app.toasts.add_toast(refusal_toast(refusal));
            } else {
                removal_asked_for.set(Some(id));
            }
        }
    });
    let remove = use_callback({
        let app = app.clone();
        move |_: bool| {
            removal_asked_for.set(None);
            let state = manager.peek().clone();
            let id = &state.active_id;
            if state.new_draft_ids.contains(id) {
                return;
            }
            // A task can have come in while the question was open.
            if let Some(refusal) = state.removal_refusal(id, &app.board.get().tasks) {
                app.toasts.add_toast(refusal_toast(refusal));
                return;
            }
            manager.write().stage_removal();
            app.toasts.add_toast(NewToast::timed(
                ToastVariant::Info,
                t!("Removal staged"),
                t!(
                    "\"{name}\" will be removed when you save.",
                    name = state.name_or_untitled(id)
                ),
            ));
        }
    });

    outside.use_keybinding(
        "panel.maximize",
        outside::KeybindingOptions {
            enabled: true,
            capture: true,
            on_document: false,
        },
        use_callback(move |_: web_sys::Event| toggle_maximized.call(())),
    );
    let removed_column = removal_asked_for().and_then(|id| state.drafts.get(&id).cloned());
    let is_covered = asks_to_discard()
        || removed_column.is_some()
        || (overlays.is_icon_picker_open)()
        || naming.read().is_some()
        || overlays.edited_row.read().is_some();
    let cycle_options = || KeybindingOptions {
        target: InputTarget::Document,
        stop_propagation: false,
        enabled: !is_covered,
        ..KeybindingOptions::default()
    };
    let cycle = |delta: isize| {
        let screens = screens.clone();
        move |_: &dyn InputEvent| {
            let _screens = screens.enter();
            let mut manager = manager;
            manager.write().cycle(delta);
        }
    };
    use_keybinding("boardManager.nextColumn", cycle(1), cycle_options());
    use_keybinding("boardManager.prevColumn", cycle(-1), cycle_options());
    use_document_bubble(true, "keydown", move |event| {
        if page::is_key(&event, "Escape") && !is_covered {
            event.prevent_default();
            request_cancel.call(());
        }
    });

    if !is_overview && draft.is_none() {
        return rsx! {};
    }
    let layout = maximized_dialog_layout(
        is_maximized,
        "w-[min(2000px,92vw)] max-w-[95vw] h-[min(1160px,88vh)]",
    );
    let default_agent = default_agent_of(project.as_deref());
    let rows = RowSources {
        manager: &state,
        agents: &agents,
        default_agent: &default_agent,
        discovered_models: &config.discovered_models_by_agent,
    };
    let is_under_profile = state.active_profile_id.is_some();
    let can_remove = !is_under_profile && draft.as_ref().is_some_and(|draft| !is_terminal(draft));
    let removal = can_remove.then(|| {
        let label = t!(
            "Remove column \"{removeTargetName}\"",
            removeTargetName = state.name_or_untitled(&state.active_id)
        );
        rsx! {
            RemoveButton { label, onclick: request_remove }
        }
    });
    let is_save_disabled = is_saving() || !has_changes;
    let name_profile = use_callback(move |mode: ProfileNameMode| {
        let name = manager
            .peek()
            .active_profile()
            .map(|profile| profile.name.clone());
        let value = match mode {
            ProfileNameMode::New => None,
            // It goes to the settings a team shares, so it is English in every language.
            ProfileNameMode::Duplicate => name.map(|name| format!("{name} copy")),
            ProfileNameMode::Rename => name,
        };
        let value = value.unwrap_or_default();
        naming.set(Some(ProfileNaming { mode, value }));
    });
    let add_column = use_callback({
        let board = app.board.clone();
        move |()| {
            let created_at = js::to_iso_string(jiff::Timestamp::now());
            let lanes = lanes_of(&board.get().swimlanes, board_id.as_deref());
            let board_id = board_id.clone().unwrap_or_default();
            manager.write().add_column(&lanes, board_id, created_at);
        }
    });
    rsx! {
        BaseDialog {
            onclose,
            test_id: "board-manager-dialog",
            class: layout.dialog_class,
            backdrop_position_class: layout.backdrop_position_class,
            backdrop_class: layout.backdrop_class,
            content_radius_class: layout.content_radius_class,
            onheaderdoubleclick: toggle_maximized,
            prevent_backdrop_close: true,
            onbackdropclick: request_cancel,
            save: DialogSaveAction {
                onsave: request_save,
                disabled: is_save_disabled,
            },
            header: rsx! {
                div { class: "flex items-center gap-3 px-4 py-2",
                    Icon {
                        icon: SETTINGS_2,
                        size: 14.0,
                        class: "text-fg-muted flex-shrink-0",
                    }
                    h3 { class: "text-sm font-semibold text-fg flex-1 min-w-0", {t!("Column Manager")} }
                    MaximizeToggleButton { is_maximized, ontoggle: toggle_maximized }
                    button {
                        r#type: "button",
                        onclick: move |_| request_cancel.call(()),
                        "aria-label": t!("Close", context: "button"),
                        class: "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0",
                        Icon { icon: X, size: 16.0 }
                    }
                }
            },
            raw_body: true,
            footer: rsx! {
                DialogFooterActions {
                    oncancel: request_cancel,
                    onconfirm: request_save,
                    confirm_label: t!("Save", context: "button"),
                    confirm_disabled: is_save_disabled,
                    cancel_test_id: "board-manager-cancel",
                    confirm_test_id: "board-manager-save",
                    leading: removal,
                }
            },
            div { class: "flex flex-1 min-h-[540px] overflow-hidden",
                ColumnRail {
                    rows: rows.rail_rows(),
                    active_id: state.active_id.clone(),
                    onselect: move |id| manager.write().active_id = id,
                    onselectoverview: move |()| manager.write().active_id = ALL_COLUMNS_ID.to_owned(),
                    onreorder: move |order| manager.write().reorder(order),
                    onaddcolumn: add_column,
                    structure_locked: is_under_profile,
                    profile_bar: rsx! {
                        ProfileBar {
                            profiles: state.profile_drafts.clone(),
                            active_profile_id: state.active_profile_id.clone(),
                            disabled: !are_profiles_loaded,
                            onselect: move |id| manager.write().active_profile_id = id,
                            onnew: move |()| name_profile.call(ProfileNameMode::New),
                            onduplicate: move |()| name_profile.call(ProfileNameMode::Duplicate),
                            onrename: move |()| name_profile.call(ProfileNameMode::Rename),
                            ondelete: move |()| manager.write().delete_active_profile(),
                        }
                    },
                }
                if let Some(draft) = draft.clone() {
                    ColumnPage {
                        manager,
                        draft,
                        agents: agents.clone(),
                        project: project.clone(),
                        overlays,
                        name_field,
                        is_custom_open,
                        hex_input,
                        onsave: request_save,
                    }
                } else {
                    ColumnsOverview {
                        rows: rows.overview_rows(),
                        onselect: move |id| manager.write().active_id = id,
                    }
                }
            }
        }
        AutomationPicker { manager, overlays, shown: draft.clone() }
        EditedAutomation {
            manager,
            overlays,
            agents: agents.clone(),
            default_agent: default_agent.clone(),
        }
        EditedFirstMessage { manager, overlays }
        if let Some(draft) = draft.filter(|_| (overlays.is_icon_picker_open)()) {
            IconPickerDialog {
                selected_icon: draft.icon,
                accent_color: draft.color,
                used_icons: icons_of_others(&state),
                onselect: move |icon| {
                    manager.write().update_active(|column| column.icon = icon);
                    overlays.is_icon_picker_open.set(false);
                },
                onclose: move |()| overlays.is_icon_picker_open.set(false),
            }
        }
        if naming.read().is_some() {
            NamedProfile { manager, naming }
        }
        if let Some(column) = removed_column {
            ConfirmDialog {
                title: t!("Remove column"),
                message: rsx! {
                    RemoveColumnTarget {
                        position: state.place_of(&column.id),
                        total: state.lane_order.len(),
                        column,
                    }
                },
                confirm_label: t!("Remove"),
                variant: ConfirmVariant::Danger,
                onconfirm: remove,
                oncancel: move |()| removal_asked_for.set(None),
            }
        }
        if asks_to_discard() {
            DiscardChanges {
                manager,
                ondiscard: move |()| {
                    asks_to_discard.set(false);
                    onclose.call(());
                },
                onkeep: move |()| asks_to_discard.set(false),
            }
        }
    }
}

/// The icons the other saved columns have.
fn icons_of_others(state: &ManagerState) -> HashSet<String> {
    let saved = state.drafts.values();
    let saved = saved.filter(|column| !state.new_draft_ids.contains(&column.id));
    let saved: Vec<Swimlane> = saved.cloned().collect();
    used_icons(&saved, Some(&state.active_id))
        .into_iter()
        .collect()
}

#[component]
fn RemoveButton(label: String, onclick: EventHandler<()>) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onclick.call(()),
                    "data-testid": "board-manager-delete",
                    "aria-label": label.clone(),
                    class: "inline-flex items-center gap-2 px-4 py-1.5 text-xs rounded border border-danger/40 text-danger hover:bg-danger/10 hover:border-danger/60 transition-colors",
                    ..tip,
                    Icon { icon: TRASH_2, size: 14.0 }
                    {t!("Remove column")}
                }
            },
        }
    }
}

/// The menu that adds an automation, while it is open.
#[component]
fn AutomationPicker(
    mut manager: Signal<ManagerState>,
    mut overlays: Overlays,
    /// The column that shows.
    shown: Option<Swimlane>,
) -> Element {
    let Some(place) = (overlays.picker)() else {
        return rsx! {};
    };
    let state = manager.read();
    // As it is edited, so a type the column cannot run any more is off at once.
    let Some(column) = state.drafts.get(&place.column_id).cloned().or(shown) else {
        return rsx! {};
    };
    let others = state.lane_order.iter().filter(|id| **id != place.column_id);
    let others = others.filter_map(|id| {
        let drafts = state.rows_of(id).to_vec();
        let column = state.drafts.get(id).filter(|_| !drafts.is_empty())?.clone();
        Some(ColumnDrafts { column, drafts })
    });
    let other_columns: Vec<ColumnDrafts> = others.collect();
    let (column_id, trigger) = (place.column_id, place.trigger);
    let pick_type = {
        let column_id = column_id.clone();
        move |automation_type: AutomationType| {
            let created = make_new_automation(automation_type, trigger);
            let row_id = created.id.clone();
            manager
                .write()
                .update_rows(&column_id, |rows| append_row(rows, created));
            // At once in its dialog, or a row called "New webhook" could stay.
            overlays.edited_row.set(Some(EditedRow {
                column_id: column_id.clone(),
                row_id,
                is_new: true,
            }));
            overlays.picker.set(None);
        }
    };
    let pick_copy = move |source: AutomationDraft| {
        // It goes where the button is, whatever starts the one it is a copy of.
        manager.write().update_rows(&column_id, |rows| {
            append_row(
                rows,
                copy_automation(&source, trigger, &taken_names_for(rows, None)),
            )
        });
        overlays.picker.set(None);
    };
    rsx! {
        AddAutomationPicker {
            anchor: place.anchor,
            column,
            trigger,
            other_columns,
            onpicktype: pick_type,
            onpickcopy: pick_copy,
            onclose: move |()| overlays.picker.set(None),
        }
    }
}

/// Whether the agent for the Condition of an automation is set up.
fn use_is_agent_ready(app: &SidebarApp) -> bool {
    use_store(app.configs.store(), |configs| {
        automation_agent_ready(
            &configs.agent_list,
            configs.global_config.automation.as_ref(),
            true,
        )
    })
}

fn open_automation_settings(app: &SidebarApp) {
    app.configs
        .set(|configs| configs.set_last_settings_tab("workflows"));
    app.configs.set_settings_open(true);
}

/// The dialog of an automation, while it is open.
#[component]
fn EditedAutomation(
    mut manager: Signal<ManagerState>,
    mut overlays: Overlays,
    agents: Shared<Vec<AgentDetectionInfo>>,
    default_agent: String,
) -> Element {
    let app = use_sidebar_app();
    let is_agent_ready = use_is_agent_ready(&app);
    let Some(edited) = (overlays.edited_row)() else {
        return rsx! {};
    };
    let state = manager.read();
    let rows = state.rows_of(&edited.column_id);
    let row = rows.iter().find(|row| row.id == edited.row_id).cloned();
    let Some((column, row)) = state.drafts.get(&edited.column_id).cloned().zip(row) else {
        return rsx! {};
    };
    let agent = agent_named(
        &agents,
        column.agent_override.as_deref().unwrap_or(&default_agent),
    );
    let others = state
        .lane_order
        .iter()
        .filter(|id| **id != edited.column_id);
    let others = others.filter_map(|id| {
        let lane = state.drafts.get(id)?;
        let is_named = !js::trim(&lane.name).is_empty();
        is_named.then(|| ColumnPickerChoice {
            value: lane.name.clone(),
            name: lane.name.clone(),
            color: Some(lane.color.clone()),
            icon: lane.into(),
        })
    });
    let columns: Vec<ColumnPickerChoice> = others.collect();
    let taken_names = taken_names_for(rows, Some(&edited.row_id));
    let done = {
        let column_id = edited.column_id.clone();
        move |next: AutomationDraft| {
            manager
                .write()
                .update_rows(&column_id, |rows| replace_row(rows, &next));
            overlays.edited_row.set(None);
        }
    };
    let (key, is_new) = (edited.row_id.clone(), edited.is_new);
    let cancel = move |()| {
        if edited.is_new {
            manager
                .write()
                .update_rows(&edited.column_id, |rows| remove_row(rows, &edited.row_id));
        }
        overlays.edited_row.set(None);
    };
    rsx! {
        EditAutomationDialog {
            key: "{key}",
            draft: row,
            column,
            reports_turn_end: agent.and_then(|agent| agent.reports_turn_end),
            reports_user_messages: agent.and_then(|agent| agent.reports_user_messages),
            columns,
            automation_agent_ready: is_agent_ready,
            onopenautomationsettings: move |()| open_automation_settings(&app),
            is_new,
            taken_names,
            ondone: done,
            oncancel: cancel,
        }
    }
}

/// The dialog of a column's first message, while it is open.
#[component]
fn EditedFirstMessage(mut manager: Signal<ManagerState>, mut overlays: Overlays) -> Element {
    let app = use_sidebar_app();
    let is_agent_ready = use_is_agent_ready(&app);
    let Some(column_id) = (overlays.first_message_of)() else {
        return rsx! {};
    };
    let state = manager.read();
    let Some(column) = state.drafts.get(&column_id) else {
        return rsx! {};
    };
    let (message, filter, condition) = (
        column.first_message.clone(),
        column.first_message_filter.clone(),
        column.first_message_condition.clone(),
    );
    let done = move |edit: FirstMessageEdit| {
        manager.write().update_column(&column_id, |column| {
            column.first_message = edit.message;
            column.first_message_filter = edit.filter;
            column.first_message_condition = edit.condition;
        });
        overlays.first_message_of.set(None);
    };
    rsx! {
        FirstMessageDialog {
            message,
            filter,
            condition,
            automation_agent_ready: is_agent_ready,
            onopenautomationsettings: move |()| open_automation_settings(&app),
            ondone: done,
            oncancel: move |()| overlays.first_message_of.set(None),
        }
    }
}

/// Asks for the name of a new profile, or for another one of the profile that shows.
#[component]
fn NamedProfile(
    mut manager: Signal<ManagerState>,
    mut naming: Signal<Option<ProfileNaming>>,
) -> Element {
    let Some(ProfileNaming { mode, value }) = naming() else {
        return rsx! {};
    };
    let state = manager.read();
    let renamed = state.active_profile_id.as_ref();
    let renamed = renamed.filter(|_| mode == ProfileNameMode::Rename);
    let others = state.profile_drafts.iter();
    let others = others.filter(|profile| Some(&profile.id) != renamed);
    let existing_names: Vec<String> = others.map(|profile| profile.name.clone()).collect();
    let copied = state.active_profile();
    let copied = copied.filter(|_| mode == ProfileNameMode::Duplicate);
    let source_name = copied.map_or_else(
        || t!("Default", context: "board profile"),
        |profile| profile.name.clone(),
    );
    let confirm = move |name: String| {
        if mode == ProfileNameMode::Rename {
            manager.write().rename_active_profile(&name);
        } else {
            let id = uuid::Uuid::new_v4().to_string();
            let is_copy = mode == ProfileNameMode::Duplicate;
            manager.write().add_profile(id, name, is_copy);
        }
        naming.set(None);
    };
    rsx! {
        ProfileNameDialog {
            mode,
            value,
            existing_names,
            source_name,
            onchange: move |value| {
                if let Some(naming) = &mut *naming.write() {
                    naming.value = value;
                }
            },
            onconfirm: confirm,
            oncancel: move |()| naming.set(None),
        }
    }
}
