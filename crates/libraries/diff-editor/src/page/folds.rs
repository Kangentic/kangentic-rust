//! The bars that stand for hidden lines, and how they are opened. A port of `hideUnchangedRegionsFeature.js`.

use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use web_sys::{Element, MouseEvent};

use super::diff::{BOTH, Inner, Side, State, act, at};
use super::listen::{Listener, Order};
use super::node::Node;
use super::side::{Maker, SideView, ViewZone};
use super::{Error, window};
use crate::ranges::{LineRange, Position, Range};
use crate::view::cursors::Cursors;
use crate::view::folds::{End, Fold, From};
use crate::view::layout::VisibleRows;
use crate::view::overlays::{Decoration, Look};
use crate::view::pane::{Owner, ROW_HEIGHT};
use crate::view::wrap::as_float;

const LEFT_BUTTON: i16 = 0;
const RIGHT_BUTTON: i16 = 2;
const BAR_HEIGHT: usize = 24;
/// `revealLineCount`
const SHOWN_AT_ONCE: usize = 20;
/// Further than this a press is a drag, in pixels.
const DRAG_FROM: f64 = 2.0;
/// Where a bar is that is not in view.
const FAR_AWAY: i64 = -1_000_000;

/// The bar in one of the two texts.
pub(super) struct FoldBar {
    zone: usize,
    widget: Node,
    lines: Node,
    ends: [Node; 2],
    /// The part over the margin, and the text. The original has neither when both texts are shown in one.
    label: Option<(Node, Element)>,
    _listeners: Vec<Listener>,
}

/// Which bars there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Barred {
    is_side_by_side: bool,
    /// The place of each fold in the list, where its lines start on both sides, and how many they are.
    folds: Vec<[usize; 4]>,
}

/// An end of a fold that is being dragged.
pub(super) struct Folding {
    side: Side,
    fold: usize,
    end: End,
    from: f64,
    /// How many lines were shown there when it was pressed.
    count: usize,
    has_moved: bool,
    _listeners: Vec<Listener>,
}

fn end_index(end: End) -> usize {
    match end {
        End::Top => 0,
        End::Bottom => 1,
    }
}

fn lines_of(fold: &Fold, side: Side) -> LineRange {
    match side {
        Side::Original => fold.original_lines(),
        Side::Modified => fold.modified_lines(),
    }
}

fn hidden_of(fold: &Fold, side: Side) -> LineRange {
    match side {
        Side::Original => fold.hidden_original(),
        Side::Modified => fold.hidden_modified(),
    }
}

/// Whether an end can go up and down.
fn moves(fold: &Fold, end: End) -> (bool, bool) {
    let has_hidden = fold.hidden_count() > 0;
    match end {
        End::Top => (fold.top > 0, has_hidden),
        End::Bottom => (has_hidden, fold.bottom > 0),
    }
}

fn move_classes((up, down): (bool, bool)) -> String {
    let name = |is_there: bool, name: &'static str| if is_there { name } else { "" };
    format!(
        "{}{}",
        name(up, " canMoveTop"),
        name(down, " canMoveBottom")
    )
}

impl FoldBar {
    fn new(
        itself: &Weak<Inner>,
        (side, fold, zone): (Side, usize, usize),
        has_label: bool,
        count: usize,
    ) -> Result<Self, Error> {
        let mut widget = Node::new("div", "diff-hidden-lines-widget")?;
        widget.style("position", "absolute");
        let lines = Node::new("div", "diff-hidden-lines")?;
        let ends = [Node::new("div", "top")?, Node::new("div", "bottom")?];
        ends[0].attribute("title", "Click or drag to show more above")?;
        ends[1].attribute("title", "Click or drag to show more below")?;
        ends[1].attribute("role", "button")?;
        let mut listeners = Vec::new();
        for end in [End::Top, End::Bottom] {
            let itself = Weak::clone(itself);
            let target = &ends[end_index(end)].element;
            listeners.push(Listener::new(
                target,
                "mousedown",
                Order::Usual,
                move |event: &MouseEvent| {
                    if event.button() != LEFT_BUTTON {
                        return;
                    }
                    event.prevent_default();
                    let from = f64::from(event.client_y());
                    act(&itself, move |state| {
                        state.start_folding(side, fold, end, from)
                    });
                },
            )?);
        }

        let mut center = Node::new("div", "center")?;
        center.style("display", "flex");
        let mut first = Node::new("div", "first")?;
        first.styles(&[
            ("display", "flex"),
            ("align-items", "center"),
            ("flex-shrink", "0"),
        ]);
        let mut row = Node::new("div", "content-row")?;
        row.styles(&[
            ("display", "flex"),
            ("justify-content", "center"),
            ("align-items", "center"),
        ]);
        for child in [&Node::new("div", "disclosure-toggle")?, &first, &row] {
            center.add(child)?;
        }
        let label = if has_label {
            let control = Node::new("span", "line-number-control")?;
            control.attribute("aria-hidden", "true")?;
            let button = Node::new("a", "default-control")?;
            button.attribute("title", "Show Unchanged Region")?;
            button.attribute("role", "button")?;
            button.add(&Node::new("span", "codicon codicon-unfold")?)?;
            first.add(&control)?;
            first.add(&button)?;
            let text = Node::new("span", "")?;
            text.attribute("title", "Double click to unfold")?;
            text.element.set_text_content(Some(&hidden_lines(count)));
            row.add(&text)?;
            for (target, name) in [(&button, "click"), (&text, "dblclick")] {
                let itself = Weak::clone(itself);
                listeners.push(Listener::new(
                    &target.element,
                    name,
                    Order::Usual,
                    move |event: &MouseEvent| {
                        if event.button() == LEFT_BUTTON {
                            event.prevent_default();
                            act(&itself, move |state| {
                                state.change_fold(fold, Fold::show_all)
                            });
                        }
                    },
                )?);
            }
            Some((first, text.element.unchecked_into()))
        } else {
            None
        };
        for child in [&ends[0], &center, &ends[1]] {
            lines.add(child)?;
        }
        widget.add(&lines)?;
        Ok(Self {
            zone,
            widget,
            lines,
            ends,
            label,
            _listeners: listeners,
        })
    }

    /// Shows what the fold is like now. `dragged` is the end of it that was pressed on this very bar.
    fn update(&mut self, fold: &Fold, dragged: Option<End>) {
        for (end, name) in [(End::Top, "top"), (End::Bottom, "bottom")] {
            let dragging = if dragged == Some(end) {
                " dragging"
            } else {
                ""
            };
            let moves = move_classes(moves(fold, end));
            self.ends[end_index(end)].class(&format!("{name}{moves}{dragging}"));
        }
        self.lines.class(if dragged.is_some() {
            "diff-hidden-lines dragging"
        } else {
            "diff-hidden-lines"
        });
        if let Some((_, text)) = &self.label {
            text.set_text_content(Some(&hidden_lines(fold.hidden_count())));
        }
    }
}

impl Drop for FoldBar {
    fn drop(&mut self) {
        self.widget.element.remove();
    }
}

fn hidden_lines(count: usize) -> String {
    format!("{count} hidden lines")
}

impl SideView {
    /// Puts the bars where their zones are.
    pub(super) fn draw_bars(&mut self, view: &VisibleRows) {
        let position = self.pane.down().position();
        let margin = self.pane.sizes().margin;
        let top_of = |bar: &FoldBar| self.zone(bar.zone).and_then(|zone| zone.top_in(view));
        let tops: Vec<_> = self.bars.iter().map(top_of).collect();
        for (bar, top) in self.bars.iter_mut().zip(tops) {
            let top = top.unwrap_or(FAR_AWAY);
            bar.widget.pixels("height", BAR_HEIGHT);
            bar.widget.pixels("top", top - position);
            if let Some((first, _)) = &mut bar.label {
                first.pixels("width", margin);
            }
        }
    }

    /// Where a line starts, or the end of the text for a line after the last.
    fn top_of_line(&self, line: usize) -> i64 {
        let pane = &self.pane;
        let top = if line > pane.text().count() {
            pane.layout().height()
        } else {
            let place = Position::new(line, 1);
            let side = crate::view::wrap::Side::Either;
            pane.layout()
                .top(pane.rows().to_rows(pane.text(), place, side).line)
        };
        i64::try_from(top).unwrap_or(0)
    }
}

impl State {
    /// The folds that are hidden now. One that is all of the text does not count.
    fn shown_folds(&self) -> &[Fold] {
        let folds = self.folds.all();
        let count = self.pane(Side::Modified).text().count();
        let is_all = matches!(folds, [fold] if fold.modified == 1 && fold.count == count);
        if self.options.hides_unchanged && !is_all {
            folds
        } else {
            &[]
        }
    }

    /// Hides the unchanged lines, or shows them. What was at the top of the view stays there if it can.
    pub(super) fn fold(&mut self) -> Result<(), Error> {
        self.folds.join_touching();
        self.wants_frame = true;
        self.wants_overview = true;
        for side in BOTH {
            let folds = self.shown_folds();
            let hidden: Vec<LineRange> = folds
                .iter()
                .map(|fold| hidden_of(fold, side))
                .filter(|range| !range.is_empty())
                .collect();
            let marks = marks_of(folds, side);
            let view = self.side(side);
            view.pane.mark(Owner::Folds, marks);
            view.pane.hide(&hidden);
            self.follow_scrolls()?;
        }
        self.show_fold_bars()?;
        for side in &mut self.sides {
            side.place_zones();
        }
        Ok(())
    }

    /// Makes the bars again when there are others than before.
    fn show_fold_bars(&mut self) -> Result<(), Error> {
        let folds: Vec<(usize, Fold)> = self
            .shown_folds()
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, fold)| !fold.is_open())
            .collect();
        let places = folds.iter();
        let known = Barred {
            is_side_by_side: self.is_side_by_side,
            folds: places
                .map(|(index, fold)| [*index, fold.original, fold.modified, fold.count])
                .collect(),
        };
        if self.barred.as_ref() != Some(&known) {
            for side in BOTH {
                let has_label = self.is_side_by_side || side == Side::Modified;
                let itself = Weak::clone(&self.itself);
                let view = self.side(side);
                view.bars.clear();
                view.remove_zones(|zone| zone.maker == Maker::Folds);
                for (index, fold) in &folds {
                    let mut zone =
                        ViewZone::new(0, BAR_HEIGHT, Node::new("div", "")?, Maker::Folds);
                    zone.takes_press = false;
                    let zone = view.add_zone(zone)?;
                    let bar = FoldBar::new(
                        &itself,
                        (side, *index, zone),
                        has_label,
                        fold.hidden_count(),
                    )?;
                    view.overlay.add(&bar.widget)?;
                    view.bars.push(bar);
                }
            }
            self.barred = Some(known);
        }
        let folding = self.folding.as_ref();
        let pressed = folding.map(|folding| (folding.side, folding.fold, folding.end));
        let dragged = pressed
            .and_then(|(_, index, end)| Some((folds.iter().find(|(own, _)| *own == index)?, end)));
        let dragged = dragged.map(|((_, fold), end)| moves(fold, end));
        let theme = self.options.theme;
        for side in BOTH {
            let view = &mut self.sides[at(side)];
            let mut places = Vec::with_capacity(folds.len());
            for (bar, (index, fold)) in view.bars.iter_mut().zip(&folds) {
                let end = pressed.filter(|(own, fold, _)| (*own, *fold) == (side, *index));
                bar.update(fold, end.map(|(_, _, end)| end));
                places.push((bar.zone, hidden_of(fold, side).start - 1));
            }
            for (zone, after) in places {
                if let Some(zone) = view.zone_mut(zone) {
                    zone.after = after;
                }
            }
            let class =
                dragged.map(|moves| format!(" draggingUnchangedRegion{}", move_classes(moves)));
            view.drag_class = class.unwrap_or_default();
            view.set_theme(theme);
        }
        Ok(())
    }

    /// Forgets the bars, so that they are made anew.
    pub(super) fn forget_fold_bars(&mut self) {
        self.barred = None;
        self.folding = None;
    }

    fn change_fold(&mut self, index: usize, change: impl FnOnce(&mut Fold)) -> Result<(), Error> {
        if let Some(fold) = self.folds.get_mut(index) {
            change(fold);
            self.fold()?;
        }
        Ok(())
    }

    /// Changes a fold while what is below it stays where it is: `_runWithLowerScrollAnchor`.
    fn change_fold_above(
        &mut self,
        side: Side,
        index: usize,
        change: impl FnOnce(&mut Fold),
    ) -> Result<(), Error> {
        let Some(line) = self
            .folds
            .all()
            .get(index)
            .map(|fold| lines_of(fold, side).end)
        else {
            return Ok(());
        };
        let position = self.pane(side).down().position();
        let top = self.sides[at(side)].top_of_line(line);
        self.change_fold(index, change)?;
        let moved = self.sides[at(side)].top_of_line(line) - top;
        self.scroll(side, None, Some(position + moved));
        Ok(())
    }

    fn start_folding(
        &mut self,
        side: Side,
        index: usize,
        end: End,
        from: f64,
    ) -> Result<(), Error> {
        let Some(fold) = self.folds.get_mut(index) else {
            return Ok(());
        };
        fold.dragged = Some(end);
        let count = match end {
            End::Top => fold.top,
            End::Bottom => fold.bottom,
        };
        let window = window()?;
        let (moved, ended) = (Weak::clone(&self.itself), Weak::clone(&self.itself));
        let listeners = vec![
            Listener::new(
                &window,
                "mousemove",
                Order::Usual,
                move |event: &MouseEvent| {
                    let down = f64::from(event.client_y());
                    act(&moved, move |state| state.go_on_folding(down));
                },
            )?,
            Listener::new(&window, "mouseup", Order::Usual, move |_: &MouseEvent| {
                act(&ended, Self::stop_folding);
            })?,
        ];
        self.folding = Some(Folding {
            side,
            fold: index,
            end,
            from,
            count,
            has_moved: false,
            _listeners: listeners,
        });
        self.fold()
    }

    fn go_on_folding(&mut self, down: f64) -> Result<(), Error> {
        let Some(folding) = &mut self.folding else {
            return Ok(());
        };
        let distance = down - folding.from;
        folding.has_moved |= distance.abs() > DRAG_FROM;
        let (side, index, end) = (folding.side, folding.fold, folding.end);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a window has far fewer rows"
        )]
        let rows = (distance / as_float(ROW_HEIGHT) + 0.5).floor() as isize;
        match end {
            End::Top => {
                let count = folding.count.saturating_add_signed(rows);
                self.change_fold(index, |fold| fold.show_at(End::Top, count))
            }
            End::Bottom => {
                let count = folding.count.saturating_add_signed(-rows);
                let fold = self.folds.all().get(index);
                let is_same =
                    fold.is_none_or(|fold| count.min(fold.count - fold.top) == fold.bottom);
                if is_same {
                    return Ok(());
                }
                self.change_fold_above(side, index, |fold| fold.show_at(End::Bottom, count))
            }
        }
    }

    fn stop_folding(&mut self) -> Result<(), Error> {
        let Some(Folding {
            side,
            fold: index,
            end,
            has_moved,
            ..
        }) = self.folding.take()
        else {
            return Ok(());
        };
        let finish = move |fold: &mut Fold| {
            fold.dragged = None;
            if !has_moved {
                fold.show_more(end, SHOWN_AT_ONCE);
            }
        };
        if end == End::Bottom && !has_moved {
            self.change_fold_above(side, index, finish)
        } else {
            self.change_fold(index, finish)
        }
    }

    /// Hides the lines of a fold again when its sign in the margin was clicked.
    pub(super) fn mouse_up(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        let element = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok());
        let is_sign = |element: &Element| element.class_name().contains("fold-unchanged");
        let Some(element) =
            element.filter(|element| event.button() != RIGHT_BUTTON && is_sign(element))
        else {
            return Ok(());
        };
        let view = &self.sides[at(side)];
        let Some(place) = view.target(&view.pointer(event), Some(&element)).place() else {
            return Ok(());
        };
        let line = view.place_in_text(place).line;
        let folds = self.shown_folds();
        let Some(index) = folds
            .iter()
            .position(|fold| lines_of(fold, side).contains(line))
        else {
            return Ok(());
        };
        event.stop_propagation();
        event.prevent_default();
        self.change_fold(index, Fold::hide_all)
    }

    /// Shows the lines a cursor went to.
    pub(super) fn follow_cursors(&mut self) -> Result<(), Error> {
        // To show a line moves the rows, and with them the cursor.
        for _ in 0..4 {
            let mut has_shown = false;
            for side in BOTH {
                let now = self.pane(side).cursors();
                let old = &self.cursors[at(side)];
                if old == now {
                    continue;
                }
                let is_same = old.are_same_in_text(now);
                let selects_same = old.selections().eq(now.selections());
                let main = now.main().selection().range();
                let selected: Vec<Range> = now.selections().map(|own| own.range()).collect();
                self.cursors[at(side)] = now.clone();
                if is_same {
                    continue;
                }
                self.quick_sees_cursor(side)?;
                if !selects_same {
                    self.check_find_session(side, false)?;
                    self.mark_for_cursor(side)?;
                    self.see_selection(side)?;
                    self.close_message(side)?;
                    if main.start.column != main.end.column {
                        self.forget_link(side);
                    }
                }
                let before = self.folds.clone();
                for line in selected
                    .iter()
                    .flat_map(|range| [range.start.line, range.end.line])
                {
                    match side {
                        Side::Original => self.folds.show_original(line),
                        Side::Modified => self.folds.show_modified(line, From::CloserEnd),
                    }
                }
                if self.folds != before {
                    has_shown = true;
                    self.fold()?;
                }
            }
            if !has_shown {
                break;
            }
        }
        Ok(())
    }

    /// A text that was replaced has its cursor at the start, which shows no line.
    pub(super) fn cursors_now(&self) -> [Cursors; 2] {
        BOTH.map(|side| self.pane(side).cursors().clone())
    }
}

/// Unchanged lines have a look of their own, and a sign to hide them again when they are all shown.
fn marks_of(folds: &[Fold], side: Side) -> Vec<Decoration> {
    let lines = Rc::new(Look {
        class: Some("diff-unchanged-lines".into()),
        is_whole_line: true,
        ..Look::default()
    });
    let sign = Rc::new(Look {
        glyph_class: Some("fold-unchanged codicon codicon-fold".into()),
        ..Look::default()
    });
    let all = folds.iter().map(|fold| {
        let range = lines_of(fold, side);
        Decoration {
            range: Range::new(
                Position::new(range.start, 1),
                Position::new(range.end - 1, usize::MAX),
            ),
            look: Rc::clone(&lines),
        }
    });
    let open = folds.iter().filter(|fold| fold.is_open()).map(|fold| {
        let start = Position::new(lines_of(fold, side).start, 1);
        Decoration {
            range: Range::new(start, start),
            look: Rc::clone(&sign),
        }
    });
    all.chain(open).collect()
}
