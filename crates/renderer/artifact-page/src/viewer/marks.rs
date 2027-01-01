//! Draws the numbered marks, and says where they are.

use std::rc::Rc;

use kangentic_shared_content::artifacts::marks::{badge_boxes, box_around, mark_box};
use kangentic_shared_content::artifacts::viewer_protocol::{
    ViewerMark, ViewerMarkPlace, ViewerMarkPlaces, ViewerPlace, ViewerPoint,
};
use kangentic_shared_types::{Number, ViewerRect};

use super::boards::{MountedBoard, number_of_index};
use super::place::{BeforeMarks, KeptPlace, MovedBy, bare};
use super::{Answer, Page, Viewer, json, px, requests, written};
use crate::loose::Loose;
use crate::mark_math::{
    badge_spots, clip_to_board, point_at, rect_at, strokes_on_board, view_centered_on, view_showing,
};
use crate::view_math::Origin;

/// How far outside a mark a right click still finds it.
const MARK_HIT_SLOP: f64 = 6.0;
/// How far the outline stands off the element it marks.
const OUTLINE_ROOM: f64 = 3.0;

/// An SVG path through the points. A single point is a line short enough to be a dot.
pub(super) fn path_data(points: &[ViewerPoint]) -> String {
    let mut data = String::new();
    for (index, point) in points.iter().enumerate() {
        let command = if index == 0 { "M" } else { " L" };
        data.push_str(&format!("{command}{} {}", point.x, point.y));
    }
    if let [only] = points {
        data.push_str(&format!(" L{} {}", written(only.x.get() + 0.1), only.y));
    }
    data
}

/// The mark with its boxes cut at the board's edges.
fn shown_mark<Node>(entry: &MountedBoard<Node>, mark: &ViewerMark) -> ViewerMark {
    let clip = |rects: &Vec<ViewerRect>| {
        let clipped = rects.iter().map(|rect| clip_to_board(rect, entry.size()));
        clipped.collect()
    };
    ViewerMark {
        rects: mark.rects.as_ref().map(clip),
        ..mark.clone()
    }
}

impl<P: Page> Viewer<P> {
    pub(super) fn ink_layer(&self) -> P::Node {
        self.svg("svg", &[("class", "mark-ink"), ("aria-hidden", "true")])
    }

    pub(super) fn stroke_path(&self, points: &[ViewerPoint]) -> P::Node {
        self.svg(
            "path",
            &[("class", "mark-stroke"), ("d", &path_data(points))],
        )
    }

    /// The board a mark is on.
    fn board_of(&self, mark: &ViewerMark) -> Option<&Rc<MountedBoard<P::Node>>> {
        self.mounted.get(requests::index_of(mark.board.get())?)
    }

    /// The number of the topmost mark at a point of a board.
    pub(super) fn mark_at(&self, index: usize, point: &ViewerPoint) -> Option<Number> {
        let entry = self.mounted.get(index)?;
        let within = |at: f64, start: f64, size: f64| {
            at >= start - MARK_HIT_SLOP && at <= start + size + MARK_HIT_SLOP
        };
        let inside = |rect: &ViewerRect| {
            within(point.x.get(), rect.x.get(), rect.width.get())
                && within(point.y.get(), rect.y.get(), rect.height.get())
        };
        let on_board = self
            .marks
            .iter()
            .rev()
            .filter(|mark| mark.board == number_of_index(index));
        let mut hit =
            on_board.filter(|mark| badge_boxes(&shown_mark(entry, mark)).iter().any(inside));
        hit.next().map(|mark| mark.number)
    }

    fn outline(&self, rect: &ViewerRect) -> P::Node {
        let outline = self.page.create("div");
        self.page.set_attribute(&outline, "class", "mark-outline");
        for (property, value) in [
            ("left", rect.x.get() - OUTLINE_ROOM),
            ("top", rect.y.get() - OUTLINE_ROOM),
            ("width", rect.width.get() + OUTLINE_ROOM * 2.0),
            ("height", rect.height.get() + OUTLINE_ROOM * 2.0),
        ] {
            self.page.set_style(&outline, property, &px(value));
        }
        outline
    }

    /// A number badge. `center` is the mark's middle on the canvas, which a glide goes to.
    fn badge(&self, mark: &ViewerMark, spot: &ViewerPoint, center: &ViewerPoint) -> P::Node {
        let badge = self.page.create("div");
        let number = mark.number.to_string();
        self.page.set_attribute(&badge, "class", "mark-badge");
        self.page.append_text(&badge, &number);
        self.page.set_style(&badge, "left", &px(spot.x.get()));
        self.page.set_style(&badge, "top", &px(spot.y.get()));
        self.page.set_attribute(&badge, "data-number", &number);
        if mark.pending == Some(true) {
            self.page.set_attribute(&badge, "data-pending", "true");
        }
        self.page
            .set_attribute(&badge, "data-center-x", &center.x.to_string());
        self.page
            .set_attribute(&badge, "data-center-y", &center.y.to_string());
        badge
    }

    fn render_board_marks(&self, entry: &MountedBoard<P::Node>, index: usize) {
        let ink = self.ink_layer();
        let mut nodes = vec![ink.clone()];
        let Origin { left, top } = entry.page_origin();
        for drawn in self
            .marks
            .iter()
            .filter(|mark| mark.board == number_of_index(index))
        {
            let mark = shown_mark(entry, drawn);
            for stroke in mark.strokes.iter().flatten() {
                self.page.append(&ink, &self.stroke_path(stroke));
            }
            nodes.extend(mark.rects.iter().flatten().map(|rect| self.outline(rect)));
            let Some(shown_box) = mark_box(&mark) else {
                continue;
            };
            let center = point_at(
                left + shown_box.x.get() + shown_box.width.get() / 2.0,
                top + shown_box.y.get() + shown_box.height.get() / 2.0,
            );
            let on_board =
                |strokes: &Vec<Vec<ViewerPoint>>| strokes_on_board(strokes, entry.size());
            let parts = badge_boxes(&ViewerMark {
                strokes: mark.strokes.as_ref().map(on_board),
                ..mark.clone()
            });
            for spot in badge_spots(&parts, entry.size()) {
                nodes.push(self.badge(&mark, &spot, &center));
            }
        }
        self.page.clear(&entry.marks);
        for node in &nodes {
            self.page.append(&entry.marks, node);
        }
    }

    pub(super) fn render_all_marks(&self) {
        for (index, entry) in self.mounted.iter().enumerate() {
            if !self.shows_version_before(entry) {
                self.render_board_marks(entry, index);
            }
        }
    }

    pub(super) fn mark_places(&self) -> ViewerMarkPlaces {
        let zoom = self.view.zoom.get();
        let place = |mark: &ViewerMark| {
            let entry = self.board_of(mark)?;
            let shown_box = mark_box(&shown_mark(entry, mark))?;
            let bounds = self.page.bounds(&entry.page.frame);
            Some(ViewerMarkPlace {
                number: mark.number,
                pending: mark.pending == Some(true),
                x: (bounds.left + shown_box.x.get() * zoom).into(),
                y: (bounds.top + shown_box.y.get() * zoom).into(),
                width: (shown_box.width.get() * zoom).into(),
                height: (shown_box.height.get() * zoom).into(),
            })
        };
        let viewport = self.viewport();
        ViewerMarkPlaces {
            width: viewport.width.into(),
            height: viewport.height.into(),
            marks: self.marks.iter().filter_map(place).collect(),
        }
    }

    /// The box around every mark, on the canvas.
    fn marks_box(&self) -> Option<ViewerRect> {
        let on_canvas = |mark: &ViewerMark| {
            let entry = self.board_of(mark)?;
            let shown_box = mark_box(&shown_mark(entry, mark))?;
            let Origin { left, top } = entry.page_origin();
            Some(rect_at(
                left + shown_box.x.get(),
                top + shown_box.y.get(),
                shown_box.width.get(),
                shown_box.height.get(),
            ))
        };
        let boxes: Vec<ViewerRect> = self.marks.iter().filter_map(on_canvas).collect();
        box_around(&boxes)
    }

    /// Moves the view at once so every mark shows. Answers once that is painted.
    pub(super) fn show_marks(&mut self, answer: Answer) {
        let target = || {
            let shown = self
                .marks_box()
                .filter(|_| !self.still.on && !self.page_showing)?;
            view_showing(&self.view, &shown, self.viewport(), &self.insets)
        };
        let Some(target) = target() else {
            answer(json(&false));
            return;
        };
        let before = BeforeMarks {
            place: KeptPlace {
                view: self.view,
                fit: self.fit,
                // Its button stays lit, because the view comes straight back.
                board_fit: self.board_fit.take(),
                centered: self.centered,
                anchor: self.restore_anchor.clone(),
            },
            opens: self.opens,
            restore_target: self.restore_target,
        };
        self.opens = false;
        self.fit = None;
        self.end_restore();
        self.apply_view(&target, MovedBy::Viewer);
        self.before_marks = Some(before);
        self.page.after_paint(Box::new(move || answer(json(&true))));
    }

    /// Puts the view back where it was before that, or `None` when nothing moved it.
    pub(super) fn return_from_marks(&mut self) -> Option<ViewerPlace> {
        let before = self.before_marks.take()?;
        if self.still.on || self.page_showing {
            return None;
        }
        self.opens = before.opens;
        self.fit = before.place.fit;
        self.set_board_fit(before.place.board_fit);
        self.centered = before.place.centered;
        self.restore_target = before.restore_target;
        self.restore_anchor = before.place.anchor;
        self.apply_view(&bare(&before.place.view), MovedBy::Viewer);
        self.reclamp_view();
        Some(self.shown_view())
    }

    pub(super) fn glide_to(&mut self, number: &Loose) -> bool {
        let glide = || {
            let number = number.as_number().filter(|_| !self.page_showing)?;
            let selector = format!(
                ".mark-badge[data-number=\"{}\"]:not([data-pending])",
                written(number)
            );
            let badge = self.page.find(&self.layer, &selector)?;
            let center = |name: &str| {
                let written = self.page.attribute(&badge, name)?;
                written
                    .parse::<f64>()
                    .ok()
                    .filter(|center| center.is_finite())
            };
            let center = point_at(center("data-center-x")?, center("data-center-y")?);
            Some((
                view_centered_on(&self.view, &center, self.viewport()),
                badge,
            ))
        };
        let Some((target, badge)) = glide() else {
            return false;
        };
        self.glide_to_badge(&target, badge);
        true
    }

    /// Plays a badge's pop from its start.
    pub(super) fn pop_badge(&self, badge: Option<P::Node>) {
        let Some(badge) = badge else { return };
        self.page.set_attribute(&badge, "class", "mark-badge");
        // Reading a size makes the browser see the class go, so the animation starts over.
        self.page.offset_size(&badge);
        let animation = if self.reduce_motion {
            "mark-flash"
        } else {
            "mark-pop"
        };
        self.page
            .set_attribute(&badge, "class", &format!("mark-badge {animation}"));
    }
}
