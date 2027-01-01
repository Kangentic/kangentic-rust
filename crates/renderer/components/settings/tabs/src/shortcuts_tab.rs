//! The commands of the task window's header and menu: `ShortcutsTab.tsx`.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BoardConfigGetShortcutsResultItem as SavedShortcut,
    BoardConfigGetShortcutsResultItemSource as Source, BoardConfigSetShortcutsTarget as Target,
    ShortcutConfig,
};
use kangentic_ui_common::asking::{ask, go_on};
use kangentic_ui_common::controls::segmented_control::SegmentedControl;
use kangentic_ui_common::fields::template_text_field::TemplateTextField;
use kangentic_ui_common::fields::template_variable_picker::TemplateVariablePicker;
use kangentic_ui_common::marks::swimlane_icons::ShortcutGlyph;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{Direction, DragArea, DragEvent, DragId, SortableList};
use kangentic_ui_kit::icon::{HAMMER, PLUS};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::saved_item_copy_name::copy_name;
use kangentic_ui_settings_panel::settings::saved_list::{
    IconSquareButton, SavedItemRow, SavedItemTag, SavedListFooter,
};
use kangentic_ui_settings_panel::settings::settings_card::SettingsCard;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;
use kangentic_ui_utils_text::tasks::template_vars::SHORTCUT_TEMPLATE_VARS;
use kangentic_window_api::messages::board_config::SetShortcuts;

use crate::app::{SettingsTabsApp, use_settings_tabs_app};
use crate::fields::saved_item_name::SavedItemName;
use crate::fields::tile::{choice, glyph, ids};
use crate::kept_focus::use_kept_focus;
use crate::toast::failure_toast;

const COMMAND_EXAMPLE: &str = r#"code "{{cwd}}""#;

/// A shortcut of the list, which has an id even when the file has none for it.
#[derive(Debug, Clone, PartialEq)]
struct Shortcut {
    id: String,
    label: String,
    icon: Option<String>,
    command: String,
    source: Source,
}

impl Shortcut {
    fn is_complete(&self) -> bool {
        !js::trim(&self.label).is_empty() && !js::trim(&self.command).is_empty()
    }

    fn to_config(&self) -> ShortcutConfig {
        ShortcutConfig {
            id: Some(self.id.clone()),
            label: self.label.clone(),
            icon: self.icon.clone(),
            command: self.command.clone(),
        }
    }
}

/// The shortcut that is open for a change.
#[derive(Debug, Clone, PartialEq)]
struct Draft {
    shortcut: Shortcut,
    /// Not in the list yet.
    is_new: bool,
    /// It could not be saved, because something is missing.
    is_refused: bool,
}

impl Draft {
    fn of(shortcut: Shortcut, is_new: bool) -> Self {
        Self {
            shortcut,
            is_new,
            is_refused: false,
        }
    }

    fn is_untouched(&self) -> bool {
        js::trim(&self.shortcut.label).is_empty() && js::trim(&self.shortcut.command).is_empty()
    }
}

/// The rows of a list, each with an id of its own. Someone may have written the file by hand.
fn rows_of(shortcuts: &[SavedShortcut], new_id: impl Fn() -> String) -> Vec<Shortcut> {
    let mut taken = HashSet::new();
    let rows = shortcuts.iter().map(|shortcut| {
        let own = shortcut.id.clone();
        let own = own.filter(|id| !id.is_empty() && !taken.contains(id));
        let id = own.unwrap_or_else(&new_id);
        taken.insert(id.clone());
        Shortcut {
            id,
            label: shortcut.label.clone(),
            icon: shortcut.icon.clone(),
            command: shortcut.command.clone(),
            source: shortcut.source,
        }
    });
    rows.collect()
}

/// The list with one more: at the end of those from the same file, the team's before the user's own.
fn with_added(shortcuts: &[Shortcut], added: Shortcut) -> Vec<Shortcut> {
    let place = match added.source {
        Source::Local => shortcuts.len(),
        Source::Team => {
            let last = shortcuts
                .iter()
                .rposition(|shortcut| shortcut.source == Source::Team);
            last.map_or(0, |last| last + 1)
        }
    };
    let mut next = shortcuts.to_vec();
    next.insert(place, added);
    next
}

fn count_of(shortcuts: &[SavedShortcut], source: Source) -> usize {
    let from_it = shortcuts
        .iter()
        .filter(|shortcut| shortcut.source == source);
    from_it.count()
}

const fn target_of(source: Source) -> Target {
    match source {
        Source::Team => Target::Team,
        Source::Local => Target::Local,
    }
}

/// A list to write, and what the files held when it was made.
struct Save {
    rows: Vec<Shortcut>,
    saved: Shared<Vec<SavedShortcut>>,
}

struct Held {
    copied: Shared<Vec<SavedShortcut>>,
    rows: Vec<Shortcut>,
    draft: Option<Draft>,
    /// The files that this tab wrote to.
    written: Vec<Source>,
    is_save_failed: bool,
    waiting: VecDeque<Save>,
    is_saving: bool,
}

struct EditorParts {
    held: RefCell<Held>,
    core: Core,
    tabs: SettingsTabsApp,
    toasts: Toasts,
    redraw: Arc<dyn Fn() + Send + Sync>,
}

/// The list and what is open in it.
#[derive(Clone)]
struct Editor(Rc<EditorParts>);

impl PartialEq for Editor {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Editor {
    fn new(
        shortcuts: Shared<Vec<SavedShortcut>>,
        core: Core,
        tabs: SettingsTabsApp,
        toasts: Toasts,
        redraw: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let held = Held {
            rows: rows_of(&shortcuts, || tabs.ids.new_id()),
            copied: shortcuts,
            draft: None,
            written: Vec::new(),
            is_save_failed: false,
            waiting: VecDeque::new(),
            is_saving: false,
        };
        Self(Rc::new(EditorParts {
            held: RefCell::new(held),
            core,
            tabs,
            toasts,
            redraw,
        }))
    }

    fn change<Given>(&self, change: impl FnOnce(&mut Held) -> Given) -> Given {
        let given = change(&mut self.0.held.borrow_mut());
        (self.0.redraw)();
        given
    }

    fn new_id(&self) -> String {
        self.0.tabs.ids.new_id()
    }

    /// Takes a list that was read again.
    fn follow(&self, shortcuts: &Shared<Vec<SavedShortcut>>) {
        let mut held = self.0.held.borrow_mut();
        if held.copied != *shortcuts {
            held.copied = shortcuts.clone();
            held.rows = rows_of(shortcuts, || self.new_id());
        }
    }

    fn draft(&self) -> Option<Draft> {
        self.0.held.borrow().draft.clone()
    }

    /// The rows as they show, with a new one in its place.
    fn shown(&self) -> Vec<Shortcut> {
        let held = self.0.held.borrow();
        match &held.draft {
            Some(draft) if draft.is_new => with_added(&held.rows, draft.shortcut.clone()),
            _ => held.rows.clone(),
        }
    }

    async fn write_list(&self, save: &Save) -> Result<(), CaughtError> {
        let list_for = |source: Source| -> Vec<ShortcutConfig> {
            let rows = save.rows.iter().filter(|row| row.source == source);
            rows.map(Shortcut::to_config).collect()
        };
        // The file that gains one goes first, so a shortcut that moves is never in neither.
        let gains_own = list_for(Source::Local).len() > count_of(&save.saved, Source::Local);
        let sources = if gains_own {
            [Source::Local, Source::Team]
        } else {
            [Source::Team, Source::Local]
        };
        for source in sources {
            let actions = list_for(source);
            {
                let mut held = self.0.held.borrow_mut();
                let is_written = held.written.contains(&source);
                if actions.is_empty() && count_of(&save.saved, source) == 0 && !is_written {
                    continue;
                }
                if !is_written {
                    held.written.push(source);
                }
            }
            let target = target_of(source);
            ask(&self.0.core, SetShortcuts { actions, target }).await?;
        }
        Ok(())
    }

    /// Writes one list after the other, and reads the files again once none is left.
    async fn write_waiting(self) {
        loop {
            let next = self.0.held.borrow_mut().waiting.pop_front();
            let Some(save) = next else {
                break;
            };
            let result = self.write_list(&save).await;
            self.0.held.borrow_mut().is_save_failed = result.is_err();
            if let Err(error) = result {
                let toast = failure_toast(t!("Couldn't save shortcuts"), &error);
                self.0.toasts.add_toast(toast);
            }
        }
        self.0.held.borrow_mut().is_saving = false;
        drop(self.0.tabs.board.load_shortcuts());
    }

    fn save(&self, rows: Vec<Shortcut>) {
        let saved = self.0.tabs.board.get().shortcuts.clone();
        let is_saving = {
            let mut held = self.0.held.borrow_mut();
            held.waiting.push_back(Save { rows, saved });
            std::mem::replace(&mut held.is_saving, true)
        };
        if !is_saving {
            drop(go_on(self.clone().write_waiting()));
        }
    }

    /// Shows a new list and writes it.
    fn put(&self, rows: Vec<Shortcut>) {
        self.change(|held| held.rows.clone_from(&rows));
        self.save(rows);
    }

    /// Saves what is open. `false` when it is not complete.
    fn commit(&self) -> bool {
        let Some(Draft {
            shortcut, is_new, ..
        }) = self.draft()
        else {
            return true;
        };
        let (rows, is_save_failed) = {
            let held = self.0.held.borrow();
            (held.rows.clone(), held.is_save_failed)
        };
        if !is_new {
            let Some(before) = rows.iter().find(|row| row.id == shortcut.id) else {
                return true;
            };
            if *before == shortcut && !is_save_failed {
                return true;
            }
        }
        if !shortcut.is_complete() {
            if !is_new {
                self.refuse();
            }
            return false;
        }
        let next = if is_new {
            with_added(&rows, shortcut)
        } else {
            let mut next = rows;
            if let Some(row) = next.iter_mut().find(|row| row.id == shortcut.id) {
                *row = shortcut;
            }
            next
        };
        self.change(|held| {
            if let Some(draft) = &mut held.draft {
                draft.is_new = false;
                draft.is_refused = false;
            }
        });
        self.put(next);
        true
    }

    fn refuse(&self) {
        self.change(|held| {
            if let Some(draft) = &mut held.draft {
                draft.is_refused = true;
            }
        });
    }

    fn open(&self, draft: Option<Draft>) {
        self.change(|held| held.draft = draft);
    }

    /// Opens a row, or closes the open one once it can be saved.
    fn toggle(&self, shortcut: Shortcut) {
        match self.draft() {
            Some(draft) if draft.shortcut.id == shortcut.id => {
                if (draft.is_new && draft.is_untouched()) || self.commit() {
                    self.open(None);
                } else {
                    self.refuse();
                }
            }
            _ => {
                self.commit();
                self.open(Some(Draft::of(shortcut, false)));
            }
        }
    }

    fn edit(&self, edit: impl FnOnce(&mut Shortcut)) {
        self.change(|held| {
            if let Some(draft) = &mut held.draft {
                edit(&mut draft.shortcut);
                draft.is_refused = false;
            }
        });
    }

    /// For a choice, which is saved at once. A row that was refused says so until it is complete.
    fn edit_and_commit(&self, edit: impl FnOnce(&mut Shortcut)) {
        self.change(|held| {
            if let Some(draft) = &mut held.draft {
                edit(&mut draft.shortcut);
            }
        });
        self.commit();
    }

    fn start_new(&self) {
        let draft = self.draft();
        if let Some(draft) = draft.filter(|draft| draft.is_new && !draft.shortcut.is_complete()) {
            // Another id draws the row anew, which gives its first field the keyboard.
            let shortcut = Shortcut {
                id: self.new_id(),
                ..draft.shortcut
            };
            self.open(Some(Draft::of(shortcut, true)));
            return;
        }
        self.commit();
        let shortcut = Shortcut {
            id: self.new_id(),
            label: String::new(),
            icon: Some("hammer".to_owned()),
            command: String::new(),
            source: Source::Team,
        };
        self.open(Some(Draft::of(shortcut, true)));
    }

    fn duplicate(&self, source: &Shortcut) {
        let mut rows = self.0.held.borrow().rows.clone();
        let labels: Vec<String> = rows.iter().map(|row| row.label.clone()).collect();
        let suffix = t!("copy", context: "duplicated shortcut name");
        let copy = Shortcut {
            id: self.new_id(),
            label: copy_name(&source.label, &labels, &suffix),
            ..source.clone()
        };
        if !copy.is_complete() {
            self.open(Some(Draft::of(copy, true)));
            return;
        }
        let place = rows.iter().position(|row| row.id == source.id);
        rows.insert(place.map_or(0, |place| place + 1), copy.clone());
        self.open(Some(Draft::of(copy, false)));
        self.put(rows);
    }

    fn remove(&self, id: &str) {
        if let Some(draft) = self.draft().filter(|draft| draft.shortcut.id == id) {
            self.open(None);
            if draft.is_new {
                return;
            }
        }
        let mut rows = self.0.held.borrow().rows.clone();
        rows.retain(|row| row.id != id);
        self.put(rows);
    }

    fn drop_row(&self, event: &DragEvent) {
        let rows = self.0.held.borrow().rows.clone();
        let place = |id: &DragId| rows.iter().position(|row| *row.id == **id);
        let over = event.over.as_ref().and_then(|over| place(&over.id));
        if let Some((from, to)) = place(&event.active.id).zip(over)
            && from != to
        {
            self.put(array_move(&rows, from, to));
        }
    }
}

#[component]
fn SortableActionItem(
    action: Shortcut,
    is_editing: bool,
    is_new: bool,
    refused: bool,
    editor: Editor,
    /// The row as it is in the list, whatever is typed in it.
    saved: Shortcut,
) -> Element {
    let insert = use_hook(|| CopyValue::new(None::<Callback<String>>));
    let tag = match action.source {
        Source::Local => SavedItemTag::Personal,
        Source::Team => SavedItemTag::Team,
    };
    let id = action.id.clone();
    let on_toggle = {
        let (editor, saved) = (editor.clone(), saved.clone());
        move |()| editor.toggle(saved.clone())
    };
    let on_duplicate = {
        let editor = editor.clone();
        move |()| editor.duplicate(&saved)
    };
    let on_remove = {
        let (editor, id) = (editor.clone(), id.clone());
        move |()| editor.remove(&id)
    };
    let (picks_icon, names, leaves_name) = (editor.clone(), editor.clone(), editor.clone());
    let (types, leaves_command, moves) = (editor.clone(), editor.clone(), editor);
    let variables = SHORTCUT_TEMPLATE_VARS.map(Into::into).to_vec();
    rsx! {
        SavedItemRow {
            sortable_id: id.clone(),
            name: action.label.clone(),
            name_placeholder: if is_new { t!("New shortcut") } else { String::new() },
            glyph: rsx! {
                ShortcutGlyph { name: action.icon.clone(), size: 15.0, class: "shrink-0 text-fg-muted" }
            },
            tag,
            open: is_editing,
            unsaved: is_new,
            ontoggle: on_toggle,
            onduplicate: on_duplicate,
            onremove: on_remove,
            test_id_prefix: "shortcut",
            test_id_suffix: id,
            div { class: "flex items-end gap-2",
                IconSquareButton {
                    glyph: rsx! {
                        ShortcutGlyph { name: action.icon.clone(), size: 15.0, stroke_width: 1.75 }
                    },
                    selected_icon: action.icon.clone().unwrap_or_else(|| "hammer".to_owned()),
                    onselect: move |icon| picks_icon.edit_and_commit(|shortcut| shortcut.icon = Some(icon)),
                    test_id: "shortcut-icon",
                }
                SavedItemName {
                    label: t!("Label", context: "noun"),
                    value: action.label,
                    is_new,
                    test_id: "shortcut-label",
                    onedit: move |label| names.edit(|shortcut| shortcut.label = label),
                    onleave: move |()| {
                        leaves_name.commit();
                    },
                }
            }
            div { class: "text-xs text-fg-muted",
                {t!("Command", context: "noun")}
                div { class: "mt-1 flex",
                    div { class: "min-w-0 flex-1",
                        TemplateTextField {
                            value: action.command,
                            onchange: move |command| types.edit(|shortcut| shortcut.command = command),
                            onblur: move |()| {
                                leaves_command.commit();
                            },
                            variables: Vec::clone(&variables),
                            mono: true,
                            single_line: true,
                            placeholder: COMMAND_EXAMPLE,
                            aria_label: t!("Command", context: "noun"),
                            test_id: "shortcut-command",
                            insert,
                            joined_right: true,
                        }
                    }
                    TemplateVariablePicker {
                        variables,
                        test_id: "shortcut-variable",
                        oninsert: move |chip| {
                            if let Some(insert) = insert() {
                                insert.call(chip);
                            }
                        },
                    }
                }
            }
            SegmentedControl::<Source> {
                options: vec![
                    choice(
                        Source::Team,
                        t!("Team", context: "saved item scope"),
                        Some(t!("Shared with the team in kangentic.json")),
                    ),
                    choice(
                        Source::Local,
                        t!("Personal", context: "saved item scope"),
                        Some(t!("Only yours, in kangentic.local.json")),
                    ),
                ],
                value: action.source,
                onchange: move |source| moves.edit_and_commit(|shortcut| shortcut.source = source),
                aria_label: t!("Scope"),
                test_id: "shortcut-scope",
                quiet: true,
                full_width: true,
            }
            if refused {
                p { role: "alert", "data-testid": "shortcut-error", class: "text-sm text-danger",
                    {t!("Enter a label and a command.")}
                }
            }
        }
    }
}

#[component]
pub fn ShortcutsTab() -> Element {
    let app = use_stats_accounts_app();
    let tabs = use_settings_tabs_app();
    let core = use_core();
    let shortcuts = use_store(tabs.board.store(), |board| board.shortcuts.clone());
    let redraw = use_hook(schedule_update);
    let editor =
        use_hook(|| Editor::new(shortcuts.clone(), core, tabs, app.toasts.clone(), redraw));
    editor.follow(&shortcuts);
    // Taking a field that has the keyboard away tells nobody that it was left.
    use_drop({
        let editor = editor.clone();
        move || {
            editor.commit();
        }
    });
    let draft = editor.draft();
    let shown = editor.shown();
    // A new one is not in the list, so nothing can be dropped on it.
    let is_listed = |row: &&Shortcut| {
        !draft
            .as_ref()
            .is_some_and(|draft| draft.is_new && draft.shortcut.id == row.id)
    };
    let items = shown.iter().filter(is_listed);
    let items: Vec<DragId> = items.map(|row| row.id.as_str().into()).collect();
    let order: Vec<DragId> = shown.iter().map(|row| row.id.as_str().into()).collect();
    use_kept_focus(&order);
    let rows: Vec<Element> = shown
        .iter()
        .map(|row| {
            let open = draft.as_ref().filter(|draft| draft.shortcut.id == row.id);
            let action = open.map_or_else(|| row.clone(), |draft| draft.shortcut.clone());
            rsx! {
                SortableActionItem {
                    key: "{row.id}",
                    action,
                    is_editing: open.is_some(),
                    is_new: open.is_some_and(|draft| draft.is_new),
                    refused: open.is_some_and(|draft| draft.is_refused),
                    editor: editor.clone(),
                    saved: row.clone(),
                }
            }
        })
        .collect();
    let drops = editor.clone();
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(HAMMER),
                label: t!("Shortcuts"),
                description: t!("Custom commands in the task window's header and menu."),
                search_ids: ids(["shortcuts"]),
                DragArea {
                    collision: |input| closest_center(&input),
                    press_distance: DRAG_START_DISTANCE_PX,
                    on_end: move |event: DragEvent| drops.drop_row(&event),
                    SortableList { items, direction: Direction::Vertical, {rows.into_iter()} }
                }
                SavedListFooter {
                    add_label: t!("Add shortcut"),
                    add_icon: rsx! {
                        Icon { icon: PLUS, size: 13.0 }
                    },
                    onadd: move |()| editor.start_new(),
                    add_test_id: "add-shortcut",
                }
            }
        }
    }
}
