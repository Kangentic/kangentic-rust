//! The drags and clicks that mark a board: a stroke, a box, and the pick of one element.

use std::rc::Rc;

use kangentic_shared_content::artifacts::marks::moved_past_slop;
use kangentic_shared_content::artifacts::viewer_protocol::{ViewerEvent, ViewerPoint, ViewerTool};
use kangentic_shared_types::ViewerRect;

use super::boards::{MountedBoard, number_of_index};
use super::marks::path_data;
use super::{Page, PointerEvent, Timer, Viewer, px};
use crate::js;
use crate::mark_math::{
    append_stroke_point, box_board, clip_to_board, point_at, rect_at, round_to_tenth, stroke_board,
};

/// A stroke being drawn.
#[derive(Debug)]
pub(super) struct MarkGesture<Node> {
    pointer: i32,
    board: usize,
    pressed_on_board: bool,
    start_x: f64,
    start_y: f64,
    /// On its board.
    points: Vec<ViewerPoint>,
    /// The same points on screen, which say what board it is for.
    screen_points: Vec<ViewerPoint>,
    /// The ink and the path in it, once the pointer has moved far enough to draw.
    ink: Option<(Node, Node)>,
}

/// A box being dragged.
#[derive(Debug)]
pub(super) struct BoxGesture<Node> {
    pointer: i32,
    board: usize,
    pressed_on_board: bool,
    start_x: f64,
    start_y: f64,
    rect: Option<ViewerRect>,
    element: Option<Node>,
}

/// A press that turned out to be a click on a board, until the browser counts the click.
#[derive(Debug, Clone, Copy)]
pub(super) struct BoardClick {
    pub board: usize,
    pub x: f64,
    pub y: f64,
    /// Whether it picks what is there. A click in Draw does not, and is for a live board alone.
    pub picks: bool,
}

/// The box between two corners.
fn box_between(start: &ViewerPoint, end: &ViewerPoint) -> ViewerRect {
    let (start_x, start_y) = (start.x.get(), start.y.get());
    let (end_x, end_y) = (end.x.get(), end.y.get());
    rect_at(
        js::min(start_x, end_x),
        js::min(start_y, end_y),
        (end_x - start_x).abs(),
        (end_y - start_y).abs(),
    )
}

impl<P: Page> Viewer<P> {
    /// The tool a press uses, or `None` while nothing can be marked.
    pub(super) fn active_tool(&self) -> Option<ViewerTool> {
        (self.marking && !self.view_only).then_some(self.tool)
    }

    /// Whether Escape puts the live board back to a still. The Timeline and a lit tool take the press first.
    pub(super) fn escape_leaves_live(&self) -> bool {
        let marks = matches!(
            self.active_tool(),
            Some(ViewerTool::Draw | ViewerTool::Select)
        );
        self.live_board.is_some() && !self.view_only && !marks
    }

    pub(super) fn update_marking(&mut self) {
        if let Some(tool) = self.active_tool() {
            self.page.remove_attribute(&self.canvas, "data-marking");
            self.page
                .set_attribute(&self.canvas, "data-tool", tool.as_str());
        } else {
            self.page.set_attribute(&self.canvas, "data-marking", "off");
            self.page.remove_attribute(&self.canvas, "data-tool");
        }
        self.cancel_view_click();
        self.drop_live_misses();
        // The tool changes what Esc does, and so what a tip says.
        self.refresh_tip();
    }

    pub(super) fn cancel_view_click(&self) {
        self.page.stop_timer(Timer::ViewClick);
    }

    /// A point of the screen on a board's page.
    pub(super) fn board_point(&self, entry: &MountedBoard<P::Node>, x: f64, y: f64) -> ViewerPoint {
        let bounds = self.page.bounds(&entry.page.frame);
        let zoom = self.view.zoom.get();
        point_at((x - bounds.left) / zoom, (y - bounds.top) / zoom)
    }

    /// Every board's page on screen.
    pub(super) fn board_rects(&self) -> Vec<ViewerRect> {
        let rect = |entry: &Rc<MountedBoard<P::Node>>| {
            let bounds = self.page.bounds(&entry.page.frame);
            rect_at(bounds.left, bounds.top, bounds.width, bounds.height)
        };
        self.mounted.iter().map(rect).collect()
    }

    /// The board whose page is under a target, unless the board is live.
    pub(super) fn board_under(&self, target: &P::Node) -> Option<usize> {
        let shield = self.page.closest(target, "board-shield")?;
        let holds =
            |entry: &Rc<MountedBoard<P::Node>>| self.page.contains(&entry.page.frame_box, &shield);
        self.mounted.iter().position(holds)
    }

    pub(super) fn start_mark_gesture(
        &mut self,
        event: &PointerEvent<P::Node>,
        board: usize,
        pressed_on_board: bool,
    ) {
        self.cancel_view_click();
        let Some(entry) = self.mounted.get(board) else {
            return;
        };
        self.mark_gesture = Some(MarkGesture {
            pointer: event.pointer,
            board,
            pressed_on_board,
            start_x: event.x,
            start_y: event.y,
            points: vec![self.board_point(entry, event.x, event.y)],
            screen_points: vec![point_at(event.x, event.y)],
            ink: None,
        });
    }

    pub(super) fn start_box_gesture(
        &mut self,
        event: &PointerEvent<P::Node>,
        board: usize,
        pressed_on_board: bool,
    ) {
        self.cancel_view_click();
        self.box_gesture = Some(BoxGesture {
            pointer: event.pointer,
            board,
            pressed_on_board,
            start_x: event.x,
            start_y: event.y,
            rect: None,
            element: None,
        });
    }

    /// Moves the stroke or the box under way, and says whether there is one.
    pub(super) fn move_gesture(&mut self, event: &PointerEvent<P::Node>) -> bool {
        if let Some(mut gesture) = self.mark_gesture.take() {
            if gesture.pointer == event.pointer {
                self.move_mark_gesture(&mut gesture, event);
            }
            self.mark_gesture = Some(gesture);
            return true;
        }
        if let Some(mut gesture) = self.box_gesture.take() {
            if gesture.pointer == event.pointer {
                self.move_box_gesture(&mut gesture, event);
            }
            self.box_gesture = Some(gesture);
            return true;
        }
        false
    }

    fn move_mark_gesture(&self, gesture: &mut MarkGesture<P::Node>, event: &PointerEvent<P::Node>) {
        let Some(entry) = self.mounted.get(gesture.board) else {
            return;
        };
        if gesture.ink.is_none() {
            if !moved_past_slop(gesture.start_x, gesture.start_y, event.x, event.y) {
                return;
            }
            let ink = self.ink_layer();
            let path = self.stroke_path(&gesture.points);
            self.page.append(&ink, &path);
            self.page.append(&entry.marks, &ink);
            gesture.ink = Some((ink, path));
        }
        let point = self.board_point(entry, event.x, event.y);
        if append_stroke_point(&mut gesture.points, &point) {
            gesture.screen_points.push(point_at(event.x, event.y));
        }
        if let Some((_, path)) = &gesture.ink {
            self.page
                .set_attribute(path, "d", &path_data(&gesture.points));
        }
    }

    fn move_box_gesture(&self, gesture: &mut BoxGesture<P::Node>, event: &PointerEvent<P::Node>) {
        let element = match &gesture.element {
            Some(element) => element.clone(),
            None if moved_past_slop(gesture.start_x, gesture.start_y, event.x, event.y) => {
                let element = self.page.create("div");
                self.page.set_attribute(&element, "class", "mark-box-drag");
                gesture.element.insert(element).clone()
            }
            None => return,
        };
        let start = point_at(gesture.start_x, gesture.start_y);
        let screen_box = box_between(&start, &point_at(event.x, event.y));
        if let Some(owner) = box_board(&start, &screen_box, &self.board_rects()) {
            gesture.board = owner;
        }
        let Some(entry) = self.mounted.get(gesture.board) else {
            return;
        };
        if self.page.parent(&element).as_ref() != Some(&entry.marks) {
            self.page.append(&entry.marks, &element);
        }
        let dragged = box_between(
            &self.board_point(entry, gesture.start_x, gesture.start_y),
            &self.board_point(entry, event.x, event.y),
        );
        gesture.rect = Some(clip_to_board(&dragged, entry.size()));
        for (property, value) in [
            ("left", dragged.x),
            ("top", dragged.y),
            ("width", dragged.width),
            ("height", dragged.height),
        ] {
            self.page.set_style(&element, property, &px(value.get()));
        }
    }

    /// Drops the stroke or the box under way, and says whether there was one. Its release then marks nothing.
    pub(super) fn drop_gesture(&mut self) -> bool {
        if let Some(gesture) = self.mark_gesture.take() {
            if let Some((_, path)) = &gesture.ink {
                self.page.remove(path);
            }
            return true;
        }
        let Some(gesture) = self.box_gesture.take() else {
            return false;
        };
        if let Some(element) = &gesture.element {
            self.page.remove(element);
        }
        true
    }

    /// Ends the stroke or the box of this pointer, and says whether there was one.
    pub(super) fn end_gesture(&mut self, event: &PointerEvent<P::Node>, cancelled: bool) -> bool {
        let is_stroke = |gesture: &mut MarkGesture<P::Node>| gesture.pointer == event.pointer;
        if let Some(gesture) = self.mark_gesture.take_if(is_stroke) {
            self.end_mark_gesture(&gesture, event, cancelled);
            return true;
        }
        let is_box = |gesture: &mut BoxGesture<P::Node>| gesture.pointer == event.pointer;
        if let Some(gesture) = self.box_gesture.take_if(is_box) {
            self.end_box_gesture(&gesture, event, cancelled);
            return true;
        }
        false
    }

    fn end_box_gesture(
        &mut self,
        gesture: &BoxGesture<P::Node>,
        event: &PointerEvent<P::Node>,
        cancelled: bool,
    ) {
        if let Some(element) = &gesture.element {
            self.page.remove(element);
        }
        let Some(entry) = self.mounted.get(gesture.board).filter(|_| !cancelled) else {
            return;
        };
        if gesture.element.is_none() {
            if gesture.pressed_on_board {
                self.board_click = Some(BoardClick {
                    board: gesture.board,
                    x: event.x,
                    y: event.y,
                    picks: true,
                });
            } else {
                self.cancel_view_click();
                self.emit(ViewerEvent::PickMissed);
            }
            return;
        }
        let drawn = gesture
            .rect
            .filter(|rect| !(rect.width.get() < 1.0 || rect.height.get() < 1.0));
        let Some(rect) = drawn else { return };
        let event = ViewerEvent::Box {
            board: number_of_index(gesture.board),
            board_title: entry.board.title.clone(),
            rect: rect_at(
                js::round(rect.x.get()),
                js::round(rect.y.get()),
                js::round(rect.width.get()),
                js::round(rect.height.get()),
            ),
            frame_url: self.frame_url(entry),
        };
        self.emit(event);
    }

    /// The same points on another board.
    fn points_on_board(
        &self,
        points: &[ViewerPoint],
        from: &MountedBoard<P::Node>,
        to: &MountedBoard<P::Node>,
    ) -> Vec<ViewerPoint> {
        let from = self.page.bounds(&from.page.frame);
        let to = self.page.bounds(&to.page.frame);
        let zoom = self.view.zoom.get();
        let (shift_x, shift_y) = ((from.left - to.left) / zoom, (from.top - to.top) / zoom);
        let shift = |point: &ViewerPoint| {
            point_at(
                round_to_tenth(point.x.get() + shift_x),
                round_to_tenth(point.y.get() + shift_y),
            )
        };
        points.iter().map(shift).collect()
    }

    fn end_mark_gesture(
        &mut self,
        gesture: &MarkGesture<P::Node>,
        event: &PointerEvent<P::Node>,
        cancelled: bool,
    ) {
        let Some(entry) = self.mounted.get(gesture.board).filter(|_| !cancelled) else {
            if let Some((_, path)) = &gesture.ink {
                self.page.remove(path);
            }
            return;
        };
        // Without ink the pointer never moved far enough to draw.
        let Some((ink, path)) = &gesture.ink else {
            if gesture.pressed_on_board {
                self.board_click = Some(BoardClick {
                    board: gesture.board,
                    x: event.x,
                    y: event.y,
                    picks: false,
                });
            }
            return;
        };
        let touched = stroke_board(&gesture.screen_points, &self.board_rects());
        let board = touched.unwrap_or(gesture.board);
        let owner = self.mounted.get(board).unwrap_or(entry);
        let points = if Rc::ptr_eq(owner, entry) {
            gesture.points.clone()
        } else {
            let points = self.points_on_board(&gesture.points, entry, owner);
            self.page.set_attribute(path, "d", &path_data(&points));
            self.page.append(&owner.marks, ink);
            points
        };
        let size = owner.size();
        let event = ViewerEvent::Stroke {
            board: number_of_index(board),
            board_title: owner.board.title.clone(),
            points,
            board_width: size.width.into(),
            board_height: size.height.into(),
        };
        self.emit(event);
    }

    /// The address a board's frame was loaded from.
    fn frame_url(&self, entry: &MountedBoard<P::Node>) -> String {
        self.page
            .attribute(&entry.page.frame, "src")
            .unwrap_or_default()
    }

    /// Picks what is at a point of a board's page. The point was read at the click, because a live board answers later
    /// and the view may have moved by then.
    pub(super) fn send_pick(&mut self, board: usize, point: &ViewerPoint) {
        let Some(entry) = self.mounted.get(board) else {
            return;
        };
        let event = ViewerEvent::Pick {
            pick_id: (self.pick_sequence + 1).into(),
            board: number_of_index(board),
            board_title: entry.board.title.clone(),
            x: point.x,
            y: point.y,
            frame_url: self.frame_url(entry),
        };
        self.cancel_view_click();
        self.pick_sequence += 1;
        self.last_pick = Some(self.pick_sequence);
        self.emit(event);
    }
}
