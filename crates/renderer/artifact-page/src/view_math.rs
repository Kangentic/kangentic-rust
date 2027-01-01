//! Where the canvas stands: its fits, how far it moves, and where a board's title and tab are held.

use kangentic_shared_content::artifacts::view_zoom::{
    MAX_ZOOM, MIN_FIT_VIEW_ZOOM, MIN_ZOOM, clamp_zoom, zoom_at,
};
use kangentic_shared_content::artifacts::viewer_protocol::{ViewerInsets, ViewerViewState};
use kangentic_shared_types::ViewerFit;

use crate::js;
use crate::loose::Loose;

/// The room around the boards, in canvas pixels.
pub const CANVAS_PADDING: f64 = 48.0;
pub const BOARD_GAP: f64 = 64.0;
pub const BOARD_HEADER_HEIGHT: f64 = 36.0;
pub const MIN_BOARD_HEIGHT: f64 = 40.0;
pub const MAX_BOARD_HEIGHT: f64 = 30_000.0;
/// How many times a board's height is taken before it stays as it is.
pub const MAX_BOARD_HEIGHT_CHANGES: u32 = 8;

const MAX_HEADER_SCALE: f64 = 3.0;
const HEADER_ROW_HEIGHT: f64 = 28.0;
const HEADER_MARGIN: f64 = BOARD_HEADER_HEIGHT - HEADER_ROW_HEIGHT;
pub const HEADER_TOP_ROOM: f64 = 24.0;
pub const HEADER_LEFT_ROOM: f64 = 24.0;
pub const HEADER_RIGHT_ROOM: f64 = 12.0;
pub const HEADER_TITLE_ROOM: f64 = 96.0;
/// The space between two parts of a board's title row, as `viewer.css` draws it.
pub const HEADER_PART_GAP: f64 = 8.0;
const HEADER_CLIP_SLOP: f64 = 0.5;
pub const SIDE_TAB_TOP_ROOM: f64 = 4.0;
const SIDE_TAB_FIT_SLOP: f64 = 0.5;
const FIT_SIDE_ROOM: f64 = BOARD_GAP;
const FIT_BOTTOM_ROOM: f64 = 8.0;
/// A canvas that would open smaller than this in Fit view opens in Fit width.
pub const MIN_FIT_ZOOM: f64 = 0.5;

/// A width and a height, in the pixels its use names.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(test, derive(serde::Serialize, serde::Deserialize))]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    #[must_use]
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

/// The top left corner of a board's page on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct Origin {
    pub left: f64,
    pub top: f64,
}

/// A view with no fit on.
#[must_use]
pub fn view_at(x: f64, y: f64, zoom: f64) -> ViewerViewState {
    ViewerViewState {
        x: x.into(),
        y: y.into(),
        zoom: zoom.into(),
        fit: None,
    }
}

/// No floating controls over the canvas.
#[must_use]
pub fn no_insets() -> ViewerInsets {
    ViewerInsets {
        top: 0.0.into(),
        bottom: 0.0.into(),
    }
}

/// A view sent to the page, or `None` when it is not three finite numbers.
#[must_use]
pub fn sanitize_view(value: &Loose) -> Option<ViewerViewState> {
    let part = |name: &str| value.get(name).as_finite();
    Some(view_at(
        part("x")?,
        part("y")?,
        clamp_zoom(part("zoom")?, MIN_FIT_VIEW_ZOOM),
    ))
}

fn clamp_axis(
    offset: f64,
    content_size: f64,
    viewport_size: f64,
    padding: f64,
    fitted: f64,
) -> f64 {
    if content_size <= viewport_size {
        return fitted;
    }
    if content_size - padding * 2.0 <= viewport_size {
        return js::round((viewport_size - content_size) / 2.0);
    }
    js::min(0.0, js::max(viewport_size - content_size, offset))
}

/// `held`, let out toward `offset` as far as `place`, when that is the way the limit pulled it back.
fn reach_to(offset: f64, held: f64, place: f64) -> f64 {
    if offset > held {
        js::max(held, js::min(offset, place))
    } else {
        js::min(held, js::max(offset, place))
    }
}

/// The view, stopped where the boards end. `rest_top` holds boards that fit whole where a fit put them. `rest` is
/// where a fit put one board, which can be past the edge that the others set. The limit reaches out to it.
#[must_use]
pub fn clamp_pan(
    view: &ViewerViewState,
    content: Size,
    viewport: Size,
    insets: &ViewerInsets,
    rest_top: Option<f64>,
    rest: Option<&ViewerViewState>,
) -> ViewerViewState {
    if content.is_empty() || viewport.is_empty() {
        return *view;
    }
    let zoom = view.zoom.get();
    let scaled_width = content.width * zoom;
    let scaled_height = content.height * zoom;
    let padding = CANVAS_PADDING * zoom;
    let top = insets.top.get();
    let room = viewport.height - top - insets.bottom.get();
    let boards_fit = scaled_height - padding * 2.0 <= room;
    let x = clamp_axis(
        view.x.get(),
        scaled_width,
        viewport.width,
        padding,
        js::round((viewport.width - scaled_width) / 2.0),
    );
    let y = rest_top
        .filter(|_| boards_fit)
        .unwrap_or_else(|| top + clamp_axis(view.y.get() - top, scaled_height, room, padding, 0.0));
    let Some(rest) = rest else {
        return view_at(x, y, zoom);
    };
    // Zoomed since, the place moves with the middle of the view, as a zoom there would move it.
    let place = if rest.zoom == view.zoom {
        *rest
    } else {
        zoom_at(
            rest,
            zoom,
            viewport.width / 2.0,
            viewport.height / 2.0,
            zoom,
        )
    };
    view_at(
        reach_to(view.x.get(), x, place.x.get()),
        reach_to(view.y.get(), y, place.y.get()),
        zoom,
    )
}

/// How much larger than the canvas a board's title is drawn, so it stays readable zoomed out.
#[must_use]
pub fn header_scale(zoom: f64) -> f64 {
    js::min(
        MAX_HEADER_SCALE,
        js::max(1.0, 1.0 / clamp_zoom(zoom, MIN_ZOOM)),
    )
}

fn clamp_to_range(value: f64, least: f64, most: f64) -> f64 {
    js::min(js::max(value, least), js::max(least, most))
}

/// Where a board keeps Copy and Play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardTabSide {
    Top,
    Side,
}

impl BoardTabSide {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Side => "side",
        }
    }
}

#[must_use]
pub fn board_tab_side(board_width: f64, board_height: f64) -> BoardTabSide {
    if board_height > board_width {
        BoardTabSide::Side
    } else {
        BoardTabSide::Top
    }
}

/// A board's title row, held inside the view.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize), serde(rename_all = "camelCase"))]
pub struct HeldHeader {
    pub shift_x: f64,
    /// Its width when it is cut, in its own pixels.
    pub header_width: Option<f64>,
}

/// `beside_title_width` is what the row keeps beside its title, in its own pixels: [`least_beside_title`].
#[must_use]
pub fn held_header(
    view: &ViewerViewState,
    viewport_width: f64,
    origin: Origin,
    board_width: f64,
    beside_title_width: f64,
) -> HeldHeader {
    let zoom = view.zoom.get();
    let scale = header_scale(zoom);
    let visible_left = (HEADER_LEFT_ROOM - view.x.get()) / zoom;
    let visible_right = (viewport_width - HEADER_RIGHT_ROOM - view.x.get()) / zoom;
    let least_width = js::min(
        board_width,
        (beside_title_width + HEADER_TITLE_ROOM) * scale,
    );
    let shift_x = clamp_to_range(visible_left - origin.left, 0.0, board_width - least_width);
    let held_width = clamp_to_range(
        visible_right - (origin.left + shift_x),
        least_width,
        board_width - shift_x,
    );
    let clipped = shift_x > 0.0 || held_width < board_width - HEADER_CLIP_SLOP;
    HeldHeader {
        shift_x,
        header_width: clipped.then_some(held_width / scale),
    }
}

/// The tab beside a tall board, held inside the view.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize), serde(rename_all = "camelCase"))]
pub struct HeldSideTab {
    pub shift_y: f64,
    pub shown: bool,
}

/// `band_top` is where the floating controls end, in screen pixels.
#[must_use]
pub fn held_side_tab(
    view: &ViewerViewState,
    viewport_width: f64,
    band_top: f64,
    origin: Origin,
    board: Size,
    tab: Size,
) -> HeldSideTab {
    let zoom = view.zoom.get();
    let scale = header_scale(zoom);
    let held_top = (band_top + SIDE_TAB_TOP_ROOM - view.y.get()) / zoom;
    let tab_right = view.x.get() + (origin.left + board.width + tab.width * scale) * zoom;
    HeldSideTab {
        shift_y: clamp_to_range(
            held_top - origin.top,
            0.0,
            board.height - tab.height * scale,
        ),
        shown: tab_right <= viewport_width + SIDE_TAB_FIT_SLOP,
    }
}

/// The insets with room for the first title, which is drawn larger the further out the zoom is.
#[must_use]
pub fn insets_at_zoom(insets: &ViewerInsets, zoom: f64) -> ViewerInsets {
    let header_top = (CANVAS_PADDING + BOARD_HEADER_HEIGHT - HEADER_MARGIN) * zoom
        - HEADER_ROW_HEIGHT * header_scale(zoom) * zoom;
    ViewerInsets {
        top: (insets.top.get() + js::max(0.0, (HEADER_TOP_ROOM - header_top).ceil())).into(),
        bottom: insets.bottom,
    }
}

/// Where the rows a fit may use start, and how high they are together.
fn fit_rows(viewport_height: f64, insets: &ViewerInsets) -> (f64, f64) {
    let top = insets.top.get() + HEADER_TOP_ROOM;
    (
        top,
        viewport_height - top - insets.bottom.get() - FIT_BOTTOM_ROOM,
    )
}

/// The view's `y` that centers the boards between the controls.
#[must_use]
pub fn centered_top(
    content_height: f64,
    viewport_height: f64,
    zoom: f64,
    insets: &ViewerInsets,
) -> f64 {
    let (top, height) = fit_rows(viewport_height, insets);
    let header_top = (CANVAS_PADDING + BOARD_HEADER_HEIGHT
        - HEADER_MARGIN
        - HEADER_ROW_HEIGHT * header_scale(zoom))
        * zoom;
    let bottom = (content_height - CANVAS_PADDING) * zoom;
    js::round(top + (height - (bottom - header_top)) / 2.0 - header_top)
}

#[must_use]
pub fn view_between(
    from: &ViewerViewState,
    to: &ViewerViewState,
    progress: f64,
) -> ViewerViewState {
    let between = |start: f64, end: f64| start + (end - start) * progress;
    view_at(
        between(from.x.get(), to.x.get()),
        between(from.y.get(), to.y.get()),
        between(from.zoom.get(), to.zoom.get()),
    )
}

/// The zoom that fits the boards' width, and the one that fits their height.
fn fit_zooms(content: Size, viewport: Size, insets: &ViewerInsets) -> Size {
    let frames_height = content.height - CANVAS_PADDING * 2.0 - BOARD_HEADER_HEIGHT;
    let (_, rows) = fit_rows(viewport.height, insets);
    let width = (viewport.width - FIT_SIDE_ROOM * 2.0) / (content.width - CANVAS_PADDING * 2.0);
    // The title is drawn at one size on screen between a zoom of 1 and a third, and scales outside that.
    let shrunk = (rows - HEADER_ROW_HEIGHT) / (frames_height + HEADER_MARGIN);
    let height = if shrunk > 1.0 {
        rows / (frames_height + BOARD_HEADER_HEIGHT)
    } else if shrunk * MAX_HEADER_SCALE >= 1.0 {
        shrunk
    } else {
        rows / (frames_height + HEADER_MARGIN + HEADER_ROW_HEIGHT * MAX_HEADER_SCALE)
    };
    Size { width, height }
}

/// Fit view: every board on screen. `None` while the boards or the view have no size.
#[must_use]
pub fn fit_view(content: Size, viewport: Size, insets: &ViewerInsets) -> Option<ViewerViewState> {
    if content.is_empty() || viewport.is_empty() {
        return None;
    }
    let zooms = fit_zooms(content, viewport, insets);
    let zoom = clamp_zoom(js::min(zooms.width, zooms.height), MIN_FIT_VIEW_ZOOM);
    Some(view_at(
        js::round((viewport.width - content.width * zoom) / 2.0),
        centered_top(content.height, viewport.height, zoom, insets),
        zoom,
    ))
}

/// What stays in place when Fit width changes the zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FitHold {
    #[default]
    Middle,
    Top,
}

/// Fit width: the boards as wide as the view, and never past 100%.
#[must_use]
pub fn fit_width(
    view: &ViewerViewState,
    content: Size,
    viewport: Size,
    insets: &ViewerInsets,
    hold: FitHold,
) -> Option<ViewerViewState> {
    if content.is_empty() || viewport.is_empty() {
        return None;
    }
    let zoom = clamp_zoom(
        js::min(1.0, fit_zooms(content, viewport, insets).width),
        MIN_ZOOM,
    );
    let kept = zoom_at(
        view,
        zoom,
        viewport.width / 2.0,
        viewport.height / 2.0,
        MIN_ZOOM,
    );
    let fit_insets = insets_at_zoom(insets, zoom);
    let from_zoom = view.zoom.get();
    let y = match hold {
        FitHold::Top => {
            let from_top = insets_at_zoom(insets, from_zoom).top.get();
            fit_insets.top.get() + (view.y.get() - from_top) * (zoom / from_zoom)
        }
        FitHold::Middle => kept.y.get(),
    };
    let rest_top = centered_top(content.height, viewport.height, zoom, insets);
    let held = view_at(kept.x.get(), js::round(y), kept.zoom.get());
    Some(clamp_pan(
        &held,
        content,
        viewport,
        &fit_insets,
        Some(rest_top),
        None,
    ))
}

/// The fit a canvas opens in: the whole of it, or its width when the whole would be too small to read.
#[must_use]
pub fn open_fit(content: Size, viewport: Size, insets: &ViewerInsets) -> ViewerFit {
    let zooms = fit_zooms(content, viewport, insets);
    if js::min(zooms.width, zooms.height) >= MIN_FIT_ZOOM || zooms.width <= zooms.height {
        ViewerFit::View
    } else {
        ViewerFit::Width
    }
}

/// A board's page on the canvas, under its title.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct BoardPlace {
    #[cfg_attr(test, serde(flatten))]
    pub origin: Origin,
    #[cfg_attr(test, serde(flatten))]
    pub size: Size,
}

/// The zoom that fits a board and the tab beside it across the view. The tab keeps its size on screen as the
/// title does, so its room is worked out in the three steps of [`fit_zooms`].
fn side_tab_width_zoom(board_width: f64, viewport_width: f64, tab_width: f64) -> f64 {
    let room = viewport_width - FIT_SIDE_ROOM;
    let enlarged = room / (board_width + tab_width);
    if enlarged > 1.0 {
        return enlarged;
    }
    let kept = (room - tab_width) / board_width;
    if kept * MAX_HEADER_SCALE >= 1.0 {
        kept
    } else {
        room / (board_width + tab_width * MAX_HEADER_SCALE)
    }
}

/// Fits one board with its title between the controls. A tall board that would come out too small to read is as wide
/// as the view from its top, and never past 100%. `tab_width` is the tab beside a tall board, in its own pixels.
#[must_use]
pub fn fit_board(
    board: &BoardPlace,
    viewport: Size,
    insets: &ViewerInsets,
    tab_width: f64,
) -> Option<ViewerViewState> {
    let Size { width, height } = board.size;
    if board.size.is_empty() || viewport.is_empty() {
        return None;
    }
    // The board as a canvas of its own, which the fits of a canvas know how to fit.
    let content = Size::new(
        width + CANVAS_PADDING * 2.0,
        height + CANVAS_PADDING * 2.0 + BOARD_HEADER_HEIGHT,
    );
    let zooms = fit_zooms(content, viewport, insets);
    let on_side = board_tab_side(width, height) == BoardTabSide::Side;
    let width_zoom = if on_side {
        side_tab_width_zoom(width, viewport.width, tab_width)
    } else {
        zooms.width
    };
    let from_top = on_side && zooms.height < width_zoom && zooms.height < MIN_FIT_ZOOM;
    let wanted = if from_top {
        js::min(1.0, width_zoom)
    } else {
        js::min(js::min(width_zoom, zooms.height), MAX_ZOOM)
    };
    let zoom = clamp_zoom(wanted, MIN_FIT_VIEW_ZOOM);
    let centered_left = (viewport.width - width * zoom) / 2.0;
    let tab_room = if on_side {
        tab_width * header_scale(zoom) * zoom
    } else {
        0.0
    };
    let left = js::min(centered_left, viewport.width - tab_room - width * zoom);
    let x = left - board.origin.left * zoom;
    let header_top = board.origin.top - BOARD_HEADER_HEIGHT;
    let y = if from_top {
        top_under_controls(header_top, zoom, insets)
    } else {
        centered_top(content.height, viewport.height, zoom, insets)
            - (header_top - CANVAS_PADDING) * zoom
    };
    // Rounded down beside a tab, so half a pixel never hides the tab.
    let x = if on_side { x.floor() } else { js::round(x) };
    Some(view_at(x, js::round(y), zoom))
}

/// The view's `y` that puts a board's title right under the controls. `top` is the board's own, as [`board_tops`]
/// has it.
#[must_use]
pub fn top_under_controls(top: f64, zoom: f64, insets: &ViewerInsets) -> f64 {
    let header_top = (top + HEADER_ROW_HEIGHT - HEADER_ROW_HEIGHT * header_scale(zoom)) * zoom;
    js::round(insets.top.get() + HEADER_TOP_ROOM - header_top)
}

/// The furthest out this canvas zooms.
#[must_use]
pub fn zoom_floor(content: Size, viewport: Size, insets: &ViewerInsets) -> f64 {
    fit_view(content, viewport, insets)
        .map_or(MIN_ZOOM, |whole| js::min(MIN_ZOOM, whole.zoom.get()))
}

#[must_use]
pub fn column_width(board_widths: &[f64]) -> f64 {
    board_widths.iter().copied().reduce(js::max).unwrap_or(0.0)
}

/// 100%, with the column of boards centered when it fits.
#[must_use]
pub fn initial_view(board_widths: &[f64], viewport_width: f64, top: f64) -> ViewerViewState {
    let width = column_width(board_widths) + CANVAS_PADDING * 2.0;
    let x = if width <= viewport_width {
        js::round((viewport_width - width) / 2.0)
    } else {
        0.0
    };
    view_at(x, top, 1.0)
}

#[must_use]
pub fn board_tops(frame_heights: &[f64]) -> Vec<f64> {
    let mut top = CANVAS_PADDING;
    let mut tops = Vec::with_capacity(frame_heights.len());
    for height in frame_heights {
        tops.push(top);
        top += BOARD_HEADER_HEIGHT + height + BOARD_GAP;
    }
    tops
}

/// The board the view's top edge is on, the last one past them all. `None` when there is no board.
#[must_use]
pub fn board_at_view_top(
    view: &ViewerViewState,
    tops: &[f64],
    frame_heights: &[f64],
) -> Option<usize> {
    let edge = -view.y.get() / view.zoom.get();
    let ends_below = |(index, top): (usize, &f64)| {
        top + BOARD_HEADER_HEIGHT + frame_heights.get(index).copied().unwrap_or(0.0) > edge
    };
    let found = tops.iter().enumerate().position(ends_below);
    found.or_else(|| tops.len().checked_sub(1))
}

/// The board a kept place holds on: the one that fills most of the view between the controls. With none in it, the
/// one [`board_at_view_top`] names.
#[must_use]
pub fn held_board(
    view: &ViewerViewState,
    boards: &[BoardPlace],
    viewport: Size,
    insets: &ViewerInsets,
) -> Option<usize> {
    let (x, y, zoom) = (view.x.get(), view.y.get(), view.zoom.get());
    let mut held = None;
    let mut most = 0.0;
    for (index, BoardPlace { origin, size }) in boards.iter().enumerate() {
        let left = js::max(0.0, x + origin.left * zoom);
        let right = js::min(viewport.width, x + (origin.left + size.width) * zoom);
        let top = js::max(insets.top.get(), y + origin.top * zoom);
        let bottom = js::min(
            viewport.height - insets.bottom.get(),
            y + (origin.top + size.height) * zoom,
        );
        let area = js::max(0.0, right - left) * js::max(0.0, bottom - top);
        if area > most {
            most = area;
            held = Some(index);
        }
    }
    held.or_else(|| {
        let tops = boards
            .iter()
            .map(|board| board.origin.top - BOARD_HEADER_HEIGHT);
        let heights = boards.iter().map(|board| board.size.height);
        board_at_view_top(
            view,
            &tops.collect::<Vec<_>>(),
            &heights.collect::<Vec<_>>(),
        )
    })
}

/// The board to hold on to in the next version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct BoardToHold {
    /// Its place in the next version.
    pub index: usize,
    /// Whether it is the board that was held. Else it takes that board's spot.
    pub same: bool,
}

/// For each value, how many values the longest rising run through it has.
fn ordered_runs(values: &[usize]) -> Vec<usize> {
    let longest = |runs: &[usize], joins: &dyn Fn(usize) -> bool| {
        let joined = runs.iter().enumerate().filter(|(place, _)| joins(*place));
        1 + joined.map(|(_, run)| *run).max().unwrap_or(0)
    };
    let mut up_to = Vec::with_capacity(values.len());
    for value in values {
        let run = longest(&up_to, &|place| {
            values.get(place).is_some_and(|earlier| earlier < value)
        });
        up_to.push(run);
    }
    let mut from = vec![0; values.len()];
    for (place, value) in values.iter().enumerate().rev() {
        let run = longest(&from, &|later| {
            later > place && values.get(later).is_some_and(|next| next > value)
        });
        if let Some(slot) = from.get_mut(place) {
            *slot = run;
        }
    }
    up_to
        .iter()
        .zip(&from)
        .map(|(up_to, from)| up_to + from - 1)
        .collect()
}

/// The board of the next version that the view holds on to, once `file` was held in the one before. Both list the
/// boards' files in order. `settled` names the boards picked since.
///
/// It is the same board, unless that is gone or has moved: a settled board goes to the end, past the open ones that
/// followed it. Then the next board that kept its place takes the spot, or else the nearest one before. A board that
/// comes forward past another looks the same from between the two. Of those, the one that moved is the one in order
/// with fewer of the others.
#[must_use]
pub fn board_to_hold(
    before: &[String],
    after: &[String],
    file: &str,
    settled: &[String],
) -> Option<BoardToHold> {
    let held_before = before.iter().position(|name| name == file)?;
    let shared: Vec<usize> = after
        .iter()
        .filter_map(|name| before.iter().position(|other| other == name))
        .collect();
    let is_settled = |index: usize| before.get(index).is_some_and(|name| settled.contains(name));
    let passed = |index: usize| {
        let mut ahead = shared.iter().take_while(|other| **other != index);
        ahead.any(|earlier| *earlier > index)
    };
    let kept: Vec<usize> = shared
        .iter()
        .copied()
        .filter(|index| !(is_settled(*index) && passed(*index)))
        .collect();
    let runs = ordered_runs(&kept);
    let stayed = |index: usize| {
        let Some(place) = kept.iter().position(|other| *other == index) else {
            return false;
        };
        let run = runs.get(place).copied().unwrap_or(0);
        let mut ahead = kept.iter().zip(&runs).take(place);
        !ahead.any(|(earlier, earlier_run)| *earlier > index && *earlier_run >= run)
    };
    let as_held = |index: usize| {
        let name = before.get(index)?;
        Some(BoardToHold {
            index: after.iter().position(|other| other == name)?,
            same: index == held_before,
        })
    };
    let mut nearest = (held_before..before.len()).chain((0..held_before).rev());
    as_held(nearest.find(|index| stayed(*index))?)
}

/// What a board's title row holds, each part's width in the row's own pixels. A part that is not there is 0.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(
    test,
    derive(serde::Deserialize),
    serde(rename_all = "camelCase", default)
)]
pub struct HeaderParts {
    pub title: f64,
    /// The chip for Open or Resolved with its word.
    pub chip: f64,
    /// The same chip with its mark alone.
    pub chip_mark: f64,
    /// The chip for a wireframe, which keeps its word.
    pub fidelity: f64,
    /// The tab with its words. 0 while the tab is beside the board.
    pub tab_words: f64,
    pub tab_icons: f64,
}

/// What gave way in a title row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(test, derive(serde::Serialize), serde(rename_all = "camelCase"))]
pub struct HeaderStep {
    /// The tab shows its icons alone.
    pub icons: bool,
    /// The chip shows its mark alone.
    pub chip_mark: bool,
}

/// The width of the parts in a row, with the gaps between them.
fn parts_width(widths: &[f64]) -> f64 {
    let mut total = 0.0;
    let mut shown = 0_u32;
    for width in widths.iter().filter(|width| **width > 0.0) {
        total += width;
        shown += 1;
    }
    total + HEADER_PART_GAP * f64::from(shown.saturating_sub(1))
}

/// What gives way in a title row of this width. The words of the tab go first and all together, then the title
/// shortens to [`HEADER_TITLE_ROOM`], and then the chip keeps its mark alone.
#[must_use]
pub fn header_step(width: f64, parts: &HeaderParts) -> HeaderStep {
    if parts_width(&[parts.title, parts.chip, parts.fidelity, parts.tab_words]) <= width {
        return HeaderStep::default();
    }
    let title = js::min(parts.title, HEADER_TITLE_ROOM);
    HeaderStep {
        icons: parts.tab_words > 0.0,
        chip_mark: parts_width(&[title, parts.chip, parts.fidelity, parts.tab_icons]) > width,
    }
}

/// The width a title row never gives up beside its title: the chips at their least, and the tab's icons.
#[must_use]
pub fn least_beside_title(parts: &HeaderParts) -> f64 {
    let beside = parts_width(&[parts.chip_mark, parts.fidelity, parts.tab_icons]);
    if beside == 0.0 {
        0.0
    } else {
        beside + HEADER_PART_GAP
    }
}

/// The view's `y` after the board it was kept on moved from `kept_top` to `top`.
#[must_use]
#[expect(
    clippy::float_cmp,
    reason = "a board that did not move has the very same top"
)]
pub fn y_held_on_board(y: f64, zoom: f64, kept_top: f64, top: f64) -> f64 {
    if top == kept_top {
        y
    } else {
        y - (top - kept_top) * zoom
    }
}

/// How high a board is before its page says so: 16 by 10.
#[must_use]
pub fn starting_board_height(width: f64) -> f64 {
    js::round(width * 0.625)
}

/// A board's height, and what its page did to it so far.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(
    test,
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct BoardSizing {
    pub height: f64,
    pub changes: u32,
    pub last_change: f64,
}

impl BoardSizing {
    /// A board that has not said its height.
    #[must_use]
    pub fn starting(width: f64) -> Self {
        Self {
            height: starting_board_height(width),
            changes: 0,
            last_change: 0.0,
        }
    }
}

/// A height a board's page reported, or `None` when it changes nothing.
///
/// A page whose height follows its frame would grow or shrink for ever. A growth that repeats the last
/// one, or a shrink after a shrink, stops the board where it is, unless the page changed by itself
/// (`own_change`).
#[must_use]
pub fn accept_board_height(
    current: &BoardSizing,
    reported: Option<f64>,
    own_change: bool,
) -> Option<BoardSizing> {
    let reported = reported.filter(|height| height.is_finite())?;
    if current.changes >= MAX_BOARD_HEIGHT_CHANGES {
        return None;
    }
    let height = js::min(MAX_BOARD_HEIGHT, js::max(MIN_BOARD_HEIGHT, reported.ceil()));
    let change = height - current.height;
    if change == 0.0 {
        return None;
    }
    if change.abs() <= 1.0 {
        return (current.changes == 0).then_some(BoardSizing {
            height,
            changes: 1,
            last_change: 0.0,
        });
    }
    let repeats_growth =
        change > 0.0 && current.last_change > 0.0 && (change - current.last_change).abs() <= 2.0;
    let shrinks_again = change < 0.0 && current.last_change < 0.0;
    if !own_change && (repeats_growth || shrinks_again) {
        return Some(BoardSizing {
            changes: MAX_BOARD_HEIGHT_CHANGES,
            ..*current
        });
    }
    Some(BoardSizing {
        height,
        changes: current.changes + 1,
        last_change: change,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::{Case, load};
    use serde_json::json;

    use crate::loose::tests::loose;

    fn cases(name: &str) -> Vec<Case> {
        load(env!("CARGO_MANIFEST_DIR"), name)
    }

    fn sizes(case: &Case, first: usize) -> (Size, Size, ViewerInsets) {
        let number = |index: usize| case.argument::<f64>(first + index);
        (
            Size::new(number(0), number(1)),
            Size::new(number(2), number(3)),
            case.argument(first + 4),
        )
    }

    #[test]
    fn constants_match() {
        cases("view-math-constants")[0].assert_returns(&json!({
            "CANVAS_PADDING": CANVAS_PADDING,
            "BOARD_GAP": BOARD_GAP,
            "BOARD_HEADER_HEIGHT": BOARD_HEADER_HEIGHT,
            "MIN_BOARD_HEIGHT": MIN_BOARD_HEIGHT,
            "MAX_BOARD_HEIGHT": MAX_BOARD_HEIGHT,
            "MAX_BOARD_HEIGHT_CHANGES": MAX_BOARD_HEIGHT_CHANGES,
            "HEADER_TOP_ROOM": HEADER_TOP_ROOM,
            "HEADER_LEFT_ROOM": HEADER_LEFT_ROOM,
            "HEADER_RIGHT_ROOM": HEADER_RIGHT_ROOM,
            "HEADER_TITLE_ROOM": HEADER_TITLE_ROOM,
            "HEADER_PART_GAP": HEADER_PART_GAP,
            "SIDE_TAB_TOP_ROOM": SIDE_TAB_TOP_ROOM,
            "MIN_FIT_ZOOM": MIN_FIT_ZOOM,
            "NO_INSETS": no_insets(),
        }));
    }

    #[test]
    fn sanitizes_a_view() {
        for case in cases("sanitize-view") {
            case.assert_returns(&sanitize_view(&loose(case.raw_argument(0).unwrap())));
        }
    }

    #[test]
    fn stops_where_the_boards_end() {
        for case in cases("clamp-pan") {
            let (content, viewport, insets) = sizes(&case, 1);
            case.assert_returns(&clamp_pan(
                &case.argument(0),
                content,
                viewport,
                &insets,
                case.argument(6),
                case.argument::<Option<ViewerViewState>>(7).as_ref(),
            ));
        }
    }

    #[test]
    fn fits_the_view() {
        for case in cases("fit-view") {
            let (content, viewport, insets) = sizes(&case, 0);
            case.assert_returns(&fit_view(content, viewport, &insets));
        }
        for case in cases("open-fit") {
            let (content, viewport, insets) = sizes(&case, 0);
            case.assert_returns(&open_fit(content, viewport, &insets));
        }
        for case in cases("zoom-floor") {
            let (content, viewport, insets) = sizes(&case, 0);
            case.assert_returns(&zoom_floor(content, viewport, &insets));
        }
    }

    #[test]
    fn fits_one_board() {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Fitted {
            frame: BoardPlace,
            viewport_width: f64,
            viewport_height: f64,
            insets: ViewerInsets,
            tab_width: f64,
        }
        for case in cases("fit-board") {
            let fitted: Fitted = case.argument(0);
            case.assert_returns(&fit_board(
                &fitted.frame,
                Size::new(fitted.viewport_width, fitted.viewport_height),
                &fitted.insets,
                fitted.tab_width,
            ));
        }
        for case in cases("top-under-controls") {
            case.assert_returns(&top_under_controls(
                case.argument(0),
                case.argument(1),
                &case.argument(2),
            ));
        }
    }

    #[test]
    fn holds_on_to_a_board() {
        for case in cases("held-board") {
            let held = held_board(
                &case.argument(0),
                &case.argument::<Vec<BoardPlace>>(1),
                Size::new(case.argument(2), case.argument(3)),
                &case.argument(4),
            );
            // The original answers -1 for no board.
            case.assert_returns(&held.map_or(-1, |index| i64::try_from(index).unwrap()));
        }
        for case in cases("board-to-hold") {
            case.assert_returns(&board_to_hold(
                &case.argument::<Vec<String>>(0),
                &case.argument::<Vec<String>>(1),
                &case.argument::<String>(2),
                &case.argument::<Vec<String>>(3),
            ));
        }
    }

    #[test]
    fn shortens_a_title_row() {
        for case in cases("header-step") {
            case.assert_returns(&header_step(case.argument(0), &case.argument(1)));
        }
        for case in cases("least-beside-title") {
            case.assert_returns(&least_beside_title(&case.argument(0)));
        }
    }

    #[test]
    fn fits_the_width() {
        for case in cases("fit-width") {
            let (content, viewport, insets) = sizes(&case, 1);
            let hold = match case.argument::<String>(6).as_str() {
                "top" => FitHold::Top,
                _ => FitHold::Middle,
            };
            case.assert_returns(&fit_width(
                &case.argument(0),
                content,
                viewport,
                &insets,
                hold,
            ));
        }
    }

    #[test]
    fn makes_room_for_a_title() {
        for case in cases("header-scale") {
            case.assert_returns(&header_scale(case.argument(0)));
        }
        for case in cases("insets-at-zoom") {
            case.assert_returns(&insets_at_zoom(&case.argument(0), case.argument(1)));
        }
        for case in cases("centered-top") {
            case.assert_returns(&centered_top(
                case.argument(0),
                case.argument(1),
                case.argument(2),
                &case.argument(3),
            ));
        }
        for case in cases("board-tab-side") {
            case.assert_returns(&board_tab_side(case.argument(0), case.argument(1)).as_str());
        }
    }

    #[test]
    fn holds_a_title_and_a_tab_in_view() {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Held {
            view: ViewerViewState,
            viewport_width: f64,
            origin: Origin,
            board_width: f64,
            #[serde(default)]
            beside_title_width: f64,
            #[serde(default)]
            tab_width: f64,
            #[serde(default)]
            band_top: f64,
            #[serde(default)]
            board_height: f64,
            #[serde(default)]
            tab_height: f64,
        }
        for case in cases("held-header") {
            let held: Held = case.argument(0);
            case.assert_returns(&held_header(
                &held.view,
                held.viewport_width,
                held.origin,
                held.board_width,
                held.beside_title_width,
            ));
        }
        for case in cases("held-side-tab") {
            let held: Held = case.argument(0);
            case.assert_returns(&held_side_tab(
                &held.view,
                held.viewport_width,
                held.band_top,
                held.origin,
                Size::new(held.board_width, held.board_height),
                Size::new(held.tab_width, held.tab_height),
            ));
        }
    }

    #[test]
    fn places_the_boards() {
        for case in cases("initial-view") {
            case.assert_returns(&initial_view(
                &case.argument::<Vec<f64>>(0),
                case.argument(1),
                case.argument(2),
            ));
        }
        for case in cases("board-tops") {
            case.assert_returns(&board_tops(&case.argument::<Vec<f64>>(0)));
        }
        for case in cases("board-at-view-top") {
            let found = board_at_view_top(
                &case.argument(0),
                &case.argument::<Vec<f64>>(1),
                &case.argument::<Vec<f64>>(2),
            );
            // The original answers -1 for no board.
            case.assert_returns(&found.map_or(-1, |index| i64::try_from(index).unwrap()));
        }
        for case in cases("y-held-on-board") {
            case.assert_returns(&y_held_on_board(
                case.argument(0),
                case.argument(1),
                case.argument(2),
                case.argument(3),
            ));
        }
        for case in cases("view-between") {
            case.assert_returns(&view_between(
                &case.argument(0),
                &case.argument(1),
                case.argument(2),
            ));
        }
        for case in cases("starting-board-height") {
            case.assert_returns(&starting_board_height(case.argument(0)));
        }
    }

    #[test]
    fn takes_a_boards_height() {
        for case in cases("accept-board-height") {
            let reported = loose(case.raw_argument(1).unwrap()).as_number();
            case.assert_returns(&accept_board_height(
                &case.argument(0),
                reported,
                case.argument(2),
            ));
        }
    }
}
