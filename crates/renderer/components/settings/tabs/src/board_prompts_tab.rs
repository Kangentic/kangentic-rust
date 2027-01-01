//! The saved prompts of a project: `BoardPromptsTab.tsx`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;
use kangentic_i18n::{language, t};
use kangentic_shared_content::board::prompts::{
    BoardPrompt, BoardPromptTag, DEFAULT_BOARD_PROMPT_ICON, PROMPT_STARTERS,
    is_valid_board_prompt_content, removed_prompt_starters, resolve_board_prompts,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::templates::TaskTemplateContext;
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, BoardPromptFiles, BoardPromptInput,
    BoardPromptScope, Number, PromptStarterId,
};
use kangentic_ui_common::asking::go_on;
use kangentic_ui_common::controls::segmented_control::SegmentedControl;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::fields::template_text_field::TemplateTextField;
use kangentic_ui_common::fields::template_variable_picker::TemplateVariablePicker;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::marks::swimlane_icons::RegistryIcon;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::page::{self, use_element_ref, use_escape, use_outside_press};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{Direction, DragArea, DragEvent, DragId, SortableList};
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN, FEATHER, MESSAGE_SQUARE_TEXT, PLUS};
use kangentic_ui_settings_panel::app::{StatsAccountsApp, use_stats_accounts_app};
use kangentic_ui_settings_panel::settings::saved_item_copy_name::copy_name;
use kangentic_ui_settings_panel::settings::saved_list::{
    FOOTER_SECONDARY_CLASS, IconSquareButton, SavedItemRow, SavedItemTag, SavedListFooter,
};
use kangentic_ui_settings_panel::settings::settings_card::{CardTile, SettingsCard};
use kangentic_ui_stores::{Running, Shared};
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;

use crate::app::{SettingsTabsApp, use_settings_tabs_app};
use crate::fields::saved_item_name::SavedItemName;
use crate::fields::tile::{choice, tile};
use crate::kept_focus::use_kept_focus;
use crate::toast::failed_save;

/// Saves a change of the prompts of the project with this path, as the settings panel does.
pub type SavePrompt =
    Callback<(String, BoardPromptChange), Running<Option<BoardPromptChangeResult>>>;

/// The prompt that is open for a change.
#[derive(Debug, Clone, PartialEq)]
struct PromptDraft {
    prompt: BoardPromptInput,
    scope: BoardPromptScope,
    is_new: bool,
    error: Option<String>,
}

impl PromptDraft {
    fn of(prompt: &BoardPrompt) -> Self {
        Self {
            prompt: BoardPromptInput {
                id: prompt.id.clone(),
                name: prompt.name.clone(),
                body: prompt.body.clone(),
                icon: prompt.icon.clone(),
            },
            scope: prompt.file.unwrap_or(BoardPromptScope::Team),
            is_new: false,
            error: None,
        }
    }

    fn is_valid(&self) -> bool {
        is_valid_board_prompt_content(&self.prompt.name, &self.prompt.body)
    }
}

/// How saving a change went.
enum Sent {
    /// It never got there, which a toast says.
    Lost,
    Refused(String),
    Saved(BoardPromptFiles),
}

fn invalid_text() -> String {
    t!("Enter a name and a plain-text message.")
}

impl From<Option<BoardPromptChangeResult>> for Sent {
    fn from(result: Option<BoardPromptChangeResult>) -> Self {
        match result {
            None => Self::Lost,
            Some(BoardPromptChangeResult::Ok { files, .. }) => Self::Saved(files),
            Some(BoardPromptChangeResult::Invalid { .. }) => Self::Refused(invalid_text()),
            Some(BoardPromptChangeResult::DuplicateName { .. }) => {
                Self::Refused(t!("Another prompt already has this name."))
            }
            Some(BoardPromptChangeResult::Stale { .. }) => Self::Refused(t!(
                "This prompt changed elsewhere. Open it again to edit it."
            )),
        }
    }
}

type Resolved = Rc<Vec<BoardPrompt>>;

/// The order after a drag, until the list that was read back has it.
struct PendingOrder {
    ids: Vec<String>,
    basis: Resolved,
}

struct Held {
    files: Option<Shared<BoardPromptFiles>>,
    saved: Resolved,
    draft: Option<PromptDraft>,
    is_saving: bool,
    delete_target: Option<BoardPrompt>,
    pending_order: Option<PendingOrder>,
    /// The prompts that this tab made, which the list may not have yet.
    created: HashSet<String>,
    /// What was sent of each new prompt, so leaving a field again sends it no second time.
    sent: HashMap<String, (BoardPromptInput, Option<BoardPromptScope>)>,
}

type Turn = Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = ()>>>>;

/// Changes that are saved one after the other.
#[derive(Default)]
struct Turns {
    waiting: RefCell<VecDeque<Turn>>,
    is_busy: Cell<bool>,
}

struct EditorParts {
    held: RefCell<Held>,
    turns: Turns,
    project_path: String,
    onchange: SavePrompt,
    /// The tab is gone, and the panel that saves for it may be gone too.
    is_over: Cell<bool>,
    app: StatsAccountsApp,
    tabs: SettingsTabsApp,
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
    fn change<Given>(&self, change: impl FnOnce(&mut Held) -> Given) -> Given {
        let given = change(&mut self.0.held.borrow_mut());
        (self.0.redraw)();
        given
    }

    /// Takes the files that were read, and lets go of an order that they have, or that they overtook.
    fn follow(&self, files: Option<Shared<BoardPromptFiles>>) {
        let mut held = self.0.held.borrow_mut();
        if held.files != files {
            let saved = files
                .as_ref()
                .map(|files| resolve_board_prompts(files, language()));
            held.saved = Rc::new(saved.unwrap_or_default());
            held.files = files;
        }
        let Held {
            pending_order,
            saved,
            ..
        } = &mut *held;
        let is_landed = |order: &PendingOrder| {
            let has_it = saved.iter().map(|prompt| &prompt.id).eq(&order.ids);
            has_it || !Rc::ptr_eq(&order.basis, saved)
        };
        if pending_order.as_ref().is_some_and(is_landed) {
            *pending_order = None;
        }
    }

    fn draft(&self) -> Option<PromptDraft> {
        self.0.held.borrow().draft.clone()
    }

    /// The prompts in the order they show in.
    fn prompts(&self) -> Vec<BoardPrompt> {
        let held = self.0.held.borrow();
        let Some(order) = &held.pending_order else {
            return held.saved.to_vec();
        };
        let named = |id: &String| held.saved.iter().find(|prompt| prompt.id == *id).cloned();
        order.ids.iter().filter_map(named).collect()
    }

    async fn save(&self, change: BoardPromptChange) -> Option<BoardPromptChangeResult> {
        let path = self.0.project_path.clone();
        if !self.0.is_over.get() {
            return self.0.onchange.call((path, change)).await;
        }
        // `saveBoardPrompt` of `AppSettingsPanel.tsx`, whose component may be gone.
        let app = &self.0.app;
        let error = match app.window.apply_prompt_change(&path, &change).await {
            Ok(result) => return Some(result),
            Err(error) => error,
        };
        let toast = failed_save(app, &error);
        if app.configs.get().project_settings_path.as_ref() == Some(&path) {
            app.toasts.add_toast(toast);
        }
        None
    }

    /// Saves a change once those before it are saved. It is made then, because one before it can change what it is.
    fn send(
        &self,
        request: impl FnOnce(&Self) -> BoardPromptChange + 'static,
        then: impl FnOnce(&Self, Sent) + 'static,
    ) {
        let editor = self.clone();
        let turn: Turn = Box::new(move || {
            Box::pin(async move {
                editor.change(|held| held.is_saving = true);
                let change = request(&editor);
                let sent = editor.save(change).await.into();
                editor.change(|held| held.is_saving = false);
                then(&editor, sent);
            })
        });
        let turns = &self.0.turns;
        turns.waiting.borrow_mut().push_back(turn);
        if turns.is_busy.replace(true) {
            return;
        }
        let editor = self.clone();
        drop(go_on(async move {
            loop {
                let next = editor.0.turns.waiting.borrow_mut().pop_front();
                let Some(turn) = next else {
                    break;
                };
                turn().await;
            }
            editor.0.turns.is_busy.set(false);
        }));
    }

    /// Changes what is open, when that is still this prompt.
    fn change_draft(&self, id: &str, change: impl FnOnce(&mut PromptDraft)) {
        self.change(|held| {
            if let Some(draft) = held.draft.as_mut().filter(|draft| draft.prompt.id == id) {
                change(draft);
            }
        });
    }

    fn open(&self, draft: Option<PromptDraft>) {
        self.change(|held| held.draft = draft);
    }

    /// Shows what became of a save. Gives whether it was saved.
    fn settle(&self, id: &str, sent: Sent, was_new: bool) -> bool {
        match sent {
            Sent::Lost => false,
            Sent::Refused(reason) => {
                self.change_draft(id, |draft| draft.error = Some(reason));
                false
            }
            Sent::Saved(_) => {
                self.change_draft(id, |draft| {
                    draft.error = None;
                    draft.is_new = draft.is_new && !was_new;
                });
                true
            }
        }
    }

    /// Saves what is open. `done` hears whether nothing of it is left to save.
    fn commit(&self, scope: Option<BoardPromptScope>, done: impl FnOnce(&Self, bool) + 'static) {
        let Some(draft) = self.draft() else {
            return;
        };
        let id = draft.prompt.id.clone();
        let (before, is_created) = {
            let held = self.0.held.borrow();
            let before = held.saved.iter().find(|prompt| prompt.id == id).cloned();
            (before, held.created.contains(&id))
        };
        if draft.is_new || (before.is_none() && is_created) {
            if !draft.is_valid() {
                if draft.is_new {
                    let is_empty = js::trim(&draft.prompt.name).is_empty()
                        && js::trim(&draft.prompt.body).is_empty();
                    return done(self, is_empty);
                }
                self.settle(&id, Sent::Refused(invalid_text()), false);
                return done(self, false);
            }
            self.save_new(draft, scope, done);
            return;
        }
        let Some(before) = before else {
            return done(self, true);
        };
        if PromptDraft::of(&before).prompt == draft.prompt && scope.is_none() {
            return done(self, true);
        }
        if !draft.is_valid() {
            self.settle(&id, Sent::Refused(invalid_text()), false);
            return done(self, false);
        }
        let prompt = draft.prompt;
        self.send(
            move |_| BoardPromptChange::Update {
                prompt,
                scope,
                position: None,
            },
            move |editor, sent| {
                let is_saved = editor.settle(&id, sent, false);
                done(editor, is_saved);
            },
        );
    }

    /// Saves a prompt that is not in the list yet, which a save before this one may have made.
    fn save_new(
        &self,
        draft: PromptDraft,
        scope: Option<BoardPromptScope>,
        done: impl FnOnce(&Self, bool) + 'static,
    ) {
        let id = draft.prompt.id.clone();
        let content = (draft.prompt.clone(), scope);
        let is_sent = {
            let mut held = self.0.held.borrow_mut();
            let is_sent = held.sent.get(&id) == Some(&content);
            held.sent.insert(id.clone(), content);
            is_sent
        };
        if is_sent {
            return done(self, true);
        }
        let PromptDraft {
            prompt,
            scope: own_scope,
            ..
        } = draft;
        self.send(
            move |editor| {
                if editor.0.held.borrow().created.contains(&prompt.id) {
                    BoardPromptChange::Update {
                        prompt,
                        scope,
                        position: None,
                    }
                } else {
                    BoardPromptChange::Create {
                        prompt,
                        scope: scope.unwrap_or(own_scope),
                        position: None,
                    }
                }
            },
            move |editor, sent| {
                {
                    let mut held = editor.0.held.borrow_mut();
                    if matches!(sent, Sent::Saved(_)) {
                        held.created.insert(id.clone());
                    } else {
                        held.sent.remove(&id);
                    }
                }
                let is_saved = editor.settle(&id, sent, true);
                done(editor, is_saved);
            },
        );
    }

    /// Saves what is open, and shows only what went wrong.
    fn leave(&self) {
        self.commit(None, |_, _| {});
    }

    /// Opens a row, or closes the open one once it is saved.
    fn toggle(&self, prompt: &BoardPrompt) {
        let is_open = self
            .draft()
            .is_some_and(|draft| draft.prompt.id == prompt.id);
        if !is_open {
            self.leave();
            self.open(Some(PromptDraft::of(prompt)));
            return;
        }
        let id = prompt.id.clone();
        self.commit(None, move |editor, is_done| {
            if is_done && editor.draft().is_some_and(|draft| draft.prompt.id == id) {
                editor.open(None);
            }
        });
    }

    fn edit(&self, edit: impl FnOnce(&mut BoardPromptInput)) {
        self.change(|held| {
            if let Some(draft) = &mut held.draft {
                edit(&mut draft.prompt);
                draft.error = None;
            }
        });
    }

    fn set_scope(&self, scope: BoardPromptScope) {
        let is_new = self.change(|held| {
            held.draft.as_mut().map(|draft| {
                draft.scope = scope;
                draft.is_new
            })
        });
        if is_new == Some(false) {
            self.commit(Some(scope), |_, _| {});
        }
    }

    fn set_icon(&self, icon: String) {
        self.change(|held| {
            if let Some(draft) = &mut held.draft {
                draft.prompt.icon = icon;
            }
        });
        self.leave();
    }

    fn start_new(&self) {
        self.leave();
        self.open(Some(PromptDraft {
            prompt: BoardPromptInput {
                id: self.0.tabs.ids.new_id(),
                name: String::new(),
                body: String::new(),
                icon: DEFAULT_BOARD_PROMPT_ICON.to_owned(),
            },
            scope: BoardPromptScope::Team,
            is_new: true,
            error: None,
        }));
    }

    fn duplicate(&self, source: &BoardPrompt, index: usize) {
        let names = {
            let held = self.0.held.borrow();
            let names = held.saved.iter().map(|prompt| prompt.name.clone());
            names.collect::<Vec<_>>()
        };
        let suffix = t!("copy", context: "duplicated prompt name");
        let prompt = BoardPromptInput {
            id: self.0.tabs.ids.new_id(),
            name: copy_name(&source.name, &names, &suffix),
            body: source.body.clone(),
            icon: source.icon.clone(),
        };
        let scope = source.file.unwrap_or(BoardPromptScope::Team);
        let copy = prompt.clone();
        // Counted from 1, after its source.
        let position = Some(Number::from(i64::try_from(index + 2).unwrap_or(i64::MAX)));
        self.send(
            move |_| BoardPromptChange::Create {
                prompt: copy,
                scope,
                position,
            },
            move |editor, sent| {
                if matches!(sent, Sent::Saved(_)) {
                    editor.change(|held| {
                        held.created.insert(prompt.id.clone());
                        held.draft = Some(PromptDraft {
                            prompt,
                            scope,
                            is_new: false,
                            error: None,
                        });
                    });
                }
            },
        );
    }

    /// Takes a prompt off the list. `Presets` brings a starter back, and it asks first about one of the user's own.
    fn remove(&self, prompt: &BoardPrompt) {
        if prompt.starter_id.is_some() {
            self.delete(prompt.id.clone());
        } else {
            self.ask_to_delete(Some(prompt.clone()));
        }
    }

    fn ask_to_delete(&self, prompt: Option<BoardPrompt>) {
        self.change(|held| held.delete_target = prompt);
    }

    fn delete(&self, id: String) {
        self.change(|held| {
            held.delete_target = None;
            held.draft.take_if(|draft| draft.prompt.id == id);
        });
        self.send(move |_| BoardPromptChange::Delete { id }, |_, _| {});
    }

    fn add_starter(&self, starter: PromptStarterId) {
        let starter_id = starter.into();
        self.send(
            move |_| BoardPromptChange::AddStarter { starter_id },
            |_, _| {},
        );
    }

    fn drop_row(&self, event: &DragEvent) {
        let ids: Vec<String> = self.prompts().into_iter().map(|prompt| prompt.id).collect();
        let place = |id: &DragId| ids.iter().position(|own| **own == **id);
        let over = event.over.as_ref().and_then(|over| place(&over.id));
        let Some((from, to)) = place(&event.active.id)
            .zip(over)
            .filter(|(from, to)| from != to)
        else {
            return;
        };
        let ids = array_move(&ids, from, to);
        let basis = self.change(|held| {
            let basis = held.saved.clone();
            held.pending_order = Some(PendingOrder {
                ids: ids.clone(),
                basis: basis.clone(),
            });
            basis
        });
        self.send(
            move |_| BoardPromptChange::Reorder { ids },
            move |editor, sent| {
                editor.change(|held| {
                    let is_it = |order: &mut PendingOrder| Rc::ptr_eq(&order.basis, &basis);
                    let Some(mut order) = held.pending_order.take_if(is_it) else {
                        return;
                    };
                    if let Sent::Saved(files) = sent {
                        let landed = resolve_board_prompts(&files, language()).into_iter();
                        order.ids = landed.map(|prompt| prompt.id).collect();
                        held.pending_order = Some(order);
                    }
                });
            },
        );
    }
}

#[component]
fn PromptEditor(draft: PromptDraft, editor: Editor) -> Element {
    let insert = use_hook(|| CopyValue::new(None::<Callback<String>>));
    let PromptDraft {
        prompt,
        scope,
        is_new,
        error,
    } = draft;
    let (picks_icon, names, leaves_name) = (editor.clone(), editor.clone(), editor.clone());
    let (types, leaves_body, moves) = (editor.clone(), editor.clone(), editor);
    rsx! {
        div { class: "flex items-end gap-2",
            IconSquareButton {
                glyph: rsx! {
                    RegistryIcon { name: prompt.icon.clone(), fallback: MESSAGE_SQUARE_TEXT, size: 15.0 }
                },
                selected_icon: prompt.icon,
                onselect: move |icon| picks_icon.set_icon(icon),
                test_id: "board-prompt-icon",
            }
            SavedItemName {
                label: t!("Name"),
                value: prompt.name,
                is_new,
                test_id: "board-prompt-name",
                onedit: move |name| names.edit(|prompt| prompt.name = name),
                onleave: move |()| leaves_name.leave(),
            }
        }
        div { class: "text-xs text-fg-muted",
            {t!("Message")}
            div { class: "mt-1 flex",
                div { class: "min-w-0 flex-1",
                    TemplateTextField {
                        value: prompt.body,
                        onchange: move |body| types.edit(|prompt| prompt.body = body),
                        onblur: move |()| leaves_body.leave(),
                        context: TaskTemplateContext::Spawn,
                        test_id: "board-prompt-body",
                        aria_label: t!("Message"),
                        rows: 5,
                        insert,
                        joined_right: true,
                    }
                }
                TemplateVariablePicker {
                    context: TaskTemplateContext::Spawn,
                    test_id: "board-prompt-variable",
                    oninsert: move |chip| {
                        if let Some(insert) = insert() {
                            insert.call(chip);
                        }
                    },
                }
            }
        }
        SegmentedControl::<BoardPromptScope> {
            options: vec![
                choice(
                    BoardPromptScope::Team,
                    t!("Team", context: "saved item scope"),
                    Some(t!("Shared with the team in kangentic.json")),
                ),
                choice(
                    BoardPromptScope::Personal,
                    t!("Personal", context: "saved item scope"),
                    Some(t!("Only yours, in kangentic.local.json")),
                ),
            ],
            value: scope,
            onchange: move |scope| moves.set_scope(scope),
            aria_label: t!("Scope"),
            test_id: "board-prompt-scope",
            quiet: true,
            full_width: true,
        }
        if let Some(error) = error {
            p { role: "alert", "data-testid": "board-prompt-error", class: "text-sm text-danger", {error} }
        }
    }
}

/// The starters, with a check at each that is in the list.
#[component]
fn PresetsMenu(
    removed: Vec<PromptStarterId>,
    disabled: bool,
    onadd: EventHandler<PromptStarterId>,
) -> Element {
    let mut open = use_signal(|| false);
    let (trigger, menu) = (use_element_ref(), use_element_ref());
    let options = PopoverOptions {
        match_trigger_width: true,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&trigger, &menu, open(), options);
    use_outside_press(open(), [&trigger, &menu], move || open.set(false));
    use_escape(open(), {
        let trigger = trigger.clone();
        move |event| {
            event.stop_propagation();
            open.set(false);
            if let Some(trigger) = trigger.get() {
                page::focus(&trigger);
            }
        }
    });
    let starters = PROMPT_STARTERS.map(|starter| {
        let is_listed = !removed.contains(&starter.id);
        let id = starter.id.as_str();
        rsx! {
            button {
                key: "{id}",
                r#type: "button",
                "data-testid": "board-prompt-preset-{id}",
                "data-listed": "{is_listed}",
                aria_disabled: "{is_listed}",
                onclick: move |_| {
                    if !is_listed {
                        onadd.call(starter.id);
                        open.set(false);
                    }
                },
                class: if is_listed {
                    "flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs transition-colors cursor-default text-fg-muted"
                } else {
                    "flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs transition-colors cursor-pointer text-fg-tertiary hover:bg-surface-hover hover:text-fg"
                },
                RegistryIcon {
                    name: starter.icon.to_owned(),
                    fallback: MESSAGE_SQUARE_TEXT,
                    size: 14.0,
                    class: "shrink-0",
                }
                span { class: "min-w-0 flex-1 truncate", {starter.name.show()} }
                if is_listed {
                    Icon { icon: CHECK, size: 13.0, class: "shrink-0 text-accent" }
                }
            }
        }
    });
    rsx! {
        button {
            onmounted: move |event| trigger.keep(&event),
            r#type: "button",
            "data-testid": "board-prompt-presets",
            aria_expanded: "{open()}",
            disabled,
            onclick: move |_| open.toggle(),
            class: FOOTER_SECONDARY_CLASS,
            {t!("Presets")}
            Icon { icon: CHEVRON_DOWN, size: 12.0 }
        }
        OverlayPopover {
            open: open(),
            popover: menu,
            portal: true,
            transform_origin: placement.center_origin(),
            class: "fixed z-[2147483646] max-h-[320px] overflow-y-auto rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl",
            "data-testid": "board-prompt-presets-menu",
            {starters.into_iter()}
        }
    }
}

const fn tag_of(tag: BoardPromptTag) -> SavedItemTag {
    match tag {
        BoardPromptTag::BuiltIn => SavedItemTag::BuiltIn,
        BoardPromptTag::Team => SavedItemTag::Team,
        BoardPromptTag::Personal => SavedItemTag::Personal,
    }
}

#[component]
pub fn BoardPromptsTab(project_path: String, onchange: SavePrompt) -> Element {
    let app = use_stats_accounts_app();
    let tabs = use_settings_tabs_app();
    let files = tabs.open.use_project_board_prompt_files(&project_path);
    let redraw = use_hook(schedule_update);
    // Another project starts a new tab, so the path stays the same.
    let editor = use_hook(|| {
        Editor(Rc::new(EditorParts {
            held: RefCell::new(Held {
                files: None,
                saved: Rc::default(),
                draft: None,
                is_saving: false,
                delete_target: None,
                pending_order: None,
                created: HashSet::new(),
                sent: HashMap::new(),
            }),
            turns: Turns::default(),
            project_path,
            onchange,
            is_over: Cell::default(),
            app,
            tabs,
            redraw,
        }))
    });
    editor.follow(files.clone());
    // Taking a field that has the keyboard away tells nobody that it was left.
    use_drop({
        let editor = editor.clone();
        move || {
            editor.leave();
            editor.0.is_over.set(true);
        }
    });
    let draft = editor.draft();
    let prompts = editor.prompts();
    let (is_saving, delete_target) = {
        let held = editor.0.held.borrow();
        (held.is_saving, held.delete_target.clone())
    };
    let is_open = |prompt: &BoardPrompt| {
        draft
            .as_ref()
            .is_some_and(|draft| draft.prompt.id == prompt.id)
    };
    let is_listed = prompts.iter().any(is_open);
    let draw_editor = || {
        let draft = draft.clone();
        rsx! {
            for draft in draft {
                PromptEditor { key: "{draft.prompt.id}", draft: draft.clone(), editor: editor.clone() }
            }
        }
    };
    let new_editor = (draft.is_some() && !is_listed).then(draw_editor);
    let items: Vec<DragId> = prompts
        .iter()
        .map(|prompt| prompt.id.as_str().into())
        .collect();
    use_kept_focus(&items);
    // The two files can hold one id each.
    let keys = unique_keys(prompts.iter().map(|prompt| prompt.id.as_str()));
    let rows: Vec<Element> = prompts
        .iter()
        .zip(keys)
        .enumerate()
        .map(|(index, (prompt, key))| {
            let is_open = is_open(prompt);
            let (toggles, copies, removes) = (editor.clone(), editor.clone(), editor.clone());
            let (toggled, copied, removed) = (prompt.clone(), prompt.clone(), prompt.clone());
            rsx! {
                SavedItemRow {
                    key: "{key}",
                    sortable_id: prompt.id.clone(),
                    name: prompt.name.clone(),
                    glyph: rsx! {
                        RegistryIcon {
                            name: prompt.icon.clone(),
                            fallback: MESSAGE_SQUARE_TEXT,
                            size: 15.0,
                            class: "shrink-0 text-fg-muted",
                        }
                    },
                    tag: tag_of(prompt.tag),
                    open: is_open,
                    disabled: is_saving,
                    ontoggle: move |()| toggles.toggle(&toggled),
                    onduplicate: move |()| copies.duplicate(&copied, index),
                    onremove: move |()| removes.remove(&removed),
                    test_id_prefix: "board-prompt",
                    test_id_suffix: prompt.id.clone(),
                    if is_open {
                        {draw_editor()}
                    }
                }
            }
        })
        .collect();
    let removed = files.as_ref().map(|files| removed_prompt_starters(files));
    let removed = removed.unwrap_or_default();
    let is_waiting = is_saving || files.is_none();
    let (drops, adds, picks) = (editor.clone(), editor.clone(), editor.clone());
    let card = tile!(SettingsCard, "boardPrompts", {
        icon: rsx! { Icon { icon: FEATHER, size: 15.0 } },
        DragArea {
            collision: |input| closest_center(&input),
            press_distance: DRAG_START_DISTANCE_PX,
            on_end: move |event: DragEvent| drops.drop_row(&event),
            SortableList { items, direction: Direction::Vertical, {rows.into_iter()} }
        }
        if let Some(new_editor) = new_editor {
            CardTile { test_id: "board-prompt-editor-new", class: "flex flex-col gap-3", {new_editor} }
        }
        SavedListFooter {
            add_label: t!("Add prompt"),
            add_icon: rsx! { Icon { icon: PLUS, size: 13.0 } },
            onadd: move |()| adds.start_new(),
            add_test_id: "board-prompt-new",
            disabled: is_waiting,
            secondary: rsx! {
                PresetsMenu { removed, disabled: is_waiting, onadd: move |starter| picks.add_starter(starter) }
            },
        }
    });
    rsx! {
        {card}
        if let Some(target) = delete_target {
            ConfirmDialog {
                title: t!("Remove prompt"),
                message: t!(
                    "Remove {deleteTargetName}? This can't be undone.",
                    deleteTargetName = &target.name
                ),
                confirm_label: t!("Remove"),
                variant: ConfirmVariant::Danger,
                test_id: "board-prompt-delete-confirm",
                onconfirm: {
                    let editor = editor.clone();
                    move |_| editor.delete(target.id.clone())
                },
                oncancel: move |()| editor.ask_to_delete(None),
            }
        }
    }
}
