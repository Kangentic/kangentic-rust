//! The menu of files and folders that opens at an `@` in a description field.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{queue_effect, use_hook};
use kangentic_i18n::{Message, msg};
use kangentic_shared_types::{ProjectSearchEntriesInput, ProjectSearchEntriesResult, ProjectSearchEntry};
use kangentic_ui_helpers_board::description_mentions::{
    DescriptionMentionTrigger, detect_description_mention_trigger,
    extend_description_mention_range_for_trailing_space, replace_description_range,
};
use kangentic_ui_helpers_board::keybindings::ComboEvent;
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_helpers_text::page::{Frames, Timers};
use kangentic_ui_stores::{Rows, Shared, Subscription, rows};

use crate::input::{InputKind, InputPage, InputTarget};
use crate::reactive::{Effect, Live, Whole, use_live};
use crate::window::Answer;

/// How long the typing has to rest before the files are searched.
const SEARCH_DELAY_MS: f64 = 120.0;
const SEARCH_LIMIT: u32 = 80;

/// `projects.searchEntries`
pub type SearchEntries = Rc<dyn Fn(ProjectSearchEntriesInput) -> Answer<ProjectSearchEntriesResult>>;

/// What the menu needs of the window.
#[derive(Clone)]
pub struct MentionPage {
    pub search: SearchEntries,
    pub timers: Rc<dyn Timers>,
    pub frames: Rc<dyn Frames>,
    pub spawn: Rc<dyn Spawn>,
    pub page: Rc<dyn InputPage>,
}

/// The field the menu belongs to.
pub trait MentionField {
    /// `onChange`
    fn change(&self, text: &str);
    /// Does nothing once the field is gone, like the next one.
    fn focus(&self);
    /// Puts the cursor behind so many UTF-16 units.
    fn set_cursor(&self, place: usize);
}

/// What the field shows now.
#[derive(Clone)]
pub struct MentionInputs {
    pub value: String,
    /// Where the files are searched. With none, no menu opens.
    pub search_cwd: Option<String>,
    pub disabled: bool,
    pub field: Rc<dyn MentionField>,
}

/// What the menu shows.
#[derive(Debug, Clone, PartialEq)]
pub struct MentionMenu {
    pub is_open: bool,
    /// While another search runs, the entries of the one before.
    pub items: Rows<ProjectSearchEntry>,
    pub is_loading: bool,
    /// What stands in the menu while it has no entries.
    pub helper_text: Message,
    pub active_index: usize,
}

#[derive(Clone, Default, PartialEq)]
struct Mentions {
    trigger: Option<DescriptionMentionTrigger>,
    found: Option<Found>,
    active_index: usize,
    /// The mention whose menu the person closed. It stays closed until the mention changes.
    dismissed: Option<DescriptionMentionTrigger>,
}

#[derive(Clone, PartialEq)]
struct Found {
    search: Search,
    entries: Rows<ProjectSearchEntry>,
    has_failed: bool,
}

#[derive(Clone, PartialEq)]
struct Search {
    cwd: String,
    query: String,
}

/// The menu of one field. A clone is the same menu.
#[derive(Clone)]
pub struct DescriptionMentions(Rc<Inner>);

struct Inner {
    state: Live<Mentions>,
    inputs: RefCell<MentionInputs>,
    page: MentionPage,
    searching: Effect<Option<Search>>,
    escape: Effect<Option<DescriptionMentionTrigger>>,
}

/// The menu of a component's field.
#[must_use]
pub fn use_description_mentions(page: &MentionPage, inputs: MentionInputs) -> DescriptionMentions {
    let mentions = use_hook(|| DescriptionMentions::new(page.clone(), inputs.clone()));
    mentions.take_inputs(inputs);
    let _drawn = use_live(&mentions.0.state);
    let drawn = mentions.clone();
    queue_effect(move || drawn.follow_up());
    mentions
}

impl DescriptionMentions {
    #[must_use]
    pub fn new(page: MentionPage, inputs: MentionInputs) -> Self {
        Self(Rc::new(Inner {
            state: Live::default(),
            inputs: RefCell::new(inputs),
            page,
            searching: Effect::default(),
            escape: Effect::default(),
        }))
    }

    /// Takes what the field shows now. A field that is turned off loses its menu.
    pub fn take_inputs(&self, inputs: MentionInputs) {
        let is_turned_off = inputs.disabled;
        let before = self.0.inputs.replace(inputs);
        if is_turned_off && !before.disabled {
            self.change(clear);
        }
    }

    /// Searches, or hears Escape, for what the menu shows now. Every action ends with it.
    pub fn follow_up(&self) {
        let inner = &self.0;
        inner
            .searching
            .update(self.search(), |search| Some(self.start_search(search.clone()?)));
        let shown = self.state().trigger.filter(|_| !inner.inputs.borrow().disabled);
        inner.escape.update(shown, |shown| {
            let (shown, mentions) = (shown.clone()?, Rc::downgrade(inner));
            let on_key = move |event: &dyn crate::input::InputEvent| {
                let ComboEvent::Key(key) = event.input() else {
                    return;
                };
                let Some(mentions) = mentions.upgrade().filter(|_| key.key == "Escape") else {
                    return;
                };
                event.prevent_default();
                event.stop_propagation();
                Self(mentions).act(|state| {
                    state.dismissed = Some(shown.clone());
                    clear(state);
                });
            };
            let page = &inner.page.page;
            Some(page.listen(InputTarget::Document, InputKind::KeyDown, true, Rc::new(on_key)))
        });
    }

    fn state(&self) -> Mentions {
        self.0.state.get().0.clone()
    }

    fn change(&self, change: impl FnOnce(&mut Mentions)) {
        self.0.state.set(|Whole(state)| change(state));
    }

    fn act(&self, change: impl FnOnce(&mut Mentions)) {
        self.change(change);
        self.follow_up();
    }

    fn cwd(&self) -> Option<String> {
        let inputs = self.0.inputs.borrow();
        inputs.search_cwd.clone().filter(|cwd| !cwd.is_empty())
    }

    /// The search the mention asks for. None while nothing is typed after the `@`.
    fn search(&self) -> Option<Search> {
        let query = self.state().trigger?.query;
        let cwd = self.cwd()?;
        (!query.is_empty()).then_some(Search { cwd, query })
    }

    fn start_search(&self, search: Search) -> Subscription {
        let is_over = Rc::new(Cell::new(false));
        let (mentions, ends) = (Rc::downgrade(&self.0), Rc::clone(&is_over));
        let timers = Rc::clone(&self.0.page.timers);
        let timer = timers.set_timeout(
            SEARCH_DELAY_MS,
            Box::new(move || {
                let Some(inner) = mentions.upgrade() else {
                    return;
                };
                let answer = (inner.page.search)(ProjectSearchEntriesInput {
                    cwd: search.cwd.clone(),
                    query: search.query.clone(),
                    limit: SEARCH_LIMIT.into(),
                });
                inner.page.spawn.spawn(Box::pin(async move {
                    let answer = answer.await;
                    let Some(inner) = mentions.upgrade().filter(|_| !is_over.get()) else {
                        return;
                    };
                    let has_failed = answer.is_err();
                    let entries = answer.map(|answer| answer.entries).unwrap_or_default();
                    Self(inner).act(|state| {
                        state.active_index = 0;
                        state.found = Some(Found {
                            search,
                            entries: Shared::new(rows(entries)),
                            has_failed,
                        });
                    });
                }));
            }),
        );
        Subscription::new(move || {
            ends.set(true);
            timers.clear_timeout(timer);
        })
    }

    #[must_use]
    pub fn menu(&self) -> MentionMenu {
        let (state, search) = (self.state(), self.search());
        let settled = state
            .found
            .as_ref()
            .filter(|found| search.as_ref() == Some(&found.search));
        let is_loading = search.is_some() && settled.is_none();
        let helper_text = if settled.is_some_and(|found| found.has_failed) {
            msg!("File search unavailable.")
        } else if state
            .trigger
            .as_ref()
            .is_some_and(|trigger| trigger.query.is_empty())
        {
            msg!("Type to search files and folders.")
        } else if is_loading {
            msg!("Searching files and folders...")
        } else {
            msg!("No matching files or folders.")
        };
        MentionMenu {
            is_open: state.trigger.is_some() && !self.0.inputs.borrow().disabled,
            is_loading,
            helper_text,
            active_index: state.active_index,
            items: search
                .and(state.found)
                .map(|found| found.entries)
                .unwrap_or_default(),
        }
    }

    /// The field's text, cursor or selection changed. Both ends count UTF-16 units.
    pub fn on_selection(&self, text: &str, start: usize, end: usize) {
        let is_off = self.0.inputs.borrow().disabled || self.cwd().is_none();
        let trigger = detect_description_mention_trigger(text, start, end).filter(|_| !is_off);
        self.act(|state| match trigger {
            Some(trigger) if state.dismissed.as_ref() == Some(&trigger) => clear(state),
            Some(trigger) => {
                state.dismissed = None;
                state.trigger = Some(trigger);
            }
            None => {
                if !is_off {
                    state.dismissed = None;
                }
                clear(state);
            }
        });
    }

    /// Closes the menu. It opens again at the next change of the field.
    pub fn reset(&self) {
        self.act(clear);
    }

    pub fn set_active_index(&self, index: usize) {
        self.act(|state| state.active_index = index);
    }

    /// A key in the field, by its name. True when it was for the menu. The page then does nothing more with it:
    /// `preventDefault` and `stopPropagation`.
    #[must_use]
    pub fn on_key(&self, key: &str) -> bool {
        let menu = self.menu();
        if !menu.is_open {
            return false;
        }
        let count = menu.items.len();
        match key {
            "ArrowDown" if count > 0 => {
                self.act(|state| state.active_index = (state.active_index + 1) % count)
            }
            "ArrowUp" if count > 0 => {
                self.act(|state| state.active_index = (state.active_index + count - 1) % count);
            }
            "ArrowDown" | "ArrowUp" => {}
            "Enter" | "Tab" => {
                if let Some(entry) = menu.items.get(menu.active_index) {
                    self.select_item(entry);
                }
            }
            _ => return false,
        }
        true
    }

    /// Writes the entry in place of the mention, and gives the field the focus back.
    pub fn select_item(&self, entry: &ProjectSearchEntry) {
        let Some(trigger) = self.state().trigger else {
            return;
        };
        let MentionInputs { value, field, .. } = self.0.inputs.borrow().clone();
        let replacement = format!("@{} ", entry.path);
        let end =
            extend_description_mention_range_for_trailing_space(&value, trigger.range_end, &replacement);
        let next = replace_description_range(&value, trigger.range_start, end, &replacement);
        self.change(|state| state.dismissed = None);
        field.change(&next.text);
        self.act(clear);
        self.0.page.frames.request_frame(Box::new(move |_| {
            field.focus();
            field.set_cursor(next.cursor);
        }));
    }
}

fn clear(state: &mut Mentions) {
    state.trigger = None;
    state.found = None;
    state.active_index = 0;
}
