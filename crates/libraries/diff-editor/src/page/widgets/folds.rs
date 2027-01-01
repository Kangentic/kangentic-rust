//! The bars that stand for hidden lines, and how they are opened. A port of `hideUnchangedRegionsFeature.js`.

use std::rc::Weak;

use wasm_bindgen::JsCast;
use web_sys::{Element, MouseEvent};

use crate::page::diff::{BOTH, Inner, Side, State, act, at};
use crate::page::dom::listen::{Listener, Order};
use crate::page::dom::node::Node;
use crate::page::input::mouse::target_of;
use crate::page::side::{Maker, SideView, ViewZone};
use crate::page::{Error, window};
use crate::ranges::{LineRange, Position, Range};
use crate::view::cursor::cursors::Cursors;
use crate::view::diff::folds::{End, Fold, From, HeldEnd, Moves, marks_of};
use crate::view::draw::layout::VisibleRows;
use crate::view::pane::Owner;

const LEFT_BUTTON: i16 = 0;
const RIGHT_BUTTON: i16 = 2;
const BAR_HEIGHT: usize = 24;
/// Where a bar is that is not in view.
const FAR_AWAY: i64 = -1_000_000;

/// The bar in one of the two texts.
pub(in crate::page) struct FoldBar {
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
pub(in crate::page) struct Barred {
    is_side_by_side: bool,
    /// The place of each fold in the list, where its lines start on both sides, and how many they are.
    folds: Vec<[usize; 4]>,
}

/// An end of a fold that is being dragged.
pub(in crate::page) struct Folding {
    side: Side,
    held: HeldEnd,
    _listeners: Vec<Listener>,
}

fn end_index(end: End) -> usize {
    match end {
        End::Top => 0,
        End::Bottom => 1,
    }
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
            listeners.push(Listener::on(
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
            ));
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
                listeners.push(Listener::on(
                    &target.element,
                    name,
                    Order::Usual,
                    // The browser tells of another button by another name.
                    move |event: &MouseEvent| {
                        event.prevent_default();
                        act(&itself, move |state| {
                            state.change_fold(fold, Fold::show_all)
                        });
                    },
                ));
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
            let moves = fold.moves(end).classes();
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
    pub(in crate::page) fn draw_bars(&mut self, view: &VisibleRows) {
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
            let side = crate::view::text::wrap::Side::Either;
            pane.layout()
                .top(pane.rows().to_rows(pane.text(), place, side).line)
        };
        i64::try_from(top).unwrap_or(0)
    }
}

impl State {
    /// The folds that are hidden now.
    fn shown_folds(&self) -> &[Fold] {
        if self.options.hides_unchanged {
            self.folds.shown(self.pane(Side::Modified).text().count())
        } else {
            &[]
        }
    }

    /// Hides the unchanged lines, or shows them. What was at the top of the view stays there if it can.
    pub(in crate::page) fn fold(&mut self) -> Result<(), Error> {
        self.folds.join_touching();
        self.wants_frame = true;
        self.wants_overview = true;
        for side in BOTH {
            let folds = self.shown_folds();
            let hidden: Vec<LineRange> = folds
                .iter()
                .map(|fold| fold.hidden()[at(side)])
                .filter(|range| !range.is_empty())
                .collect();
            let marks = marks_of(folds, at(side));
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
                    let (own, count) = ((side, *index, zone), fold.hidden_count());
                    let bar = FoldBar::new(&itself, own, has_label, count)?;
                    view.overlay.add(&bar.widget)?;
                    view.bars.push(bar);
                }
            }
            self.barred = Some(known);
        }
        let folding = self.folding.as_ref();
        let pressed = folding.map(|folding| (folding.side, folding.held.fold, folding.held.end));
        let dragged = pressed
            .and_then(|(_, index, end)| Some((folds.iter().find(|(own, _)| *own == index)?, end)));
        let dragged = dragged.map(|((_, fold), end)| fold.moves(end));
        let theme = self.options.theme;
        for side in BOTH {
            let view = &mut self.sides[at(side)];
            let mut places = Vec::with_capacity(folds.len());
            for (bar, (index, fold)) in view.bars.iter_mut().zip(&folds) {
                let end = pressed.filter(|(own, fold, _)| (*own, *fold) == (side, *index));
                bar.update(fold, end.map(|(_, _, end)| end));
                places.push((bar.zone, fold.hidden()[at(side)].start - 1));
            }
            for (zone, after) in places {
                if let Some(zone) = view.zone_mut(zone) {
                    zone.after = after;
                }
            }
            let class = dragged.map(Moves::classes);
            let class = class.map(|moves| format!(" draggingUnchangedRegion{moves}"));
            view.drag_class = class.unwrap_or_default();
            view.set_theme(theme);
        }
        Ok(())
    }

    /// Forgets the bars, so that they are made anew.
    pub(in crate::page) fn forget_fold_bars(&mut self) {
        self.barred = None;
        self.folding = None;
    }

    fn change_fold(&mut self, index: usize, change: impl FnOnce(&mut Fold)) -> Result<(), Error> {
        self.folds.change(index, change);
        self.fold()
    }

    /// Changes a fold while what is below it stays where it is: `_runWithLowerScrollAnchor`.
    fn change_fold_above(
        &mut self,
        side: Side,
        index: usize,
        change: impl FnOnce(&mut Fold),
    ) -> Result<(), Error> {
        let line = self.folds.below(index)[at(side)];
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
        let held = self.folds.hold(index, end, from);
        let held = held.ok_or(Error::Missing("fold"))?;
        let window = window()?;
        let (moved, ended) = (Weak::clone(&self.itself), Weak::clone(&self.itself));
        let listeners = vec![
            Listener::on(
                &window,
                "mousemove",
                Order::Usual,
                move |event: &MouseEvent| {
                    let down = f64::from(event.client_y());
                    act(&moved, move |state| state.go_on_folding(down));
                },
            ),
            Listener::on(&window, "mouseup", Order::Usual, move |_: &MouseEvent| {
                act(&ended, Self::stop_folding);
            }),
        ];
        self.folding = Some(Folding {
            side,
            held,
            _listeners: listeners,
        });
        self.fold()
    }

    fn go_on_folding(&mut self, down: f64) -> Result<(), Error> {
        let folding = self.folding.as_mut();
        let folding = folding.ok_or(Error::Missing("fold"))?;
        let count = folding.held.count_at(down);
        let (side, HeldEnd { fold, end, .. }) = (folding.side, folding.held);
        let show = move |fold: &mut Fold| fold.show_at(end, count);
        if end == End::Top {
            return self.change_fold(fold, show);
        }
        if !self.folds.shows_below(fold, count) {
            self.change_fold_above(side, fold, show)?;
        }
        Ok(())
    }

    fn stop_folding(&mut self) -> Result<(), Error> {
        let folding = self.folding.take();
        let Folding { side, held, .. } = folding.ok_or(Error::Missing("fold"))?;
        let finish = move |fold: &mut Fold| held.finish(fold);
        if held.keeps_below() {
            self.change_fold_above(side, held.fold, finish)
        } else {
            self.change_fold(held.fold, finish)
        }
    }

    /// Hides the lines of a fold again when its sign in the margin was clicked.
    pub(in crate::page) fn mouse_up(
        &mut self,
        side: Side,
        event: &MouseEvent,
    ) -> Result<(), Error> {
        let is_sign = |element: &Element| {
            event.button() != RIGHT_BUTTON && element.class_name().contains("fold-unchanged")
        };
        let view = &self.sides[at(side)];
        let line = target_of(event).filter(is_sign).and_then(|sign| {
            let place = view.target(&view.pointer(event), Some(&sign)).place()?;
            Some(view.place_in_text(place).line)
        });
        let is_here = |line| {
            let mut folds = self.shown_folds().iter();
            folds.position(|fold| fold.lines()[at(side)].contains(line))
        };
        let Some(index) = line.and_then(is_here) else {
            return Ok(());
        };
        event.stop_propagation();
        event.prevent_default();
        self.change_fold(index, Fold::hide_all)
    }

    /// Shows the lines a cursor went to.
    pub(in crate::page) fn follow_cursors(&mut self) -> Result<(), Error> {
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
    pub(in crate::page) fn cursors_now(&self) -> [Cursors; 2] {
        BOTH.map(|side| self.pane(side).cursors().clone())
    }
}
