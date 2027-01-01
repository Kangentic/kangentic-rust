//! Finding in one of the texts: the widget, its keys and buttons, and the room it takes above the first line. A port of
//! what `findController.js`, `findWidget.js` and `findOptionsWidget.js` do.
//!
//! Left out: replacing, and Alt, which keeps a hint.

pub(super) mod find_widget;
pub(super) mod pattern;
pub(super) mod quick;
pub(super) mod tip;

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use web_sys::{FocusEvent, HtmlElement, KeyboardEvent, MouseEvent};

use super::diff::{BOTH, Side, State, act, at};
use super::dom::listen::Order;
use super::dom::node::Node;
use super::dom::timer::Timer;
use super::find::find_widget::{FindView, LEFT, RIGHT, WIDTH, flags_of};
use super::find::pattern::compile;
use super::find::tip::Group;
use super::input::mouse::{Grip, HOVER_WAIT, stop};
use super::side::{Maker, ViewZone};
use super::widgets::aria::{Urgency, tell};
use super::{Error, window};
use crate::ranges::Range;
use crate::tokens::{Known, LanguageId};
use crate::view::cursor::keys::{Command, Key, Place, Toggle, command_of};
use crate::view::draw::overlays::Measure;
use crate::view::find::find_history::{History, HistoryPlace};
use crate::view::find::{Change, Find, Flags, Seed, Several, Way, selection_of};
use crate::view::pane::{Owner, Pane};
use crate::view::scroll::{Reveal, Room, float};
use crate::view::text::font::Platform;
use crate::view::text::wrap::Side as BreakSide;

/// How high the room above the first line is taken for before there is any.
const FIRST_HEIGHT: i64 = 33;
/// Until what is looked for is noted as a search, in milliseconds.
const NOTE_WAIT: i32 = 500;
/// Until a pattern is looked at again after the widget opened.
const VALIDATE_WAIT: i32 = 200;
/// How long the small widget stays.
const OPTIONS_WAIT: i32 = 2000;
/// The least room for the count of the matches, in pixels.
const COUNT_WIDTH: i64 = 69;

const ENTER: u32 = 13;
const TAB: u32 = 9;
const ESCAPE: u32 = 27;
const SPACE: u32 = 32;
const LEFT_KEY: u32 = 37;
const UP: u32 = 38;
const RIGHT_KEY: u32 = 39;
const DOWN: u32 = 40;

/// What all viewers of an app share: how is searched, what was looked for before, and which languages were opened. The
/// app keeps it.
#[derive(Clone, Default)]
pub struct FindMemory(Rc<RefCell<Memory>>);

struct Memory {
    flags: Flags,
    /// Which languages have their colors since a file of theirs was opened.
    known: Known,
    history: History,
    /// The widest count of matches so far.
    count_width: i64,
    /// The first character of a text is number 0 where one is asked for by its position.
    counts_from_zero: bool,
    /// Whether the Tab key goes to the next part of the page, as was last told.
    tab_moves_focus: bool,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            flags: Flags::default(),
            known: Known::default(),
            history: History::default(),
            count_width: COUNT_WIDTH,
            counts_from_zero: false,
            tab_moves_focus: false,
        }
    }
}

impl FindMemory {
    /// What a text in another language, or code outside a viewer, can have colors for by now.
    #[must_use]
    pub fn known(&self) -> Known {
        self.0.borrow().known
    }

    pub(super) fn counts_from_zero(&self) -> bool {
        self.0.borrow().counts_from_zero
    }

    pub(super) fn count_from_zero(&self, counts_from_zero: bool) {
        self.0.borrow_mut().counts_from_zero = counts_from_zero;
    }

    /// Has the Tab key go to the next part of the page, or no longer. Says which it is now.
    pub(super) fn switch_tab(&self) -> bool {
        let mut memory = self.0.borrow_mut();
        memory.tab_moves_focus = !memory.tab_moves_focus;
        memory.tab_moves_focus
    }

    /// Notes that a file in this language is opened.
    pub(super) fn open(&self, language: LanguageId) -> Known {
        let mut memory = self.0.borrow_mut();
        memory.known.json |= language.name() == "json";
        memory.known
    }
}

/// What the widget showed last.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    text: String,
    flags: Flags,
    scopes: Vec<Range>,
    is_in_selection: bool,
    is_open: bool,
    place: (usize, usize),
    current: Option<Range>,
}

impl Seen {
    fn of(find: &Find) -> Self {
        Self {
            text: find.text().to_owned(),
            flags: find.flags(),
            scopes: find.scopes().to_vec(),
            is_in_selection: find.is_in_selection,
            is_open: find.is_open(),
            place: find.place(),
            current: find.current(),
        }
    }
}

/// The widget while it is made wider or narrower.
struct Widening {
    from: f64,
    width: i64,
    _grip: Grip,
}

/// Finding in one text.
pub(super) struct Finding {
    pub find: Find,
    view: Option<FindView>,
    seen: Seen,
    /// The room above the first line, and how high it is while there is any.
    zone: Option<usize>,
    zone_height: Option<i64>,
    place: HistoryPlace,
    appearing: [Option<Timer>; 2],
    noting: Option<Timer>,
    bringing: Option<Timer>,
    leaving: Option<Timer>,
    lighting: Option<Timer>,
    widening: Option<Widening>,
}

impl Finding {
    pub(super) fn new(memory: &FindMemory) -> Self {
        let flags = memory.0.borrow().flags;
        Self {
            find: Find::new(flags, compile),
            view: None,
            seen: Seen {
                flags,
                ..Seen::default()
            },
            zone: None,
            // The original has it from the start, before the room itself is there.
            zone_height: Some(FIRST_HEIGHT),
            place: HistoryPlace::default(),
            appearing: [None, None],
            noting: None,
            bringing: None,
            leaving: None,
            lighting: None,
            widening: None,
        }
    }

    fn is_visible(&self) -> bool {
        self.view.as_ref().is_some_and(|view| view.is_visible)
    }
}

fn has_selection(pane: &Pane) -> bool {
    !pane.selection().range().is_empty()
}

/// The key of an event, with the ones held down.
pub(super) fn key_of(event: &KeyboardEvent) -> Key {
    Key {
        code: event.key_code(),
        ctrl: event.ctrl_key(),
        shift: event.shift_key(),
        alt: event.alt_key(),
        meta: event.meta_key(),
    }
}

fn plain(code: u32) -> Key {
    Key {
        code,
        ..Key::default()
    }
}

impl State {
    fn finding(&mut self, side: Side) -> &mut Finding {
        &mut self.finding[at(side)]
    }

    /// The view, once there is one. Nothing asks for it before.
    fn find_view(&mut self, side: Side) -> Option<&mut FindView> {
        self.finding(side).view.as_mut()
    }

    /// The view, where only the widget itself or a search that it shows can lead: there is one by then.
    fn own_view(&mut self, side: Side) -> Result<&mut FindView, Error> {
        self.find_view(side).ok_or(Error::Missing("find widget"))
    }

    /// Changes a search, shows that, and goes to the match it ends at.
    fn search(
        &mut self,
        side: Side,
        run: impl FnOnce(&mut Find, &Pane) -> Option<Range>,
    ) -> Result<(), Error> {
        let found = run(&mut self.finding[at(side)].find, &self.sides[at(side)].pane);
        self.mark_found(side);
        if self.show_find(side)? {
            self.mark_same_texts(side);
        }
        if let Some(found) = found {
            self.side(side).pane.select(selection_of(found));
            self.follow_cursors()?;
            self.show_range(side, found);
        }
        Ok(())
    }

    /// Selects matches: the next one as well, or all of them.
    fn select_several(&mut self, side: Side, command: Command) -> Result<(), Error> {
        let view = &self.sides[at(side)];
        let before = view.pane.cursors().clone();
        let is_in_text = view.is_focused;
        let mut found = Several::default();
        self.search(side, |find, pane| {
            found = if command == Command::AddNext {
                find.add_next(pane, is_in_text)
            } else {
                find.select_same(pane, is_in_text)
            };
            None
        })?;
        if found.shows_flags {
            if self.finding(side).find.is_open() {
                self.own_view(side)?.light_toggles()?;
            } else {
                self.show_find_options(side)?;
            }
        }
        let view = &mut self.sides[at(side)];
        let find = &mut self.finding[at(side)].find;
        find.select_found(&mut view.pane, found.selections);
        if let Some(shown) = found.shown {
            self.follow_cursors()?;
            self.show_range(side, shown);
        }
        self.mark_same_texts(side);
        self.tell_added(side, &before)
    }

    /// Puts a cursor at each match, and goes to the text: `selectAllMatches`.
    fn select_matches(&mut self, side: Side) -> Result<(), Error> {
        let view = &mut self.sides[at(side)];
        let matches = self.finding[at(side)].find.all_matches(&view.pane);
        view.pane.select_several(matches);
        self.focus(side)
    }

    fn show_range(&mut self, side: Side, range: Range) {
        let view = self.side(side);
        let pane = &view.pane;
        let row = |place| pane.rows().to_rows(pane.text(), place, BreakSide::Either);
        let rows = Range::new(row(range.start), row(range.end));
        view.reveal(rows, Reveal::CenterIfOutside, Room::Usual, true);
    }

    /// Ends the adding of matches when something else is selected, or when the text loses the focus.
    pub(super) fn check_find_session(&mut self, side: Side, ends: bool) -> Result<(), Error> {
        if !self.finding(side).find.has_session() {
            return Ok(());
        }
        self.search(side, |find, pane| {
            if ends {
                find.end_session(pane);
            } else {
                find.see_selections(pane);
            }
            None
        })
    }

    fn mark_found(&mut self, side: Side) {
        let pane = &mut self.sides[at(side)].pane;
        let marks = self.finding[at(side)].find.marks(pane);
        pane.mark(Owner::Found, marks);
        self.wants_frame = true;
    }

    /// Hears that the reader moved the cursor.
    pub(super) fn see_move(&mut self, side: Side) {
        let cursor = self.pane(side).selection().cursor;
        if self.finding(side).find.see_cursor(cursor) {
            self.mark_found(side);
        }
    }

    /// Hears that another part of a text is selected.
    pub(super) fn see_selection(&mut self, side: Side) -> Result<(), Error> {
        let has_selection = has_selection(self.pane(side));
        match self.find_view(side) {
            Some(view) if view.is_visible => view.enable_scope(has_selection),
            _ => Ok(()),
        }
    }

    /// Goes on in a text that took the place of another. How is searched can have changed in another viewer.
    pub(super) fn find_in_new_texts(&mut self) -> Result<(), Error> {
        let flags = self.memory.0.borrow().flags;
        for side in BOTH {
            self.finding(side).zone = None;
            self.search(side, |find, pane| {
                find.take_text(pane, flags);
                None
            })?;
        }
        Ok(())
    }

    /// Does what a key of the find widget stands for. Returns whether it is one.
    pub(super) fn run_find(&mut self, side: Side, command: Command) -> Result<bool, Error> {
        let open = |seed: Seed| {
            move |find: &mut Find, pane: &Pane| {
                find.open(pane, seed);
                None
            }
        };
        match command {
            Command::Find => {
                self.search(side, open(Seed::Line))?;
                self.focus_field(side)?;
            }
            Command::FindSelected => self.search(side, open(Seed::Lines))?,
            Command::FindNext(way) => self.search(side, |find, pane| find.go_by_key(pane, way))?,
            Command::FindSame(way) => {
                let was_open = self.finding(side).find.is_open();
                self.search(side, |find, pane| find.go_to_same(pane, way))?;
                if !was_open {
                    // It opens first and goes on then, so its buttons are looked at once more.
                    let has_selection = has_selection(self.pane(side));
                    let Finding { find, view, .. } = self.finding(side);
                    // It is open now, whatever was at the cursor, so there is a widget.
                    let view = view.as_mut().ok_or(Error::Missing("find widget"))?;
                    view.enable(find, has_selection)?;
                }
            }
            Command::CloseFind => self.close_find(side)?,
            Command::Toggle(Toggle::Scope) => self.search(side, Find::toggle_scope)?,
            Command::Toggle(toggle) => self.toggle(side, toggle)?,
            Command::History(way) => self.go_through_history(side, way)?,
            Command::AddNext | Command::SelectSame => self.select_several(side, command)?,
            Command::SelectMatches => self.select_matches(side)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn close_find(&mut self, side: Side) -> Result<(), Error> {
        self.search(side, |find, _| {
            find.close();
            None
        })
    }

    /// Turns one of the ways to search on or off by its key, which goes to no match.
    fn toggle(&mut self, side: Side, toggle: Toggle) -> Result<(), Error> {
        let flags = self.finding(side).find.toggled(toggle);
        self.search_by(side, flags, false)?;
        if self.finding(side).find.is_open() {
            Ok(())
        } else {
            self.show_find_options(side)
        }
    }

    fn search_by(&mut self, side: Side, flags: Flags, goes_there: bool) -> Result<(), Error> {
        let change = Change {
            flags: Some(flags),
            ..Change::default()
        };
        self.search(side, |find, pane| find.change(pane, change, goes_there))
    }

    fn go_through_history(&mut self, side: Side, way: Way) -> Result<(), Error> {
        let mut memory = self.memory.0.borrow_mut();
        let Finding { place, view, .. } = &mut self.finding[at(side)];
        let view = view.as_mut().ok_or(Error::Missing("find widget"))?;
        let shown = view.field.value();
        let found = memory.history.go(place, &shown, way);
        drop(memory);
        // It is said also when the field shows it already, at the oldest one.
        let Some(found) = found else {
            return Ok(());
        };
        let said = if found.is_empty() {
            "Cleared Input"
        } else {
            &found
        };
        tell(Urgency::Status, said)?;
        if found == shown {
            return Ok(());
        }
        view.field.set_value(&found);
        self.see_typed(side)
    }

    /// Hears that the field has another text.
    fn see_typed(&mut self, side: Side) -> Result<(), Error> {
        let text = Some(self.own_view(side)?.field.value());
        let change = Change {
            text,
            ..Change::default()
        };
        self.search(side, |find, pane| find.change(pane, change, true))?;
        let has_history = !self.memory.0.borrow().history.is_empty();
        let view = self.own_view(side)?;
        let was_empty = view.field.class_list().contains("empty");
        let is_same = view.see_text()?;
        if was_empty != view.field.class_list().contains("empty") {
            view.name_history(has_history);
        }
        if is_same {
            return Ok(());
        }
        self.show_find_zone(side, true)
    }

    fn focus_field(&mut self, side: Side) -> Result<(), Error> {
        let view = self.own_view(side)?;
        view.field.select();
        Ok(view.field.focus()?)
    }

    // Showing it

    /// Makes both widgets when there are none yet. They stay from then on.
    fn need_find_view(&mut self, side: Side) -> Result<(), Error> {
        if self.finding(side).view.is_some() {
            return Ok(());
        }
        let system = self.platform.system();
        let flags = self.finding(side).seen.flags;
        let view = FindView::new(&self.sides[at(side)].overlay.element, system, flags)?;
        let has_selection = has_selection(self.pane(side));
        view.enable(&self.finding(side).find, has_selection)?;
        let mut memory = self.memory.0.borrow_mut();
        let counted = view.count(
            &self.finding[at(side)].find,
            self.sides[at(side)].pane.text(),
            memory.count_width,
        );
        memory.count_width = counted?;
        drop(memory);
        // The original marks a widget without a result only when a search changes, not when it makes one.
        view.root.class_list().remove_1("no-results")?;
        self.finding(side).view = Some(view);
        self.listen_to_find(side)
    }

    /// Follows what changed about a search: `_onStateChanged`. Returns whether anything did.
    fn show_find(&mut self, side: Side) -> Result<bool, Error> {
        let now = Seen::of(&self.finding(side).find);
        let is_first_open = now.is_open && self.finding(side).view.is_none();
        if is_first_open {
            self.need_find_view(side)?;
        }
        let old = std::mem::replace(&mut self.finding(side).seen, now.clone());
        if old == now {
            return Ok(false);
        }
        if old.flags != now.flags {
            // Another viewer may have changed the others since.
            let own = self.finding[at(side)].find.own_flags();
            let flags = &mut self.memory.0.borrow_mut().flags;
            // Those a key has for itself are not kept.
            if old.flags.is_pattern != now.flags.is_pattern {
                flags.is_pattern = own.is_pattern;
            }
            if old.flags.matching.case != now.flags.matching.case {
                flags.matching.case = own.matching.case;
            }
            if old.flags.matching.whole_words != now.flags.matching.whole_words {
                flags.matching.whole_words = own.matching.whole_words;
            }
        }
        if self.finding(side).view.is_none() {
            return Ok(true);
        }
        let has_selection = has_selection(self.pane(side));
        let finding = &mut self.finding[at(side)];
        let Finding { find, view, .. } = finding;
        let view = view.as_mut().ok_or(Error::Missing("find widget"))?;
        let mut is_same_height = true;
        if old.text != now.text {
            is_same_height = view.show_text(&now.text)?;
            view.enable(find, has_selection)?;
        }
        if old.is_open != now.is_open {
            if now.is_open {
                self.reveal_find(side, is_first_open && now.text.is_empty())?;
            } else {
                self.hide_find(side)?;
            }
        } else if !is_same_height {
            self.show_find_zone(side, true)?;
        }
        if old.flags != now.flags {
            let view = self.own_view(side)?;
            view.turn_toggles(now.flags)?;
            if old.flags.is_pattern != now.flags.is_pattern {
                view.validate()?;
            }
            if !now.is_open {
                self.show_find_options(side)?;
            }
        }
        self.show_found(side, &old, &now)?;
        if old.text != now.text || old.current != now.current {
            self.bring_find_zone(side, None)?;
        }
        let is_noted = (&old.text, old.flags, &old.scopes, old.is_open)
            != (&now.text, now.flags, &now.scopes, now.is_open);
        if is_noted {
            let itself = Weak::clone(&self.itself);
            self.finding(side).noting = Some(Timer::after(NOTE_WAIT, move || {
                act(&itself, move |state| {
                    state.note_search(side);
                    Ok(())
                });
            })?);
        }
        Ok(true)
    }

    fn show_found(&mut self, side: Side, old: &Seen, now: &Seen) -> Result<(), Error> {
        let has_selection = has_selection(self.pane(side));
        let Finding { find, view, .. } = &mut self.finding[at(side)];
        let view = view.as_mut().ok_or(Error::Missing("find widget"))?;
        if old.scopes != now.scopes || old.is_in_selection != now.is_in_selection {
            view.scope.turn(now.is_in_selection)?;
            view.enable_scope(has_selection)?;
        }
        if old.text != now.text || old.place != now.place {
            let mut memory = self.memory.0.borrow_mut();
            memory.count_width =
                view.count(find, self.sides[at(side)].pane.text(), memory.count_width)?;
            view.enable(find, has_selection)?;
        }
        Ok(())
    }

    fn note_search(&mut self, side: Side) {
        let Finding {
            find, view, place, ..
        } = &mut self.finding[at(side)];
        if let Some(view) = view.as_ref().filter(|_| !find.text().is_empty()) {
            let mut memory = self.memory.0.borrow_mut();
            memory.history.note(place, &view.field.value());
        }
    }

    /// The original first measures an empty field while a new widget opens. That alone makes the room and scrolls by it,
    /// whatever is selected.
    fn reveal_find(&mut self, side: Side, is_new_and_empty: bool) -> Result<(), Error> {
        let pane = self.pane(side);
        let selection = pane.selection().range();
        let top = self.top_of(side, selection.start) - pane.down().position();
        let has_selection = has_selection(pane);
        let after = |wait: i32, run: fn(&mut FindView) -> Result<(), Error>| {
            let itself = Weak::clone(&self.itself);
            let ring = move || {
                act(&itself, move |state| {
                    state.find_view(side).map_or(Ok(()), run)
                });
            };
            Ok::<_, Error>(Some(Timer::after(wait, ring)?))
        };
        let appearing = [
            after(0, |view| {
                view.root.class_list().add_1("visible")?;
                Ok(view.root.set_attribute("aria-hidden", "false")?)
            })?,
            after(VALIDATE_WAIT, FindView::validate)?,
        ];
        self.finding(side).appearing = appearing;
        let view = self.own_view(side)?;
        view.is_visible = true;
        view.scope.turn(false)?;
        self.fit_find(side)?;
        if is_new_and_empty {
            self.show_find_zone(side, true)?;
        }
        let finding = &mut self.finding[at(side)];
        let is_covered = finding.zone_height.is_some_and(|height| top < height);
        let view = finding.view.as_mut().ok_or(Error::Missing("find widget"))?;
        view.enable(&finding.find, has_selection)?;
        let style = view.root.style();
        style.set_property("top", "0px")?;
        style.set_property("right", &format!("{RIGHT}px"))?;
        view.open_tab_stops()?;
        let widget = view.root.get_bounding_client_rect().left();
        let has_several_lines = selection.start.line < selection.end.line;
        let stays =
            is_covered && (has_several_lines || self.is_beside_find(side, selection, widget));
        self.show_find_zone(side, !stays)
    }

    /// Whether an end of the selection is right of where the widget starts.
    fn is_beside_find(&self, side: Side, selection: Range, widget: f64) -> bool {
        let own = &self.sides[at(side)];
        let pane = &own.pane;
        let text = own.editor.element.get_bounding_client_rect().left()
            + float(pane.sizes().margin - pane.across().position());
        [selection.start, selection.end].into_iter().any(|place| {
            let row = pane.rows().to_rows(pane.text(), place, BreakSide::Either);
            let measured = own.reader().pieces(row.line, row.column, row.column);
            let left = measured.and_then(|measured| Some(measured.pieces.first()?.left.round()));
            // The original takes this for a row that is not drawn.
            text + left.unwrap_or(-1.0) > widget
        })
    }

    fn hide_find(&mut self, side: Side) -> Result<(), Error> {
        let has_selection = has_selection(self.pane(side));
        let finding = &mut self.finding[at(side)];
        finding.appearing = [None, None];
        finding.widening = None;
        let view = finding.view.as_mut().ok_or(Error::Missing("find widget"))?;
        view.is_visible = false;
        view.enable(&finding.find, has_selection)?;
        view.root.class_list().remove_1("visible")?;
        view.root.set_attribute("aria-hidden", "true")?;
        view.root.style().remove_property("top")?;
        view.forget_problem()?;
        view.close_tab_stops()?;
        // The widget slides away under it.
        self.tip = None;
        self.focus(side)?;
        self.remove_find_zone(side)
    }

    /// Fits the widget into its text.
    pub(super) fn fit_find(&mut self, side: Side) -> Result<(), Error> {
        let sizes = self.pane(side).sizes();
        let count_width = self.memory.0.borrow().count_width;
        let Some(view) = self.find_view(side) else {
            return Ok(());
        };
        view.fit(sizes.width, sizes.content, count_width)
    }

    // The room above the first line

    fn add_find_zone(&mut self, side: Side, height: i64) -> Result<(), Error> {
        let node = Node::new("div", "dock-find-viewzone")?;
        let mut zone = ViewZone::new(0, usize::try_from(height).unwrap_or(0), node, Maker::Find);
        zone.takes_press = false;
        let id = self.side(side).add_zone(zone)?;
        let finding = self.finding(side);
        finding.zone = Some(id);
        finding.zone_height = Some(height);
        Ok(())
    }

    /// Scrolls after the room above the first line changed, and gives the other text the same room.
    fn follow_find_zone(&mut self, side: Side, down: Option<i64>) -> Result<(), Error> {
        self.side(side).place_zones();
        if let Some(down) = down {
            self.scroll(side, None, Some(down));
        }
        self.follow_scrolls()?;
        self.align()?;
        self.follow_scrolls()?;
        Ok(())
    }

    /// Makes room for the widget, or as much as it needs now: `_showViewZone`.
    fn show_find_zone(&mut self, side: Side, follows: bool) -> Result<(), Error> {
        let position = self.pane(side).down().position();
        let finding = self.finding(side);
        let Some(view) = finding.view.as_ref().filter(|view| view.is_visible) else {
            return Ok(());
        };
        let height = view.height;
        let before = finding.zone_height.unwrap_or(0);
        let further = if let Some(id) = finding.zone {
            finding.zone_height = Some(height);
            if let Some(zone) = self.side(side).zone_mut(id) {
                zone.height = usize::try_from(height).unwrap_or(0);
            }
            height - before
        } else {
            self.add_find_zone(side, height)?;
            height
        };
        self.follow_find_zone(side, follows.then_some(position + further))
    }

    /// Makes the room again in a text that took the place of another: `_layoutViewZone`.
    pub(super) fn bring_find_zone(&mut self, side: Side, down: Option<i64>) -> Result<(), Error> {
        let position = self.pane(side).down().position();
        let finding = self.finding(side);
        if !finding.is_visible() || finding.zone.is_some() || finding.zone_height.is_none() {
            return Ok(());
        }
        let height = finding.view.as_ref().map_or(0, |view| view.height);
        self.add_find_zone(side, height)?;
        let down = down.filter(|down| *down != 0);
        self.follow_find_zone(side, Some(down.unwrap_or(position + height)))
    }

    /// The same a moment later, for what the original hears of as a scroll that is not up or down.
    pub(super) fn bring_find_zone_later(&mut self, side: Side) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        let finding = self.finding(side);
        if finding.is_visible() && finding.zone.is_none() {
            finding.bringing = Some(Timer::after(0, move || {
                act(&itself, move |state| state.bring_find_zone(side, None));
            })?);
        }
        Ok(())
    }

    fn remove_find_zone(&mut self, side: Side) -> Result<(), Error> {
        let position = self.pane(side).down().position();
        let finding = self.finding(side);
        let Some(id) = finding.zone.take() else {
            return Ok(());
        };
        let height = finding.zone_height.take().unwrap_or(0);
        self.side(side).remove_zones(|zone| zone.id == id);
        self.follow_find_zone(side, Some(position - height))
    }

    /// Whether the room above the first line is in view, for going back to where the reader was.
    pub(super) fn shows_find_zone(&self, side: Side) -> bool {
        let finding = &self.finding[at(side)];
        let height = finding.zone_height.filter(|_| finding.zone.is_some());
        height.is_some_and(|height| height > self.pane(side).down().position())
    }

    // The small widget

    fn show_find_options(&mut self, side: Side) -> Result<(), Error> {
        self.need_find_view(side)?;
        let view = self.own_view(side)?;
        view.options.style().set_property("display", "block")?;
        self.hide_find_options_later(side)
    }

    fn hide_find_options_later(&mut self, side: Side) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        self.finding(side).leaving = Some(Timer::after(OPTIONS_WAIT, move || {
            act(&itself, move |state| {
                let view = state.own_view(side)?;
                Ok(view.options.style().set_property("display", "none")?)
            });
        })?);
        Ok(())
    }

    // What the reader does in it

    fn listen_to_find(&mut self, side: Side) -> Result<(), Error> {
        let view = self.own_view(side)?;
        let (field, roots) = (
            view.field.clone(),
            [view.root.clone(), view.options.clone()],
        );
        let toggles = [&view.toggles, &view.option_toggles];
        let toggles =
            toggles.map(|toggles| toggles.each_ref().map(|toggle| toggle.element.clone()));
        let scope = view.scope.element.clone();
        let [previous, next, close] = [&view.previous, &view.next, &view.close].map(Clone::clone);
        self.hear(
            &field,
            "input",
            Order::Usual,
            move |state, _: &web_sys::Event| state.see_typed(side),
        );
        for name in ["focus", "blur"] {
            self.hear(&field, name, Order::Usual, move |state, _: &FocusEvent| {
                state.see_field_focus(side)
            });
        }
        let hints = self.listen_for_tip(side, &field, None, |field| {
            field.get_attribute("placeholder").unwrap_or_default()
        });
        self.keep_listeners(hints);
        for root in &roots {
            self.hear(
                root,
                "keydown",
                Order::Usual,
                move |state, event: &KeyboardEvent| state.find_key_down(side, event),
            );
            self.hear(
                root,
                "focusout",
                Order::Usual,
                move |state, _: &FocusEvent| state.mark_for_focus(side),
            );
        }
        let [_, options] = roots;
        self.hear(
            &options,
            "mouseover",
            Order::Usual,
            move |state, _: &MouseEvent| {
                state.finding(side).leaving = None;
                Ok(())
            },
        );
        self.hear(
            &options,
            "mouseleave",
            Order::Usual,
            move |state, _: &MouseEvent| state.hide_find_options_later(side),
        );
        for (toggles, is_small) in toggles.into_iter().zip([false, true]) {
            for (index, toggle) in toggles.into_iter().enumerate() {
                self.hear(
                    &toggle,
                    "click",
                    Order::Usual,
                    move |state, event: &MouseEvent| {
                        event.prevent_default();
                        state.press_toggle(side, index, is_small, true)
                    },
                );
                let group = if is_small {
                    Group::SmallWays
                } else {
                    Group::Ways
                };
                self.listen_for_label(side, &toggle, group);
            }
        }
        self.hear(
            &scope,
            "click",
            Order::Usual,
            move |state, event: &MouseEvent| {
                event.prevent_default();
                state.search(side, Find::press_scope)
            },
        );
        for button in [previous, next, scope, close] {
            self.listen_for_label(side, &button, Group::Buttons);
            self.hear(&button, "click", Order::Usual, {
                let button = button.clone();
                move |state, event: &MouseEvent| {
                    event.prevent_default();
                    state.press_find_button(side, &button)
                }
            });
        }
        self.listen_to_find_sash(side)
    }

    fn listen_for_label(&mut self, side: Side, target: &HtmlElement, group: Group) {
        let hints = self.listen_for_tip(side, target, Some(group), |target| {
            target.get_attribute("aria-label").unwrap_or_default()
        });
        self.keep_listeners(hints);
    }

    fn see_field_focus(&mut self, side: Side) -> Result<(), Error> {
        let has_history = !self.memory.0.borrow().history.is_empty();
        let view = self.own_view(side)?;
        view.see_focus(has_history)?;
        if view.has_field_focus() {
            self.search(side, Find::see_focus)?;
        }
        Ok(())
    }

    /// Turns one of the ways to search on or off in a widget, and goes to a match unless that is the small one.
    fn press_toggle(
        &mut self,
        side: Side,
        index: usize,
        is_small: bool,
        by_mouse: bool,
    ) -> Result<(), Error> {
        let view = self.own_view(side)?;
        let toggles = if is_small {
            &mut view.option_toggles
        } else {
            &mut view.toggles
        };
        let is_on = toggles[index].is_on;
        toggles[index].turn(!is_on)?;
        let flags = flags_of(toggles);
        self.search_by(side, flags, !is_small)?;
        match self.find_view(side) {
            Some(view) if !is_small => {
                if by_mouse {
                    view.field.focus()?;
                }
                view.validate()
            }
            _ => Ok(()),
        }
    }

    fn press_find_button(&mut self, side: Side, button: &HtmlElement) -> Result<(), Error> {
        let view = self.own_view(side)?;
        let command = if *button == view.previous {
            Command::FindNext(Way::Previous)
        } else if *button == view.next {
            Command::FindNext(Way::Next)
        } else if *button == view.close {
            Command::CloseFind
        } else {
            return Ok(());
        };
        self.run_find(side, command)?;
        Ok(())
    }

    fn find_key_down(&mut self, side: Side, event: &KeyboardEvent) -> Result<(), Error> {
        let key = key_of(event);
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<HtmlElement>().ok());
        let target = target.ok_or(Error::Missing("target of a key"))?;
        let view = self.own_view(side)?;
        let is_field = target == *view.field;
        let is_done = if is_field {
            self.field_key_down(side, key, event)?
        } else {
            self.button_key_down(side, key, &target, event)?
        };
        if is_done {
            return Ok(());
        }
        let place = if is_field {
            Place::Field
        } else {
            Place::Widget
        };
        let Some(command) = command_of(key, self.platform.system(), place) else {
            return Ok(());
        };
        let is_open = self.finding(side).find.is_open();
        if command == Command::OfField {
            event.stop_propagation();
            return Ok(());
        }
        if command == Command::CloseFind && !is_open {
            return Ok(());
        }
        event.prevent_default();
        event.stop_propagation();
        self.run(side, command)
    }

    /// What the field does with a key before the widget. Returns whether that is all.
    fn field_key_down(
        &mut self,
        side: Side,
        key: Key,
        event: &KeyboardEvent,
    ) -> Result<bool, Error> {
        let is_mac = self.platform == Platform::Mac;
        let view = self.own_view(side)?;
        let with_ctrl = |code: u32| Key {
            ctrl: true,
            ..plain(code)
        };
        let to_text = if is_mac {
            Key {
                meta: true,
                ..plain(DOWN)
            }
        } else {
            with_ctrl(DOWN)
        };
        if key == with_ctrl(ENTER) {
            view.break_line()?;
            event.prevent_default();
            self.see_typed(side)?;
        } else if key == plain(TAB) {
            view.toggles[0].element.focus()?;
            event.prevent_default();
        } else if key == to_text {
            event.prevent_default();
            self.focus(side)?;
            // The text has the focus by the time its own keys are looked at, so it scrolls too. Kept.
            self.key_down(side, event)?;
        } else if (key == plain(UP) || key == plain(DOWN)) && view.has_line(key.code == DOWN)? {
            event.stop_propagation();
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// What a button or a toggle does with a key before the widget.
    fn button_key_down(
        &mut self,
        side: Side,
        key: Key,
        target: &HtmlElement,
        event: &KeyboardEvent,
    ) -> Result<bool, Error> {
        let view = self.own_view(side)?;
        let is_press = matches!(key.code, SPACE | ENTER);
        let place = |toggles: &[super::find::find_widget::ToggleView; 3]| {
            toggles.iter().position(|toggle| toggle.element == *target)
        };
        let (own, small) = (place(&view.toggles), place(&view.option_toggles));
        if let Some(index) = own.or(small) {
            if is_press {
                stop(event);
                self.press_toggle(side, index, own.is_none(), false)?;
                return Ok(true);
            }
            let next = match key {
                key if key == plain(RIGHT_KEY) => (index + 1) % 3,
                key if key == plain(LEFT_KEY) => (index + 2) % 3,
                key if key == plain(ESCAPE) => index,
                _ => return Ok(false),
            };
            if own.is_none() {
                return Ok(false);
            }
            stop(event);
            if key.code == ESCAPE {
                view.field.focus()?;
            } else {
                view.toggles[next].element.focus()?;
            }
            return Ok(true);
        }
        if *target == view.scope.element && is_press {
            stop(event);
            self.search(side, Find::press_scope)?;
            return Ok(true);
        }
        if key == plain(SPACE) || key == plain(ENTER) {
            event.prevent_default();
            self.press_find_button(side, target)?;
            return Ok(true);
        }
        Ok(false)
    }

    // Making it wider

    fn listen_to_find_sash(&mut self, side: Side) -> Result<(), Error> {
        let sash = self.own_view(side)?.sash.clone();
        self.hear(
            &sash,
            "mousedown",
            Order::Usual,
            move |state, event: &MouseEvent| state.start_widening(side, event),
        );
        self.hear(
            &sash,
            "dblclick",
            Order::Usual,
            move |state, _: &MouseEvent| state.reset_find_width(side),
        );
        let own = sash.clone();
        self.hear(
            &sash,
            "mouseenter",
            Order::Usual,
            move |state, _: &MouseEvent| {
                let sash = own.clone();
                if state.finding(side).widening.is_some() {
                    state.finding(side).lighting = None;
                    return Ok(sash.class_list().add_1("hover")?);
                }
                state.finding(side).lighting = Some(Timer::after(HOVER_WAIT, move || {
                    // Only a name with a blank in it is refused.
                    sash.class_list().add_1("hover").ok();
                })?);
                Ok(())
            },
        );
        let own = sash.clone();
        self.hear(
            &sash,
            "mouseleave",
            Order::Usual,
            move |state, _: &MouseEvent| {
                state.finding(side).lighting = None;
                Ok(own.class_list().remove_1("hover")?)
            },
        );
        Ok(())
    }

    fn start_widening(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        stop(event);
        let held = Grip::new(
            &self.itself,
            self.platform,
            move |state, across| state.widen_find(side, across),
            move |state| {
                state.finding(side).widening = None;
                let view = state.find_view(side);
                view.map_or(Ok(()), |view| {
                    Ok(view.sash.class_list().remove_1("active")?)
                })
            },
        );
        let grip = held?;
        let view = self.own_view(side)?;
        view.sash.class_list().add_1("active")?;
        let width = i64::from(view.root.offset_width());
        self.finding(side).widening = Some(Widening {
            from: f64::from(event.client_x()),
            width,
            _grip: grip,
        });
        Ok(())
    }

    fn widen_find(&mut self, side: Side, across: f64) -> Result<(), Error> {
        let Finding { view, widening, .. } = &mut self.finding[at(side)];
        // The pointer is only followed while the widget is held, so both are there.
        let view = view.as_mut().ok_or(Error::Missing("find widget"))?;
        let widening = widening
            .as_ref()
            .ok_or(Error::Missing("hold of the widget"))?;
        view.is_resized = true;
        #[expect(clippy::cast_precision_loss, reason = "a widget is far smaller")]
        let (width, narrowest) = (widening.width as f64 + widening.from - across, WIDTH as f64);
        let widest = window()?
            .get_computed_style(&view.root)?
            .and_then(|style| style.get_property_value("max-width").ok())
            .and_then(|widest| widest.trim_end_matches("px").parse::<f64>().ok())
            .unwrap_or(0.0);
        if width < narrowest || width > widest {
            return Ok(());
        }
        view.root
            .style()
            .set_property("width", &format!("{width}px"))?;
        // The field does not wrap, so a new width changes no height.
        view.lay_out_field()?;
        Ok(())
    }

    fn reset_find_width(&mut self, side: Side) -> Result<(), Error> {
        let width = self.pane(side).sizes().width;
        let view = self.own_view(side)?;
        let now = i64::from(view.root.offset_width());
        if now < WIDTH {
            return Ok(());
        }
        let is_usual = !view.is_resized || now == WIDTH;
        view.is_resized |= is_usual;
        let width = if is_usual {
            width - RIGHT - LEFT
        } else {
            WIDTH
        };
        view.root
            .style()
            .set_property("width", &format!("{width}px"))?;
        view.lay_out_field()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{FindMemory, Known, LanguageId};

    /// Monaco loads its colors of JSON with the first JSON file, for all viewers and for good.
    #[test]
    fn json_is_known_since_a_file_of_it_was_opened() {
        let memory = FindMemory::default();
        let of_another_viewer = memory.clone();
        assert_eq!(memory.known(), Known { json: false });
        assert_eq!(
            memory.open(LanguageId::new("markdown")),
            Known { json: false }
        );
        assert_eq!(memory.open(LanguageId::new("json")), Known { json: true });
        memory.open(LanguageId::new("markdown"));
        assert_eq!(of_another_viewer.known(), Known { json: true });
    }
}
