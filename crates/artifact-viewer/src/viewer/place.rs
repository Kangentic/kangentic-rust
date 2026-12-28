//! Where the canvas stands, and what moves it.

use kangentic_shared_content::artifacts::view_zoom::{GLIDE_MS, clamp_zoom, zoom_at};
use kangentic_shared_content::artifacts::viewer_protocol::{ViewerEvent, ViewerViewState};
use kangentic_shared_types::ViewerFit;

use super::{Page, Viewer, px, requests, written};
use crate::js;
use crate::loose::Loose;
use crate::mark_math::ease_out_cubic;
use crate::view_math::{
    FitHold, Size, board_at_view_top, board_tops, centered_top, clamp_pan, fit_view, fit_width,
    header_scale, initial_view, insets_at_zoom, open_fit, sanitize_view, view_at, view_between,
    y_held_on_board, zoom_floor,
};

/// The board a kept place was on, so the place follows it when boards above it change height.
#[derive(Debug, Clone)]
pub(super) struct BoardAnchor {
    file: String,
    top: f64,
    y: f64,
}

/// A place that a new version, or the end of its marks, goes back to.
#[derive(Debug, Clone)]
pub(super) struct KeptPlace {
    pub view: ViewerViewState,
    pub fit: Option<ViewerFit>,
    pub centered: bool,
    pub anchor: Option<BoardAnchor>,
}

/// Where the view was before it moved to show every mark.
#[derive(Debug, Clone)]
pub(super) struct BeforeMarks {
    pub place: KeptPlace,
    pub opens: bool,
    pub restore_target: Option<ViewerViewState>,
}

/// A move of the view under way.
#[derive(Debug)]
pub(super) struct Glide<Node> {
    from: ViewerViewState,
    target: ViewerViewState,
    started_at: f64,
    /// The badge that pops at the end.
    badge: Option<Node>,
}

/// Who moved the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MovedBy {
    /// A person, which ends every fit and every kept place.
    User,
    /// A remembered place, which holds until the boards have grown into it.
    Restore,
    /// The viewer itself.
    Viewer,
}

/// The place alone, without the fit.
pub(super) fn bare(view: &ViewerViewState) -> ViewerViewState {
    ViewerViewState { fit: None, ..*view }
}

fn same_view(first: &ViewerViewState, second: &ViewerViewState) -> bool {
    bare(first) == bare(second)
}

impl<P: Page> Viewer<P> {
    /// The canvas on screen.
    pub(super) fn viewport(&self) -> Size {
        self.page.client_size(&self.canvas)
    }

    pub(super) fn end_restore(&mut self) {
        self.restore_target = None;
        self.restore_anchor = None;
    }

    fn leave_kept_place(&mut self) {
        self.opens = false;
        self.fit = None;
        self.before_marks = None;
        self.end_restore();
    }

    fn heights(&self) -> Vec<f64> {
        let height =
            |entry: &std::rc::Rc<super::MountedBoard<P::Node>>| entry.page.sizing.get().height;
        self.mounted.iter().map(height).collect()
    }

    pub(super) fn tops(&self) -> Vec<f64> {
        board_tops(&self.heights())
    }

    pub(super) fn anchor_at(&self, place: &ViewerViewState) -> Option<BoardAnchor> {
        let heights = self.heights();
        let tops = board_tops(&heights);
        let index = board_at_view_top(place, &tops, &heights)?;
        Some(BoardAnchor {
            file: self.mounted.get(index)?.board.file.clone(),
            top: *tops.get(index)?,
            y: place.y.get(),
        })
    }

    fn anchored_target(&self, target: &ViewerViewState) -> ViewerViewState {
        let anchored = || {
            let anchor = self
                .restore_anchor
                .as_ref()
                .filter(|_| self.leaving.is_empty())?;
            let on =
                |entry: &std::rc::Rc<super::MountedBoard<P::Node>>| entry.board.file == anchor.file;
            let index = self.mounted.iter().position(on)?;
            let top = *self.tops().get(index)?;
            let zoom = target.zoom.get();
            let y = y_held_on_board(anchor.y, zoom, anchor.top, top);
            Some(view_at(target.x.get(), y, zoom))
        };
        anchored().unwrap_or(*target)
    }

    pub(super) fn least_zoom(&self) -> f64 {
        zoom_floor(self.content, self.viewport(), &self.insets)
    }

    /// The view as near as the canvas lets it be.
    pub(super) fn held_view(&self, next: &ViewerViewState) -> ViewerViewState {
        let viewport = self.viewport();
        let zoom = clamp_zoom(next.zoom.get(), self.least_zoom());
        let rest_top = self
            .centered
            .then(|| centered_top(self.content.height, viewport.height, zoom, &self.insets));
        let asked = view_at(next.x.get(), next.y.get(), zoom);
        let insets = insets_at_zoom(&self.insets, zoom);
        clamp_pan(&asked, self.content, viewport, &insets, rest_top)
    }

    pub(super) fn shown_view(&self) -> ViewerViewState {
        ViewerViewState {
            fit: self.fit,
            ..self.view
        }
    }

    pub(super) fn emit_view(&mut self) {
        if self.waiting {
            return;
        }
        let ViewerViewState { x, y, zoom, fit } = self.shown_view();
        self.emit(ViewerEvent::View { x, y, zoom, fit });
    }

    pub(super) fn apply_view(&mut self, next: &ViewerViewState, by: MovedBy) {
        self.stop_glide();
        if self.still.on {
            self.place_still();
            return;
        }
        if by != MovedBy::Viewer {
            self.opens = false;
            self.fit = None;
            self.before_marks = None;
            if by == MovedBy::Restore {
                self.restore_target = Some(bare(next));
            } else {
                self.end_restore();
            }
        }
        if !self.moving && !self.waiting {
            self.emit(ViewerEvent::Moving);
            self.moving = true;
        }
        let before = self.view;
        self.view = if by == MovedBy::Viewer {
            bare(next)
        } else {
            self.held_view(next)
        };
        if !same_view(&before, &self.view) {
            self.hide_play_tip();
        }
        let (x, y, zoom) = (self.view.x.get(), self.view.y.get(), self.view.zoom.get());
        if self.waiting {
            self.dots_from = (x, y);
        }
        let dots = format!("{} {}", px(x - self.dots_from.0), px(y - self.dots_from.1));
        self.page
            .set_style(&self.canvas, "background-position", &dots);
        self.move_layer(x, y, zoom);
        self.page
            .set_style(&self.layer, "--header-scale", &written(header_scale(zoom)));
        self.hold_headers_in_view();
        self.emit_view();
    }

    pub(super) fn move_layer(&self, x: f64, y: f64, zoom: f64) {
        let transform = format!("translate({}, {}) scale({})", px(x), px(y), written(zoom));
        self.page.set_style(&self.layer, "transform", &transform);
    }

    pub(super) fn stop_glide(&mut self) {
        if self.glide.take().is_some() {
            self.page.cancel_frame();
        }
    }

    fn glide_view(&mut self, target: &ViewerViewState, badge: Option<P::Node>) {
        self.stop_glide();
        if self.reduce_motion || same_view(target, &self.view) {
            self.apply_view(target, MovedBy::Viewer);
            self.pop_badge(badge);
            return;
        }
        self.glide = Some(Glide {
            from: self.view,
            target: bare(target),
            started_at: self.page.now(),
            badge,
        });
        self.page.request_frame();
    }

    /// The next step of a glide. `now` is the frame's time.
    pub fn on_frame(&mut self, now: f64) {
        let Some(glide) = self.glide.take() else {
            return;
        };
        let progress = ease_out_cubic((now - glide.started_at) / GLIDE_MS);
        if progress < 1.0 {
            let between = view_between(&glide.from, &glide.target, progress);
            self.apply_view(&between, MovedBy::Viewer);
            self.glide = Some(glide);
            self.page.request_frame();
        } else {
            self.apply_view(&glide.target, MovedBy::Viewer);
            self.pop_badge(glide.badge);
        }
    }

    /// The size the view is fitted to. It is the version before's until the new boards are drawn.
    fn shown_size(&self) -> Size {
        if self.leaving.is_empty() {
            self.content
        } else {
            self.leaving_size
        }
    }

    fn view_for(
        &self,
        fit: ViewerFit,
        from: &ViewerViewState,
        hold: FitHold,
    ) -> Option<ViewerViewState> {
        let (size, viewport) = (self.shown_size(), self.viewport());
        match fit {
            ViewerFit::View => fit_view(size, viewport, &self.insets),
            ViewerFit::Width => fit_width(from, size, viewport, &self.insets, hold),
        }
    }

    fn refit(&mut self) {
        let from = self.restore_target.unwrap_or(self.view);
        let next = self
            .fit
            .and_then(|fit| self.view_for(fit, &from, FitHold::Top));
        if let Some(next) = next.filter(|next| !same_view(next, &self.view)) {
            self.apply_view(&next, MovedBy::Viewer);
        }
    }

    pub(super) fn keep_place(&mut self, kept: &KeptPlace) {
        self.centered = kept.centered;
        self.restore_anchor.clone_from(&kept.anchor);
        self.apply_view(&self.anchored_target(&kept.view), MovedBy::Restore);
        if self.still.on || self.page_showing {
            return;
        }
        if let Some(fit) = kept.fit {
            self.turn_fit_on(fit);
        }
    }

    fn turn_fit_on(&mut self, fit: ViewerFit) {
        self.fit = Some(fit);
        self.refit();
        if self.fit == Some(ViewerFit::View) {
            self.end_restore();
        }
        self.emit_view();
    }

    pub(super) fn open_view(&mut self) {
        let home = self.home_view();
        let fit = open_fit(self.shown_size(), self.viewport(), &self.insets);
        let opened = match self.beside {
            Some(_) => None,
            None => self.view_for(fit, &home, FitHold::Middle),
        };
        self.fit = opened.map(|_| fit);
        self.centered = opened.is_some();
        let next = opened.unwrap_or_else(|| self.held_view(&home));
        self.apply_view(&next, MovedBy::Viewer);
    }

    pub(super) fn glide_to_fit(&mut self, fit: ViewerFit) -> ViewerViewState {
        if self.still.on || self.page_showing {
            return self.shown_view();
        }
        let from = self.restore_target.unwrap_or(self.view);
        let Some(target) = self.view_for(fit, &from, FitHold::Middle) else {
            return self.shown_view();
        };
        self.opens = false;
        self.before_marks = None;
        if fit == ViewerFit::View {
            self.end_restore();
        } else if let Some(kept) = self.restore_target.filter(|kept| kept.zoom != target.zoom) {
            let viewport = self.viewport();
            let middle = (viewport.width / 2.0, viewport.height / 2.0);
            let floor = self.least_zoom();
            self.restore_target = Some(bare(&zoom_at(
                &kept,
                target.zoom.get(),
                middle.0,
                middle.1,
                floor,
            )));
            self.restore_anchor = None;
        }
        self.fit = Some(fit);
        self.centered = true;
        self.glide_view(&target, None);
        ViewerViewState {
            fit: self.fit,
            ..target
        }
    }

    pub(super) fn reset_view(&mut self) -> ViewerViewState {
        if self.still.on || self.page_showing {
            return self.shown_view();
        }
        self.centered = false;
        self.leave_kept_place();
        let target = self.held_view(&self.home_view());
        self.glide_view(&target, None);
        target
    }

    /// A wheel turn. One that would leave the view where it is keeps the fit on.
    pub(super) fn scroll_view(&mut self, next: &ViewerViewState) {
        if self.fit.is_some() && same_view(&self.held_view(next), &self.view) {
            return;
        }
        self.apply_view(next, MovedBy::User);
    }

    pub(super) fn restore_view(&mut self, value: &Loose) -> bool {
        let Some(next) = sanitize_view(value) else {
            return false;
        };
        let fit = requests::known(value.get("fit"));
        self.centered = fit.is_some();
        self.restore_anchor = None;
        self.apply_view(&next, MovedBy::Restore);
        if let Some(fit) = fit {
            self.turn_fit_on(fit);
        }
        true
    }

    pub(super) fn announce_view(&mut self) {
        if !self.mounted.is_empty() && !self.still.on && !self.page_showing {
            self.emit_view();
        }
    }

    /// Puts the view right after the boards or the canvas changed size.
    pub(super) fn reclamp_view(&mut self) {
        if self.page_showing {
            return;
        }
        if self.opens && self.opening {
            self.open_view();
            return;
        }
        self.restore_target = self.restore_target.map(|kept| self.anchored_target(&kept));
        if self.fit.is_some() {
            self.refit();
            return;
        }
        if let Some(kept) = self.restore_target {
            self.apply_view(&kept, MovedBy::Restore);
            return;
        }
        let clamped = self.held_view(&self.view);
        if !same_view(&clamped, &self.view) {
            self.apply_view(&clamped, MovedBy::Viewer);
        }
    }

    fn home_view(&self) -> ViewerViewState {
        let viewport = self.viewport();
        if self.beside.is_some() {
            let whole = js::min(1.0, viewport.width / self.content.width);
            let zoom = clamp_zoom(whole, self.least_zoom());
            let x = js::round((viewport.width - self.content.width * zoom) / 2.0);
            return view_at(x, insets_at_zoom(&self.insets, zoom).top.get(), zoom);
        }
        let widths: Vec<f64> = self.mounted.iter().map(|entry| entry.page.width).collect();
        initial_view(&widths, viewport.width, self.insets.top.get())
    }

    pub(super) fn zoom_around(&mut self, factor: f64, x: f64, y: f64) {
        let zoom = self.view.zoom.get() * factor;
        let next = zoom_at(&self.view, zoom, x, y, self.least_zoom());
        self.apply_view(&next, MovedBy::User);
    }

    pub(super) fn zoom_around_center(&mut self, factor: f64) {
        let viewport = self.viewport();
        self.zoom_around(factor, viewport.width / 2.0, viewport.height / 2.0);
    }

    pub(super) fn set_insets(&mut self, value: &Loose) {
        self.insets = requests::insets(value);
        if self.page_showing {
            self.place_pdf();
        } else {
            self.reclamp_view();
        }
    }

    /// Glides to a badge of the canvas, and pops it there.
    pub(super) fn glide_to_badge(&mut self, target: &ViewerViewState, badge: P::Node) {
        let target = self.held_view(target);
        if !same_view(&target, &self.view) {
            self.leave_kept_place();
        }
        self.glide_view(&target, Some(badge));
    }

    /// The canvas changed size.
    pub fn on_resized(&mut self) {
        if self.still.on {
            self.place_still();
            return;
        }
        self.reclamp_view();
        self.hold_headers_in_view();
        self.announce_view();
    }
}
