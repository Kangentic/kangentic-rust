//! What the app asks of the viewer besides showing two texts: marks and texts of its own, where things are, and going
//! back to where the reader was.

use web_sys::HtmlElement;

use super::Error;
use super::diff::{BOTH, DiffEditor, Side, State, at};
use super::input::hover::Hint;
use super::input::target::{Pointer, Target};
use crate::ranges::{LineRange, Position, Range};
use crate::view::cursor::Selection;
use crate::view::draw::overlays::Decoration;
use crate::view::pane::{Injections, Owner, Pane, ROW_HEIGHT, Sizes};
use crate::view::scroll::{Reveal, Room};
use crate::view::text::wrap::{Injected, Side as BreakSide};

/// A text of the app before a line, such as who wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub line: usize,
    pub text: String,
    pub class: &'static str,
    /// Told when the pointer rests on it.
    pub hint: Option<Hint>,
}

/// What a press or the pointer is on, as far as the app has to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// The number of a line.
    Number(usize),
    /// Beside the lines between two others. It has the line above, and as in the original that is the first line when
    /// there is none above.
    ZoneMargin(usize),
    Elsewhere,
}

/// Where a line is, from the top of what is seen of its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinePlace {
    pub top: i64,
    pub height: i64,
}

/// What one text shows: its selection, and its first line in view with how far the view starts below that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SavedSide {
    /// The main one is first.
    selections: Vec<Selection>,
    across: i64,
    first: Position,
    distance: i64,
    /// How far down it is scrolled, when the room of its find widget is in view.
    find_zone_at: Option<i64>,
}

/// Where the reader was. It fits other texts too, as those after a change of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedView {
    sides: [SavedSide; 2],
    /// The lines that are hidden, once the texts were compared.
    pub folds: Option<Vec<LineRange>>,
}

fn top_of(pane: &Pane, place: Position) -> i64 {
    let row = pane
        .rows()
        .to_rows(pane.text(), place, BreakSide::Either)
        .line;
    i64::try_from(pane.layout().top(row)).unwrap_or(0)
}

impl SavedSide {
    /// `ViewModel.saveState`
    pub(super) fn of(pane: &Pane, shows_find_zone: bool) -> Self {
        let (across, down) = pane.scroll_position();
        let rows = pane.rows();
        let row = pane.layout().row_at(usize::try_from(down).unwrap_or(0));
        let first = rows.to_text(pane.text(), Position::new(row, rows.first_column(row)));
        Self {
            selections: pane.cursors().selections().collect(),
            across,
            first,
            distance: down - i64::try_from(pane.layout().top(row)).unwrap_or(0),
            find_zone_at: shows_find_zone.then_some(down),
        }
    }
}

impl State {
    /// What the pointer is on, in the words of the app.
    pub(super) fn spot(&self, side: Side, pointer: &Pointer, target: &Target) -> Spot {
        let view = &self.sides[at(side)];
        match target {
            Target::Numbers(place) => Spot::Number(view.place_in_text(*place).line),
            Target::Zone(zone) if view.is_in_margin(pointer) => {
                let row = zone.before.map_or(1, |place| place.line);
                Spot::ZoneMargin(view.place_in_text(Position::new(row, 1)).line)
            }
            _ => Spot::Elsewhere,
        }
    }

    fn restore(&mut self, saved: &SavedView) -> Result<(), Error> {
        for (side, own) in BOTH.into_iter().zip(&saved.sides) {
            self.restore_side(side, own)?;
        }
        if let Some(folds) = &saved.folds {
            self.restore_folds(folds)?;
        }
        Ok(())
    }

    pub(super) fn restore_side(&mut self, side: Side, own: &SavedSide) -> Result<(), Error> {
        self.side(side)
            .pane
            .select_several(own.selections.iter().copied());
        self.follow_cursors()?;
        if let Some(down) = own.find_zone_at {
            self.bring_find_zone(side, Some(down))?;
        }
        let pane = self.pane(side);
        let first = pane.text().valid(own.first);
        let down = top_of(pane, first) + own.distance;
        self.scroll(side, Some(own.across), Some(down));
        self.follow_scrolls()?;
        Ok(())
    }

    fn restore_folds(&mut self, folds: &[LineRange]) -> Result<(), Error> {
        self.folds.restore(folds);
        self.fold()
    }
}

impl DiffEditor {
    /// The element of one text: `getDomNode`.
    #[must_use]
    pub fn element(&self, side: Side) -> HtmlElement {
        self.with(|state| state.sides[at(side)].editor.element.clone())
    }

    #[must_use]
    pub fn selection(&self, side: Side) -> Selection {
        self.with(|state| state.pane(side).selection())
    }

    #[must_use]
    pub fn font_family(&self) -> String {
        self.with(|state| state.options.font_family.clone())
    }

    #[must_use]
    pub fn sizes(&self, side: Side) -> Sizes {
        self.with(|state| state.pane(side).sizes())
    }

    /// How high all of a text is, with what is between its lines: `getScrollHeight`.
    #[must_use]
    pub fn scroll_height(&self, side: Side) -> i64 {
        self.with(|state| state.pane(side).down().content())
    }

    #[must_use]
    pub fn line_count(&self, side: Side) -> usize {
        self.with(|state| state.pane(side).text().count())
    }

    /// A whole text, with every line ended in the same way: `getValue`.
    #[must_use]
    pub fn text(&self, side: Side) -> String {
        self.with(|state| {
            let text = state.pane(side).text();
            let whole = Range::new(Position::new(1, 1), text.end());
            text.between(whole, text.line_end())
        })
    }

    /// The lines that are seen whole.
    #[must_use]
    pub fn visible_lines(&self, side: Side) -> Vec<LineRange> {
        self.with(|state| state.pane(side).visible_lines())
    }

    /// Where a line is now: `getScrolledVisiblePosition`. As there, what waits for a frame is drawn before this comes back.
    #[must_use]
    pub fn line_place(&self, side: Side, line: usize) -> LinePlace {
        let place = self.with(|state| {
            let pane = state.pane(side);
            let place = pane.text().valid(Position::new(line, 1));
            LinePlace {
                top: top_of(pane, place) - pane.down().position(),
                height: i64::try_from(ROW_HEIGHT).unwrap_or(0),
            }
        });
        self.act(State::draw_now);
        place
    }

    /// How far down a line is from the top of all of its text: `getTopForLineNumber`. It draws nothing.
    #[must_use]
    pub fn line_top(&self, side: Side, line: usize) -> i64 {
        self.with(|state| {
            let pane = state.pane(side);
            top_of(pane, pane.text().valid(Position::new(line, 1)))
        })
    }

    /// What is at a place of the window: `getTargetAtClientPoint`.
    #[must_use]
    pub fn spot_at(&self, side: Side, across: f64, down: f64) -> Spot {
        self.with(|state| {
            let view = &state.sides[at(side)];
            let pointer = view.pointer_at(across, down);
            state.spot(side, &pointer, &view.target(&pointer, None))
        })
    }

    /// Whether what is typed goes to a text: `hasTextFocus`.
    #[must_use]
    pub fn has_focus(&self, side: Side) -> bool {
        self.with(|state| state.sides[at(side)].is_focused)
    }

    pub fn focus(&self, side: Side) {
        self.act(move |state| state.focus(side));
    }

    #[must_use]
    pub fn cursor(&self, side: Side) -> Position {
        self.with(|state| state.pane(side).selection().cursor)
    }

    /// The selected text, with the line ends of its file.
    #[must_use]
    pub fn selected_text(&self, side: Side) -> String {
        self.with(|state| {
            let pane = state.pane(side);
            let text = pane.text();
            text.between(pane.selection().range(), text.line_end())
        })
    }

    /// Selects from one place to another, and does not scroll there.
    pub fn select(&self, side: Side, anchor: Position, cursor: Position) {
        self.act(move |state| {
            state.side(side).pane.select(Selection { anchor, cursor });
            state.wants_frame = true;
            Ok(())
        });
    }

    pub fn select_all(&self, side: Side) {
        let end = self.with(|state| state.pane(side).text().end());
        self.select(side, Position::new(1, 1), end);
    }

    /// Scrolls so that a line is in the middle: `revealLineInCenter`.
    pub fn show_in_center(&self, side: Side, line: usize) {
        self.act(move |state| {
            let place = Position::new(line, 1);
            let pane = &mut state.side(side).pane;
            let place = pane.text().valid(place);
            pane.reveal(Range::new(place, place), Reveal::Center, Room::Usual);
            Ok(())
        });
    }

    /// Marks a text. All that the app marked in it before goes.
    pub fn mark(&self, side: Side, marks: Vec<Decoration>) {
        self.act(move |state| {
            state.side(side).pane.mark(Owner::App, marks);
            state.wants_frame = true;
            Ok(())
        });
    }

    /// Writes texts before lines. All that the app wrote in that text before goes.
    pub fn annotate(&self, side: Side, notes: Vec<Note>) {
        self.act(move |state| {
            let mut injections = Injections::new();
            let mut hints = Vec::new();
            for note in notes {
                hints.extend(note.hint.map(|hint| hint.at_start_of(note.line)));
                injections.entry(note.line).or_default().push(Injected {
                    offset: 0,
                    text: note.text.encode_utf16().collect(),
                    class: note.class.into(),
                    affects_letter_spacing: false,
                    width: None,
                });
            }
            state.hovering[at(side)].hints = hints;
            let view = state.side(side);
            if view.pane.inject(Owner::App, injections) {
                // Where lines wrap, this can make some of them higher. The original does not put the two texts beside
                // each other again for it.
                view.place_zones();
                state.wants_frame = true;
            }
            Ok(())
        });
    }

    #[must_use]
    pub fn save_view(&self) -> SavedView {
        self.with(|state| SavedView {
            sides: BOTH.map(|side| SavedSide::of(state.pane(side), state.shows_find_zone(side))),
            folds: state.folds.saved(),
        })
    }

    pub fn restore_view(&self, saved: SavedView) {
        self.act(move |state| state.restore(&saved));
    }

    /// Hides the lines again that were hidden in a view, and no others. As the app does it with the original, all the
    /// rest goes back to where it is, and that shows a hidden line with a cursor in it.
    pub fn restore_folds(&self, folds: Vec<LineRange>) {
        let mut view = self.save_view();
        view.folds = Some(folds);
        self.restore_view(view);
    }

    /// Whether there is a bar for hidden lines.
    #[must_use]
    pub fn is_folded(&self) -> bool {
        self.with(|state| state.sides.iter().any(|side| !side.bars.is_empty()))
    }

    /// Colors all of a text at once, instead of in pieces.
    pub fn color_now(&self, side: Side) {
        self.act(move |state| state.color_now(side));
    }

    /// Makes the lines between the lines anew, such as deleted ones that have their colors only now.
    pub fn align_again(&self) {
        self.act(State::align);
    }

    /// Takes the size of its element now, instead of once the browser tells of it: `layout`.
    pub fn fit(&self) {
        self.act(State::fit);
    }

    /// Lets both texts be side by side again after the viewer was made wider by hand.
    pub fn rearm_side_by_side(&self) {
        self.act(|state| {
            state.stays_inline = false;
            state.lay_out_again()
        });
    }
}
