//! Presses and drags of the mouse: on a text, on a scrollbar, and on the bar between the texts. A port of
//! `mouseHandler.js`, `dragScrolling.js`, `globalPointerMoveMonitor.js`, `abstractScrollbar.js` and `sash.js`.

use std::rc::Weak;

use wasm_bindgen::JsCast;
use web_sys::{
    Element, Event as PageEvent, EventTarget, HtmlElement, KeyboardEvent, MouseEvent, PointerEvent,
};

use super::bar::{BarView, Direction};
use super::diff::{BOTH, Event, Inner, Side, State, act, at};
use super::font::Platform;
use super::listen::{Listener, Order};
use super::node::Node;
use super::side::SideView;
use super::target::{AtZone, Pointer, Target};
use super::timer::{Frame, Timer};
use super::{Error, document, now, window};
use crate::ranges::{Position, Range};
use crate::view::cursor::{Press, Selection, Shown};
use crate::view::cursors::Held;
use crate::view::pane::{ACROSS_BAR, DOWN_BAR, ROW_HEIGHT};
use crate::view::press::{Presses, speed_outside};
use crate::view::scroll::{Reveal, Room, float, round, whole};
use crate::view::wrap::as_float;

pub(super) const LEFT_BUTTON: i16 = 0;
const MIDDLE_BUTTON: i16 = 1;
/// Until the bar between the texts lights up under the mouse, in milliseconds.
pub(super) const HOVER_WAIT: i32 = 300;

/// What is down beside the button that selects. The middle one only counts by itself, and on Linux not at all.
fn held(event: &MouseEvent, middle: bool, columns: i64) -> Held {
    Held {
        middle,
        alt: event.alt_key(),
        shift: event.shift_key(),
        other: event.ctrl_key() || event.meta_key(),
        columns,
    }
}

/// Hears all moves of a pointer until it is let go: `GlobalPointerMoveMonitor`.
pub(super) struct Watch {
    element: Element,
    pointer: i32,
    _listeners: Vec<Listener>,
}

impl Watch {
    /// `buttons` are the ones that were down when it started.
    fn new(
        inner: &Weak<Inner>,
        element: &Element,
        (pointer, buttons): (i32, u16),
        moved: fn(&mut State, &PointerEvent) -> Result<(), Error>,
        ended: fn(&mut State) -> Result<(), Error>,
    ) -> Result<Self, Error> {
        // The browser refuses when the button is up again already. Then the window hears the pointer.
        let target: EventTarget = if element.set_pointer_capture(pointer).is_ok() {
            element.clone().into()
        } else {
            window()?.into()
        };
        let (on_move, on_end) = (Weak::clone(inner), Weak::clone(inner));
        let listeners = vec![
            Listener::new(
                &target,
                "pointermove",
                Order::Usual,
                move |event: &PointerEvent| {
                    let event = event.clone();
                    act(&on_move, move |state| {
                        if event.buttons() != buttons {
                            return ended(state);
                        }
                        event.prevent_default();
                        moved(state, &event)
                    });
                },
            )?,
            Listener::new(
                &target,
                "pointerup",
                Order::Usual,
                move |_: &PointerEvent| {
                    act(&on_end, ended);
                },
            )?,
        ];
        Ok(Self {
            element: element.clone(),
            pointer,
            _listeners: listeners,
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // It was let go already when this fails.
        self.element.release_pointer_capture(self.pointer).ok();
    }
}

/// On which side of the text the mouse is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Above,
    Below,
    Left,
    Right,
}

impl Edge {
    fn is_upright(self) -> bool {
        matches!(self, Self::Above | Self::Below)
    }
}

/// The mouse is outside while it selects, so the text scrolls.
#[derive(Clone, Copy, Debug)]
struct Outside {
    edge: Edge,
    distance: f64,
    place: Position,
    /// How many columns are left of the mouse.
    columns: i64,
}

/// Where a press or a move of the mouse goes.
enum Found {
    Inside {
        place: Position,
        is_injected: bool,
        columns: i64,
    },
    Outside(Outside),
}

/// A selection that is being made with the mouse.
struct Selecting {
    side: Side,
    count: usize,
    on_numbers: bool,
    /// The keys and the button that were down at the last move.
    held: Held,
    /// Where the mouse is across the window.
    across: f64,
    outside: Option<(Outside, f64)>,
    frame: Option<Frame>,
    height: i64,
    _watch: Watch,
    _keys: Listener,
}

/// A slider that is being dragged.
struct Sliding {
    side: Side,
    direction: Direction,
    _watch: Watch,
}

/// Something that makes a part wider, while it is being dragged.
pub(super) struct Grip {
    /// Makes the pointer keep its look wherever it goes.
    look: Node,
    _listeners: Vec<Listener>,
}

impl Grip {
    /// `moved` hears where the mouse is across the window, and `ended` has to let go of this.
    pub(super) fn new(
        inner: &Weak<Inner>,
        platform: Platform,
        moved: impl Fn(&mut State, f64) -> Result<(), Error> + Copy + 'static,
        ended: impl Fn(&mut State) -> Result<(), Error> + Copy + 'static,
    ) -> Result<Self, Error> {
        let look = Node::new("style", "")?;
        let pointer = if platform == Platform::Mac {
            "col-resize"
        } else {
            "ew-resize"
        };
        look.element
            .set_text_content(Some(&format!("* {{ cursor: {pointer} !important; }}")));
        let head = document()?.head().ok_or(Error::Missing("head"))?;
        let window = window()?;
        let (on_move, on_end) = (Weak::clone(inner), Weak::clone(inner));
        let listeners = vec![
            Listener::new(
                &window,
                "mousemove",
                Order::Usual,
                move |event: &MouseEvent| {
                    stop(event);
                    let across = f64::from(event.client_x());
                    act(&on_move, move |state| moved(state, across));
                },
            )?,
            Listener::new(
                &window,
                "mouseup",
                Order::Usual,
                move |event: &MouseEvent| {
                    stop(event);
                    act(&on_end, ended);
                },
            )?,
        ];
        head.append_child(&look.element)?;
        for_each_frame(|frame| frame.class_list().add_1("pointer-events-disabled").ok())?;
        Ok(Self {
            look,
            _listeners: listeners,
        })
    }
}

impl Drop for Grip {
    fn drop(&mut self) {
        self.look.element.remove();
        // Only a page that is gone has none.
        for_each_frame(|frame| frame.class_list().remove_1("pointer-events-disabled").ok()).ok();
    }
}

/// The bar between the texts, while it is being dragged.
struct Splitting {
    from: f64,
    sash_left: f64,
    _grip: Grip,
}

#[derive(Default)]
pub(super) struct Mouse {
    /// The pointer that went down last. A press does not say which it is.
    pointer: i32,
    presses: [Presses; 2],
    selecting: Option<Selecting>,
    sliding: Option<Sliding>,
    splitting: Option<Splitting>,
    hovering: Option<Timer>,
}

pub(super) fn target_of(event: &PageEvent) -> Option<Element> {
    event.target()?.dyn_into().ok()
}

pub(super) fn stop(event: &PageEvent) {
    event.prevent_default();
    event.stop_propagation();
}

impl SideView {
    fn bar(&mut self, direction: Direction) -> &mut BarView {
        match direction {
            Direction::Across => &mut self.across,
            Direction::Down => &mut self.down,
        }
    }

    /// Past a zone it goes on in the direction the selection was started from: `_helpPositionJumpOverViewZone`.
    fn past_zone(&self, zone: &AtZone) -> Option<Position> {
        let (before, after) = (zone.before?, zone.after?);
        let anchor = self.pane.selection_in_rows().anchor;
        Some(if before < anchor { before } else { after })
    }

    /// How many columns are left of the mouse: `_getMouseColumn`. The place it is on says so, but not at the end of a
    /// row, where the mouse can be further.
    fn columns_at(&self, pointer: &Pointer, place: Option<Position>) -> i64 {
        let by_place = place.and_then(|place| self.pane.columns_before(place));
        by_place.unwrap_or_else(|| {
            let sizes = self.pane.sizes();
            let across = float(self.pane.across().position() - sizes.margin) + pointer.own_across;
            whole(round(across / self.pane.font().half)).max(0)
        })
    }

    /// `_getPositionOutsideEditor`
    fn outside(&self, pointer: &Pointer) -> Option<Outside> {
        let bottom = pointer.top + pointer.height;
        let sizes = self.pane.sizes();
        let position = float(self.pane.down().position());
        let columns = self.columns_at(pointer, None);
        let over_zone = |height: f64| self.zone_at(height).and_then(|zone| self.past_zone(&zone));
        if pointer.down < pointer.top {
            let distance = pointer.top - pointer.down;
            let height = (position - distance).max(0.0);
            let place = over_zone(height).unwrap_or_else(|| Position::new(self.row_at(height), 1));
            return Some(Outside {
                edge: Edge::Above,
                distance,
                place,
                columns,
            });
        }
        let height = position + pointer.own_down;
        if pointer.down > bottom {
            let place = over_zone(height).unwrap_or_else(|| self.end_of_row(self.row_at(height)));
            return Some(Outside {
                edge: Edge::Below,
                distance: pointer.down - bottom,
                place,
                columns,
            });
        }
        let (left, right) = (float(sizes.margin), float(sizes.width - DOWN_BAR));
        if pointer.own_across <= left {
            return Some(Outside {
                edge: Edge::Left,
                distance: left - pointer.own_across,
                place: Position::new(self.row_at(height), 1),
                columns,
            });
        }
        (pointer.own_across >= right).then(|| Outside {
            edge: Edge::Right,
            distance: pointer.own_across - right,
            place: self.end_of_row(self.row_at(height)),
            columns,
        })
    }

    /// `_findMousePosition`
    fn find(&self, pointer: &Pointer, element: Option<&Element>) -> Option<Found> {
        if let Some(outside) = self.outside(pointer) {
            return Some(Found::Outside(outside));
        }
        let target = self.target(pointer, element);
        let past_zone = match &target {
            Target::Zone(zone) => self.past_zone(zone),
            _ => None,
        };
        let place = target
            .place()
            .filter(|_| !matches!(target, Target::Zone(_)));
        Some(Found::Inside {
            place: past_zone.or(target.place())?,
            columns: self.columns_at(pointer, place),
            is_injected: matches!(
                target,
                Target::Text {
                    is_injected: true,
                    ..
                }
            ),
        })
    }
}

impl State {
    pub(super) fn listen_to_mouse(&mut self) -> Result<(), Error> {
        for side in BOTH {
            let editor = self.side(side).editor.element.clone();
            self.listen(
                &editor,
                "pointerdown",
                Order::Usual,
                |state, event: &PointerEvent| {
                    state.mouse.pointer = event.pointer_id();
                    Ok(())
                },
            )?;
            self.listen(
                &editor,
                "mousedown",
                Order::Usual,
                move |state, event: &MouseEvent| {
                    state.press_sign(side, event)?;
                    state.mouse_down(side, event)
                },
            )?;
            self.listen(
                &editor,
                "mousemove",
                Order::Usual,
                move |state, event: &MouseEvent| {
                    let view = state.side(side);
                    let is_in = |node: &Node| {
                        let target = target_of(event);
                        target.is_some_and(|target| node.element.contains(Some(&target)))
                    };
                    // The browser would select the text by itself.
                    if is_in(&view.guard) && !is_in(&view.widgets) && !is_in(&view.overlay) {
                        event.prevent_default();
                    }
                    let view = &state.sides[at(side)];
                    let pointer = view.pointer(event);
                    let target = view.target(&pointer, target_of(event).as_ref());
                    state.seek_link(side, event, &target);
                    state.message_sees_mouse(side, &target)?;
                    state.move_sign(side, event, &target)?;
                    state.hover(side, event, (&pointer, &target))
                },
            )?;
            self.listen(
                &editor,
                "mouseup",
                Order::Usual,
                move |state, event: &MouseEvent| {
                    state.hover_pressed(side, event, false)?;
                    state.release_link(side, event)?;
                    state.mouse_up(side, event)
                },
            )?;
            self.listen(
                &editor,
                "pointerup",
                Order::Usual,
                |state, _: &PointerEvent| {
                    state.stop_selecting();
                    Ok(())
                },
            )?;
            self.listen(
                &editor,
                "contextmenu",
                Order::Usual,
                move |state, event: &MouseEvent| state.right_click(side, event),
            )?;
            for direction in [Direction::Across, Direction::Down] {
                self.listen_to_bar(side, direction)?;
            }
        }
        let overview = self.overview_element();
        self.listen(
            &overview,
            "pointerdown",
            Order::Usual,
            |state, event: &PointerEvent| {
                let bar = &state.side(Side::Modified).down;
                if !bar.has_slider_at(f64::from(event.client_y())) {
                    state.press_bar(Side::Modified, Direction::Down, event)
                } else if event.button() == LEFT_BUTTON {
                    event.prevent_default();
                    state.start_sliding(Side::Modified, Direction::Down, event)
                } else {
                    Ok(())
                }
            },
        )?;
        self.listen_to_sash()
    }

    // On a text

    fn mouse_down(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        let view = &self.sides[at(side)];
        let pointer = view.pointer(event);
        let target = view.target(&pointer, target_of(event).as_ref());
        let spot = self.spot(side, &pointer, &target);
        let link_line = self.line_to_press(side, event, &target);
        self.take_press(side, event, &pointer, &target)?;
        // The original tells of a press once the cursor is there. What that scrolled or selected forgets an older one.
        self.follow_cursors()?;
        self.follow_scrolls()?;
        self.press_link(side, link_line);
        self.hover_pressed(side, event, true)?;
        self.events.push(Event::Pressed {
            side,
            event: event.clone(),
            spot,
        });
        Ok(())
    }

    /// The app turns the original's own menu off. The text gets the focus and the cursor all the same, and what is
    /// selected under the mouse stays: `_onContextMenu` of `contextmenu.js`.
    fn right_click(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        let view = self.side(side);
        let place = view
            .target(&view.pointer(event), target_of(event).as_ref())
            .place();
        let place = place.map(|place| view.place_in_text(place));
        self.focus(side)?;
        let pane = &mut self.side(side).pane;
        if let Some(place) = place.filter(|place| !pane.selection().range().contains(*place)) {
            pane.select(Selection::at(place));
        }
        Ok(())
    }

    fn take_press(
        &mut self,
        side: Side,
        event: &MouseEvent,
        pointer: &Pointer,
        target: &Target,
    ) -> Result<(), Error> {
        let is_mac = self.platform == Platform::Mac;
        let button = event.button();
        let is_handled = matches!(button, LEFT_BUTTON | MIDDLE_BUTTON)
            && !(is_mac && button == LEFT_BUTTON && event.ctrl_key());
        let view = self.side(side);
        let takes_press = |zone: &AtZone| view.zone(zone.id).is_some_and(|zone| zone.takes_press);
        let starts = match target {
            Target::Text { .. } | Target::Empty(_) | Target::Numbers(_) => is_handled,
            Target::Zone(zone) => is_handled && takes_press(zone),
            _ => false,
        };
        if starts {
            event.prevent_default();
            self.focus(side)?;
            let on_numbers = matches!(target, Target::Numbers(_));
            return self.start_selecting(
                side,
                event,
                pointer,
                target_of(event).as_ref(),
                on_numbers,
            );
        }
        if matches!(
            target,
            Target::Glyphs(_) | Target::Numbers(_) | Target::Signs(_)
        ) {
            // The text does not get the focus from here.
            event.prevent_default();
        }
        Ok(())
    }

    fn start_selecting(
        &mut self,
        side: Side,
        event: &MouseEvent,
        pointer: &Pointer,
        element: Option<&Element>,
        on_numbers: bool,
    ) -> Result<(), Error> {
        let view = self.side(side);
        let lines = view.lines_element().clone();
        let height = view.pane.sizes().height;
        let Some(found) = view.find(pointer, element) else {
            return Ok(());
        };
        let (place, on_injected, columns) = match found {
            Found::Inside {
                place,
                is_injected,
                columns,
            } => (place, is_injected, columns),
            Found::Outside(outside) => (outside.place, false, outside.columns),
        };
        let middle = event.button() == MIDDLE_BUTTON && self.platform != Platform::Linux;
        let held = held(event, middle, columns);
        let counted = usize::try_from(event.detail()).unwrap_or(1);
        let count = self.mouse.presses[at(side)].next(counted, place, now());
        let press = Press {
            place,
            count,
            on_numbers,
            selects: event.shift_key(),
            on_injected,
        };
        self.press(side, press, held, true);
        if let Some(selecting) = &mut self.mouse.selecting {
            // Another button went down as well.
            (selecting.count, selecting.on_numbers, selecting.held) = (count, on_numbers, held);
            return Ok(());
        }
        let watch = Watch::new(
            &self.itself,
            &lines,
            (self.mouse.pointer, event.buttons()),
            Self::go_on_selecting,
            |state| {
                state.stop_selecting();
                Ok(())
            },
        )?;
        let itself = Weak::clone(&self.itself);
        let page = document()?;
        let keys = Listener::new(
            &page,
            "keydown",
            Order::First,
            move |event: &KeyboardEvent| {
                let is_held = matches!(event.key().as_str(), "Control" | "Shift" | "Alt" | "Meta");
                if !is_held {
                    act(&itself, |state| {
                        state.stop_selecting();
                        Ok(())
                    });
                }
            },
        )?;
        self.mouse.selecting = Some(Selecting {
            side,
            count,
            on_numbers,
            held,
            across: pointer.across,
            outside: None,
            frame: None,
            height,
            _watch: watch,
            _keys: keys,
        });
        Ok(())
    }

    fn go_on_selecting(&mut self, event: &PointerEvent) -> Result<(), Error> {
        let Some(selecting) = &self.mouse.selecting else {
            return Ok(());
        };
        let view = &self.sides[at(selecting.side)];
        let pointer = view.pointer(event);
        let found = view.find(&pointer, None);
        let Some(selecting) = &mut self.mouse.selecting else {
            return Ok(());
        };
        selecting.across = pointer.across;
        selecting.held = held(event, selecting.held.middle, selecting.held.columns);
        match found {
            None => Ok(()),
            Some(Found::Outside(outside)) => {
                let is_same_way =
                    |old: &Outside| old.edge.is_upright() == outside.edge.is_upright();
                let since = selecting.outside.filter(|(old, _)| is_same_way(old));
                selecting.outside = Some((outside, since.map_or_else(now, |(_, since)| since)));
                if since.is_none() {
                    self.scroll_on_later()?;
                }
                Ok(())
            }
            Some(Found::Inside {
                place,
                is_injected,
                columns,
            }) => {
                selecting.outside = None;
                selecting.frame = None;
                self.select_to(place, is_injected, columns, true);
                Ok(())
            }
        }
    }

    fn select_to(&mut self, place: Position, on_injected: bool, columns: i64, follows: bool) {
        if let Some(selecting) = &mut self.mouse.selecting {
            selecting.held.columns = columns;
            let press = Press {
                place,
                count: selecting.count,
                on_numbers: selecting.on_numbers,
                selects: true,
                on_injected,
            };
            let (side, held) = (selecting.side, selecting.held);
            self.press(side, press, held, follows);
        }
    }

    /// Takes a press, and scrolls to the cursor when it `follows`.
    fn press(&mut self, side: Side, press: Press, held: Held, follows: bool) {
        let view = self.side(side);
        let before = view.pane.cursors().clone();
        let shown = view.pane.press(press, held);
        let has_moved = !view.pane.cursors().are_same_in_text(&before);
        let at = |place: Position| Range::new(place, place);
        match shown {
            Shown::No => {}
            // A block of columns is followed also while the text scrolls by itself.
            Shown::First | Shown::Last => view.reveal_end_of_block(shown, Room::Row),
            _ if follows => {
                let cursor = at(view.pane.cursor_in_rows());
                view.reveal(
                    cursor,
                    Reveal::Near,
                    Room::Nothing,
                    shown == Shown::DownAndAcross,
                );
            }
            _ => {}
        }
        if has_moved {
            self.see_move(side);
        }
        self.wants_frame = true;
    }

    pub(super) fn is_selecting(&self) -> bool {
        self.mouse.selecting.is_some()
    }

    pub(super) fn stop_selecting(&mut self) {
        self.mouse.selecting = None;
    }

    /// A text that gets another height ends the selecting.
    pub(super) fn check_selecting(&mut self) {
        let selecting = self.mouse.selecting.as_ref();
        if selecting
            .is_some_and(|selecting| selecting.height != self.pane(selecting.side).sizes().height)
        {
            self.stop_selecting();
        }
    }

    fn scroll_on_later(&mut self) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        if let Some(selecting) = &mut self.mouse.selecting {
            selecting.frame = Some(Frame::next(move || act(&itself, Self::scroll_on))?);
        }
        Ok(())
    }

    /// Scrolls a bit further, and selects up to there: `_execute` of the two operations.
    fn scroll_on(&mut self) -> Result<(), Error> {
        let Some(selecting) = &mut self.mouse.selecting else {
            return Ok(());
        };
        let Some((outside, since)) = &mut selecting.outside else {
            return Ok(());
        };
        let elapsed = (now() - *since) / 1000.0;
        *since += elapsed * 1000.0;
        let (
            side,
            across,
            Outside {
                edge,
                distance,
                place,
                columns,
            },
        ) = (selecting.side, selecting.across, *outside);
        let pane = self.pane(side);
        let sizes = pane.sizes();
        // Rows, or characters.
        let (unit, view) = if edge.is_upright() {
            (as_float(ROW_HEIGHT), sizes.height)
        } else {
            (pane.font().full, sizes.content)
        };
        let mut moved = speed_outside(distance / unit, float(view) / unit) * elapsed * unit;
        if !edge.is_upright() {
            moved *= 0.5;
        }
        if matches!(edge, Edge::Above | Edge::Left) {
            moved = -moved;
        }
        if edge.is_upright() {
            let position = whole(float(pane.down().position()) + moved);
            self.scroll(side, None, Some(position));
        } else {
            let position = whole(float(pane.across().position()) + moved);
            self.scroll(side, Some(position), None);
        }
        self.follow_scrolls()?;
        // The place under the mouse is read from the page, so the rows have to be there.
        self.draw()?;
        let (place, is_injected, columns) = if edge.is_upright() {
            self.place_at_edge(side, edge, across, columns)
        } else {
            // Its columns are those of its place, whatever is wide in the row. Kept.
            let end = self.side(side).end_of_row(place.line);
            let column = if edge == Edge::Right { end.column } else { 1 };
            let columns = i64::try_from(column).unwrap_or(1) - 1;
            (Position::new(place.line, column), false, columns)
        };
        self.select_to(place, is_injected, columns, false);
        self.scroll_on_later()
    }

    /// The place in the first or last row that is under the mouse, or the end of that row.
    fn place_at_edge(
        &mut self,
        side: Side,
        edge: Edge,
        across: f64,
        columns: i64,
    ) -> (Position, bool, i64) {
        let view = self.side(side);
        let visible = view.pane.visible();
        let is_above = edge == Edge::Above;
        let (row, is_at_end) = if is_above {
            (visible.first, visible.first == 1)
        } else {
            (visible.last, visible.last == view.pane.rows().count())
        };
        let text = view.pointer_at(across, 0.0);
        // The original keeps free of the lower bar even when there is none.
        let pointer = view.pointer_at(across, text.top + text.height - float(ACROSS_BAR) - 0.1);
        match view.target(&pointer, None) {
            Target::Text {
                place, is_injected, ..
            } if place.line == row && !is_at_end => {
                (place, is_injected, view.columns_at(&pointer, Some(place)))
            }
            target if !is_at_end && target.place().is_some_and(|place| place.line == row) => {
                let place = target.place().unwrap_or(Position::new(row, 1));
                let within = Some(place).filter(|_| !matches!(target, Target::Zone(_)));
                (place, false, view.columns_at(&pointer, within))
            }
            _ if is_above => (Position::new(row, 1), false, columns),
            _ => (view.end_of_row(row), false, columns),
        }
    }

    // On a scrollbar

    fn listen_to_bar(&mut self, side: Side, direction: Direction) -> Result<(), Error> {
        let bar = self.side(side).bar(direction);
        let (node, slider) = (bar.node.element.clone(), bar.slider.element.clone());
        let own = node.clone();
        self.listen(
            &node,
            "pointerdown",
            Order::Usual,
            move |state, event: &PointerEvent| {
                if target_of(event).is_some_and(|target| *own == target) {
                    state.press_bar(side, direction, event)
                } else {
                    Ok(())
                }
            },
        )?;
        self.listen(
            &slider,
            "pointerdown",
            Order::Usual,
            move |state, event: &PointerEvent| {
                if event.button() == LEFT_BUTTON {
                    event.prevent_default();
                    state.start_sliding(side, direction, event)?;
                }
                Ok(())
            },
        )?;
        self.listen(&slider, "click", Order::Usual, |_, event: &MouseEvent| {
            if event.button() == LEFT_BUTTON {
                event.stop_propagation();
            }
            Ok(())
        })
    }

    /// Scrolls to where the bar was pressed, and drags on from there.
    fn press_bar(
        &mut self,
        side: Side,
        direction: Direction,
        event: &PointerEvent,
    ) -> Result<(), Error> {
        let is_left = event.button() == LEFT_BUTTON;
        let rect = self
            .side(side)
            .bar(direction)
            .node
            .element
            .get_bounding_client_rect();
        let across = f64::from(event.client_x()) - rect.left();
        let down = f64::from(event.client_y()) - rect.top();
        if (is_left || event.pointer_type() != "mouse")
            && let Some(position) = self.side(side).bar(direction).pressed_at(across, down)
        {
            self.scroll_along(side, direction, position);
        }
        if is_left {
            event.prevent_default();
            self.start_sliding(side, direction, event)?;
        }
        Ok(())
    }

    fn scroll_along(&mut self, side: Side, direction: Direction, position: i64) {
        match direction {
            Direction::Across => self.scroll(side, Some(position), None),
            Direction::Down => self.scroll(side, None, Some(position)),
        }
    }

    fn start_sliding(
        &mut self,
        side: Side,
        direction: Direction,
        event: &PointerEvent,
    ) -> Result<(), Error> {
        let Some(element) = target_of(event) else {
            return Ok(());
        };
        let axis = match direction {
            Direction::Across => self.pane(side).across(),
            Direction::Down => self.pane(side).down(),
        };
        let (across, down) = (f64::from(event.client_x()), f64::from(event.client_y()));
        self.side(side)
            .bar(direction)
            .start_drag(axis, across, down);
        let watch = Watch::new(
            &self.itself,
            &element,
            (event.pointer_id(), event.buttons()),
            Self::slide,
            Self::stop_sliding,
        )?;
        self.mouse.sliding = Some(Sliding {
            side,
            direction,
            _watch: watch,
        });
        self.show_bars(side)
    }

    fn slide(&mut self, event: &PointerEvent) -> Result<(), Error> {
        let Some(Sliding {
            side, direction, ..
        }) = self.mouse.sliding
        else {
            return Ok(());
        };
        let is_windows = self.platform == Platform::Windows;
        let (across, down) = (f64::from(event.client_x()), f64::from(event.client_y()));
        let position = self
            .side(side)
            .bar(direction)
            .dragged_to(across, down, is_windows);
        if let Some(position) = position {
            self.scroll_along(side, direction, position);
        }
        Ok(())
    }

    fn stop_sliding(&mut self) -> Result<(), Error> {
        if let Some(Sliding {
            side, direction, ..
        }) = self.mouse.sliding.take()
        {
            self.side(side).bar(direction).end_drag();
            self.hide_bars_later(side)?;
        }
        Ok(())
    }

    // On the bar between the texts

    fn listen_to_sash(&mut self) -> Result<(), Error> {
        let sash = self.sash.element.clone();
        self.listen(
            &sash,
            "mousedown",
            Order::Usual,
            |state, event: &MouseEvent| state.start_splitting(event),
        )?;
        self.listen(&sash, "dblclick", Order::Usual, |state, _: &MouseEvent| {
            state.split = None;
            state.lay_out_again()
        })?;
        self.listen(
            &sash,
            "mouseenter",
            Order::Usual,
            |state, _: &MouseEvent| {
                let sash = state.sash.element.clone();
                if state.mouse.splitting.is_some() {
                    state.mouse.hovering = None;
                    sash.class_list().add_1("hover")?;
                } else {
                    state.mouse.hovering = Some(Timer::after(HOVER_WAIT, move || {
                        // Only a name with a blank in it is refused.
                        sash.class_list().add_1("hover").ok();
                    })?);
                }
                Ok(())
            },
        )?;
        self.listen(
            &sash,
            "mouseleave",
            Order::Usual,
            |state, _: &MouseEvent| {
                state.mouse.hovering = None;
                Ok(state.sash.element.class_list().remove_1("hover")?)
            },
        )
    }

    fn start_splitting(&mut self, event: &MouseEvent) -> Result<(), Error> {
        stop(event);
        let grip = Grip::new(
            &self.itself,
            self.platform,
            Self::split_at,
            Self::stop_splitting,
        )?;
        self.sash.element.class_list().add_1("active")?;
        self.mouse.splitting = Some(Splitting {
            from: f64::from(event.client_x()),
            sash_left: self.sash_left(),
            _grip: grip,
        });
        Ok(())
    }

    fn split_at(&mut self, across: f64) -> Result<(), Error> {
        let Some(splitting) = &self.mouse.splitting else {
            return Ok(());
        };
        let place = splitting.sash_left + across - splitting.from;
        self.split = Some(place / self.width_for_texts());
        self.lay_out_again()
    }

    pub(super) fn stop_splitting(&mut self) -> Result<(), Error> {
        if self.mouse.splitting.take().is_some() {
            self.sash.element.class_list().remove_1("active")?;
        }
        Ok(())
    }
}

/// A page inside this one would take the mouse away while something is dragged.
fn for_each_frame(change: impl Fn(&HtmlElement) -> Option<()>) -> Result<(), Error> {
    let frames = document()?.get_elements_by_tag_name("iframe");
    for index in 0..frames.length() {
        let frame = frames
            .item(index)
            .and_then(|frame| frame.dyn_into::<HtmlElement>().ok());
        if let Some(frame) = frame {
            change(&frame);
        }
    }
    Ok(())
}
