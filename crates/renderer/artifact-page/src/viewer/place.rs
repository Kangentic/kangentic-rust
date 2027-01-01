//! Where the canvas stands, and what moves it.

use kangentic_shared_content::artifacts::view_zoom::{GLIDE_MS, clamp_zoom, zoom_at};
use kangentic_shared_content::artifacts::viewer_protocol::{
    ViewerEvent, ViewerPlace, ViewerViewState,
};
use kangentic_shared_types::ViewerFit;

use super::boards::MountedBoard;
use super::{Page, Viewer, px, requests, written};
use crate::js;
use crate::loose::Loose;
use crate::mark_math::ease_out_cubic;
use crate::view_math::{
    BOARD_HEADER_HEIGHT, BoardPlace, BoardToHold, CANVAS_PADDING, FitHold, Origin, Size,
    board_to_hold, board_tops, centered_top, clamp_pan, fit_board, fit_view, fit_width,
    header_scale, held_board, initial_view, insets_at_zoom, open_fit, sanitize_view,
    top_under_controls, view_at, view_between, y_held_on_board, zoom_floor,
};

/// The board a kept place was on, so the place follows it when boards above it change height.
#[derive(Debug, Clone)]
pub(super) struct BoardAnchor {
    file: String,
    top: f64,
    y: f64,
    /// Every board's file then, in order, and those of the settled boards. They tell which one moved since.
    files: Vec<String>,
    settled: Vec<String>,
}

/// Where the view was when a board's Fit was pressed. A second press goes back there.
#[derive(Debug, Clone)]
pub(super) struct PlaceBeforeFit {
    view: ViewerViewState,
    centered: bool,
    rest_board: Option<String>,
    anchor: Option<BoardAnchor>,
}

/// The board that its own Fit is on for.
#[derive(Debug, Clone)]
pub(super) struct BoardFit {
    pub file: String,
    /// `None` for a canvas that opened fitted.
    before: Option<PlaceBeforeFit>,
}

/// A place that a new version, or the end of its marks, goes back to.
#[derive(Debug, Clone)]
pub(super) struct KeptPlace {
    pub view: ViewerViewState,
    pub fit: Option<ViewerFit>,
    pub board_fit: Option<BoardFit>,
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
        self.set_board_fit(None);
        self.before_marks = None;
        self.end_restore();
    }

    /// Turns a board's own Fit on or off, and draws the buttons so. Every pan calls it, so it writes only a change.
    pub(super) fn set_board_fit(&mut self, next: Option<BoardFit>) {
        self.board_fit = next;
        let file = self.board_fit.as_ref().map(|fit| &fit.file);
        if file == self.lit_fit.as_ref() {
            return;
        }
        self.lit_fit = file.cloned();
        for entry in &self.mounted {
            self.render_fit(&entry.fit, &entry.board.file);
        }
    }

    fn heights(&self) -> Vec<f64> {
        let heights = self.mounted.iter();
        heights
            .map(|entry| entry.page.sizing.get().height)
            .collect()
    }

    pub(super) fn tops(&self) -> Vec<f64> {
        board_tops(&self.heights())
    }

    /// The place of a board in the shown version, by its file.
    pub(super) fn position_of(&self, file: &str) -> Option<usize> {
        self.mounted
            .iter()
            .position(|entry| entry.board.file == file)
    }

    fn files(&self) -> Vec<String> {
        let files = self.mounted.iter().map(|entry| &entry.board.file);
        files.cloned().collect()
    }

    fn settled_files(&self) -> Vec<String> {
        let settled = self
            .mounted
            .iter()
            .filter(|entry| entry.board.picked_option().is_some());
        settled.map(|entry| entry.board.file.clone()).collect()
    }

    /// A board as the anchor of a view whose `y` this is.
    pub(super) fn anchor_on(&self, index: usize, y: f64) -> Option<BoardAnchor> {
        Some(BoardAnchor {
            file: self.mounted.get(index)?.board.file.clone(),
            top: *self.tops().get(index)?,
            y,
            files: self.files(),
            settled: self.settled_files(),
        })
    }

    /// The board that fills most of the view, as its anchor.
    pub(super) fn anchor_at(&self, place: &ViewerViewState) -> Option<BoardAnchor> {
        let under_title = |(entry, top): (&std::rc::Rc<MountedBoard<P::Node>>, f64)| BoardPlace {
            origin: Origin {
                left: CANVAS_PADDING,
                top: top + BOARD_HEADER_HEIGHT,
            },
            size: entry.size(),
        };
        let boards: Vec<BoardPlace> = self
            .mounted
            .iter()
            .zip(self.tops())
            .map(under_title)
            .collect();
        let index = held_board(place, &boards, self.viewport(), &self.insets)?;
        self.anchor_on(index, place.y.get())
    }

    /// The board an anchor holds on now: its own, or the one that took its spot.
    pub(super) fn board_held_by(&self, anchor: &BoardAnchor) -> Option<BoardToHold> {
        let mut settled = self.settled_files();
        settled.retain(|file| !anchor.settled.contains(file));
        board_to_hold(&anchor.files, &self.files(), &anchor.file, &settled)
    }

    /// The target with its `y` moved, so that the anchor's board stays where it was on screen. A board that took the
    /// spot of another starts where that one did, or right under the controls when that was scrolled past.
    fn held_on_anchor(
        &self,
        target: &ViewerViewState,
        anchor: Option<&BoardAnchor>,
    ) -> ViewerViewState {
        let anchored = || {
            let anchor = anchor.filter(|_| self.leaving.is_empty())?;
            let held = self.board_held_by(anchor)?;
            let top = *self.tops().get(held.index)?;
            let zoom = target.zoom.get();
            let y = y_held_on_board(anchor.y, zoom, anchor.top, top);
            let y = if held.same {
                y
            } else {
                js::max(y, top_under_controls(top, zoom, &self.insets))
            };
            Some(view_at(target.x.get(), y, zoom))
        };
        anchored().unwrap_or(*target)
    }

    fn anchored_target(&self, target: &ViewerViewState) -> ViewerViewState {
        self.held_on_anchor(target, self.restore_anchor.as_ref())
    }

    /// Where a board's own Fit puts the view. Until the new boards are drawn, the version before is the one on screen.
    fn board_fit_view(&self, file: &str) -> Option<ViewerViewState> {
        let boards = if self.leaving.is_empty() {
            &self.mounted
        } else {
            &self.leaving_version.as_ref()?.boards
        };
        let entry = boards.iter().find(|entry| entry.board.file == file)?;
        let Origin { left, top } = entry.drawn_at.get();
        let place = BoardPlace {
            origin: Origin {
                left,
                top: top + BOARD_HEADER_HEIGHT,
            },
            size: entry.size(),
        };
        fit_board(
            &place,
            self.viewport(),
            &self.insets,
            entry.side_tab_width(),
        )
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
        let rest = self.rest_board.as_ref();
        let rest = rest.and_then(|file| self.board_fit_view(file));
        clamp_pan(
            &asked,
            self.content,
            viewport,
            &insets,
            rest_top,
            rest.as_ref(),
        )
    }

    /// The view as the app keeps it.
    pub(super) fn shown_view(&self) -> ViewerPlace {
        let fit_board = self.board_fit.as_ref().map(|fit| fit.file.clone());
        let rest_board = self.rest_board.clone().filter(|_| fit_board.is_none());
        ViewerPlace {
            view: ViewerViewState {
                fit: self.fit,
                ..self.view
            },
            fit_board,
            rest_board,
        }
    }

    pub(super) fn emit_view(&mut self) {
        if self.waiting {
            return;
        }
        self.emit(ViewerEvent::View(self.shown_view()));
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
            self.set_board_fit(None);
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
            self.hide_tip();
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
        let next = if let Some(fit) = &self.board_fit {
            self.board_fit_view(&fit.file)
        } else {
            let from = self.restore_target.unwrap_or(self.view);
            self.fit
                .and_then(|fit| self.view_for(fit, &from, FitHold::Top))
        };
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
        // A board that was settled or is gone takes its own Fit with it. The zoom stays.
        let stays = |fitted: &&BoardFit| match &kept.anchor {
            Some(anchor) if anchor.file == fitted.file => {
                self.board_held_by(anchor).is_some_and(|held| held.same)
            }
            _ => self.position_of(&fitted.file).is_some(),
        };
        let board_fit = kept.board_fit.as_ref().filter(stays).cloned();
        self.turn_kept_fit_on(kept.fit, board_fit);
    }

    /// Turns on the fit a kept place had, if it had one, and fits the boards as they are now.
    fn turn_kept_fit_on(&mut self, fit: Option<ViewerFit>, board_fit: Option<BoardFit>) {
        if fit.is_none() && board_fit.is_none() {
            return;
        }
        self.fit = fit.filter(|_| board_fit.is_none());
        if let Some(board_fit) = &board_fit {
            self.rest_board = Some(board_fit.file.clone());
        }
        self.set_board_fit(board_fit);
        self.refit();
        if self.fit != Some(ViewerFit::Width) {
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
        self.set_board_fit(None);
        self.rest_board = None;
        self.centered = opened.is_some();
        let next = opened.unwrap_or_else(|| self.held_view(&home));
        self.apply_view(&next, MovedBy::Viewer);
    }

    pub(super) fn glide_to_fit(&mut self, fit: ViewerFit) -> ViewerPlace {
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
        self.set_board_fit(None);
        self.rest_board = None;
        self.centered = true;
        self.glide_view(&target, None);
        let fitted = ViewerViewState {
            fit: self.fit,
            ..target
        };
        fitted.into()
    }

    /// A press on a board's Fit. It glides to that board, and fits it again whenever it or the view changes size. A
    /// second press goes back to where the view was, or to 100% on a canvas that opened fitted.
    pub(super) fn toggle_board_fit(&mut self, file: &str) {
        if self.still.on || self.page_showing {
            return;
        }
        let is_lit = self.board_fit.as_ref().is_some_and(|fit| fit.file == file);
        let target = if is_lit {
            None
        } else {
            self.board_fit_view(file)
        };
        if !is_lit && target.is_none() {
            return;
        }
        let already_held = self.restore_anchor.take();
        self.opens = false;
        self.fit = None;
        self.before_marks = None;
        self.end_restore();
        if let Some(target) = target {
            // Pressed during a glide, the place before is where that was going.
            let place = self.glide.as_ref().map_or(self.view, |glide| glide.target);
            // While the version before is on screen, the next one's boards say nothing about this place.
            let anchor = if self.leaving.is_empty() {
                self.anchor_at(&place)
            } else {
                already_held.map(|anchor| BoardAnchor {
                    y: place.y.get(),
                    ..anchor
                })
            };
            let before = PlaceBeforeFit {
                view: place,
                centered: self.centered,
                rest_board: self.rest_board.take(),
                anchor,
            };
            self.centered = false;
            self.rest_board = Some(file.to_owned());
            self.set_board_fit(Some(BoardFit {
                file: file.to_owned(),
                before: Some(before),
            }));
            self.start_fit_glide(&target);
            return;
        }
        let before = self.board_fit.take().and_then(|fit| fit.before);
        self.set_board_fit(None);
        let back = if let Some(before) = before {
            self.centered = before.centered;
            self.rest_board = before.rest_board;
            self.held_on_anchor(&before.view, before.anchor.as_ref())
        } else {
            let viewport = self.viewport();
            let (x, y) = (viewport.width / 2.0, viewport.height / 2.0);
            zoom_at(&self.view, 1.0, x, y, self.least_zoom())
        };
        self.start_fit_glide(&self.held_view(&back));
    }

    /// Glides there, and says so at once, so the app's zoom changes with the press and not after the glide.
    fn start_fit_glide(&mut self, target: &ViewerViewState) {
        if !self.waiting {
            let shown = self.shown_view();
            let view = ViewerViewState {
                fit: shown.view.fit,
                ..*target
            };
            self.emit(ViewerEvent::View(ViewerPlace { view, ..shown }));
            self.send_rested_view();
        }
        self.glide_view(target, None);
    }

    pub(super) fn reset_view(&mut self) -> ViewerPlace {
        if self.still.on || self.page_showing {
            return self.shown_view();
        }
        self.centered = false;
        self.rest_board = None;
        self.leave_kept_place();
        let target = self.held_view(&self.home_view());
        self.glide_view(&target, None);
        target.into()
    }

    /// A wheel turn. One that would leave the view where it is keeps the fit on.
    pub(super) fn scroll_view(&mut self, next: &ViewerViewState) {
        let is_fitted = self.fit.is_some() || self.board_fit.is_some();
        if is_fitted && same_view(&self.held_view(next), &self.view) {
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
        let mounted_file = |key: &str| {
            let file = value.get(key).as_text()?;
            self.position_of(file).map(|_| file.to_owned())
        };
        let fitted = mounted_file("fitBoard");
        // Before the view is held to the edge of the canvas, which reaches out to this board.
        self.rest_board = fitted.clone().or_else(|| mounted_file("restBoard"));
        self.apply_view(&next, MovedBy::Restore);
        let board_fit = fitted.map(|file| BoardFit { file, before: None });
        self.turn_kept_fit_on(fit, board_fit);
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
        if self.fit.is_some() || self.board_fit.is_some() {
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
