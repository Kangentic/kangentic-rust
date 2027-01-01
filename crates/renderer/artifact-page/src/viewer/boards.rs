//! The boards on the canvas: their elements, their layout, and how a new version takes over from the last.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_shared_content::artifacts::canvas_manifest::{
    CanvasBoard, CanvasBoardFidelity, MIN_BOARD_WIDTH, PAGE_ENTRY_FILE,
};
use kangentic_shared_content::artifacts::viewer_protocol::ViewerEvent;
use kangentic_shared_domain::js::encode_uri_component;

use super::requests::Labels;
use super::tip::TipText;
use super::{
    ButtonEvent, Message, NextPicture, PRESSED_KEY, Page, Timer, Verdict, Viewer, px, written,
};
use crate::js;
use crate::loose::Loose;
use crate::view_math::{
    BOARD_GAP, BOARD_HEADER_HEIGHT, BoardSizing, BoardTabSide, CANVAS_PADDING, HEADER_PART_GAP,
    HEADER_TOP_ROOM, HeaderParts, HeaderStep, Origin, Size, accept_board_height, board_tab_side,
    column_width, header_scale, header_step, held_header, held_side_tab, least_beside_title,
    starting_board_height,
};

const MAX_PAGE_BOARD_WIDTH: f64 = 1920.0;
const FALLBACK_PAGE_BOARD_WIDTH: f64 = 1280.0;
/// The version before leaves by now, whatever its successor's pages do.
const LEAVING_MAX_MS: f64 = 1500.0;
/// How long loaded pages get to say they have painted.
const LEAVING_PAINT_MAX_MS: f64 = 300.0;
const BOARDS_SETTLE_MS: f64 = 120.0;
/// Boards that are not drawn yet. At zero the browser would not paint them at all.
const HIDDEN_BOARDS_OPACITY: &str = "0.004";

/// A page in a frame on the canvas.
#[derive(Debug)]
pub(super) struct BoardFrame<Node> {
    pub element: Node,
    pub frame: Node,
    pub frame_box: Node,
    pub width: f64,
    pub sizing: Cell<BoardSizing>,
    /// The frame has loaded.
    pub loaded: Cell<bool>,
    /// Its page has said its height.
    pub heard: Cell<bool>,
    /// Its page has said that it painted.
    pub painted: Cell<bool>,
}

/// What a title row's own style holds, so it is written only when it changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct HeaderStyle {
    translate: String,
    width: String,
    padding_right: String,
}

/// What a header's parts measure, each with its words and without. `None` until they were laid out.
#[derive(Debug, Clone, Copy, Default)]
struct ChromeSizes {
    /// The title and its chips. It says nothing of the tab.
    row: Option<HeaderParts>,
    /// The tab's width in the header.
    top: Option<TabWidths>,
    /// The tab beside the board.
    side: Option<Size>,
}

#[derive(Debug, Clone, Copy)]
struct TabWidths {
    words: f64,
    icons: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SideTabStyle {
    translate: String,
    hidden: bool,
}

#[derive(Debug)]
pub(super) struct MountedBoard<Node> {
    pub board: CanvasBoard,
    pub page: BoardFrame<Node>,
    pub marks: Node,
    /// The buttons of its tab.
    pub fit: Node,
    copy: Node,
    play: Node,
    title: Option<Node>,
    /// The chip for Open or Resolved.
    status: Option<Node>,
    /// The chip for a wireframe.
    fidelity: Option<Node>,
    sizes: Cell<ChromeSizes>,
    /// What gave way in the header, as last written on it.
    step: Cell<HeaderStep>,
    header: Node,
    header_style: RefCell<HeaderStyle>,
    actions: Node,
    side_tab: Node,
    tab_side: Cell<BoardTabSide>,
    side_tab_style: RefCell<SideTabStyle>,
    pub origin: Cell<Origin>,
    /// Where its element was last put. A board kept from the version before stays there until the new one is drawn.
    pub drawn_at: Cell<Origin>,
    /// Someone played it, so a new version loads it again.
    pub played: Cell<bool>,
}

impl<Node> MountedBoard<Node> {
    /// The top left corner of its page on the canvas.
    pub fn page_origin(&self) -> Origin {
        let Origin { left, top } = self.origin.get();
        Origin {
            left,
            top: top + BOARD_HEADER_HEIGHT,
        }
    }

    /// Its page on the canvas, as wide and high as it is drawn.
    pub fn size(&self) -> Size {
        Size::new(self.page.width, self.page.sizing.get().height)
    }

    /// The width of the tab beside it, or 0 before that was measured.
    pub fn side_tab_width(&self) -> f64 {
        self.sizes.get().side.map_or(0.0, |side| side.width)
    }

    pub fn is_ready(&self) -> bool {
        self.page.loaded.get() && self.page.heard.get()
    }
}

/// A version whose boards are or were on screen.
#[derive(Debug)]
pub(super) struct ShownVersion<Node> {
    pub boards: Vec<Rc<MountedBoard<Node>>>,
    pub on_canvas: bool,
    pub labels: Labels,
    pub digest: Option<u32>,
}

/// How far the boards of the shown version are.
#[derive(Debug)]
pub(super) struct Drawing<Node> {
    generation: u32,
    /// The frames that have not loaded.
    loading: Vec<Node>,
    /// Every frame has loaded, and they are waited on to paint.
    painting: bool,
}

impl<Node> Default for Drawing<Node> {
    fn default() -> Self {
        Self {
            generation: 0,
            loading: Vec::new(),
            painting: false,
        }
    }
}

impl<P: Page> Viewer<P> {
    fn element(&self, tag: &str, class: &str) -> P::Node {
        let node = self.page.create(tag);
        self.page.set_attribute(&node, "class", class);
        node
    }

    fn append_all(&self, parent: &P::Node, children: &[&P::Node]) {
        for child in children {
            self.page.append(parent, child);
        }
    }

    fn title(&self, text: &str) -> P::Node {
        let title = self.element("h2", "board-title");
        self.page.append_text(&title, text);
        title
    }

    pub(super) fn svg(&self, tag: &str, attributes: &[(&str, &str)]) -> P::Node {
        let node = self.page.create_svg(tag);
        for (name, value) in attributes {
            self.page.set_attribute(&node, name, value);
        }
        node
    }

    fn icon(&self, size: &str, paths: &[&str]) -> P::Node {
        let svg = self.svg("svg", &[("viewBox", size), ("aria-hidden", "true")]);
        for path in paths {
            self.page.append(&svg, &self.svg("path", &[("d", path)]));
        }
        svg
    }

    fn stroke_icon(&self, paths: &[&str]) -> P::Node {
        let svg = self.icon("0 0 24 24", paths);
        self.page
            .set_attribute(&svg, "class", "board-action-stroke");
        svg
    }

    fn copy_icon(&self) -> P::Node {
        let svg = self.stroke_icon(&["M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"]);
        let front = [
            ("x", "8"),
            ("y", "8"),
            ("width", "14"),
            ("height", "14"),
            ("rx", "2"),
        ];
        self.page.append(&svg, &self.svg("rect", &front));
        svg
    }

    /// The chip of a board with options: whether one of them is picked.
    fn board_status(&self, board: &CanvasBoard) -> Option<P::Node> {
        board
            .options
            .as_ref()
            .filter(|options| !options.is_empty())?;
        let status = self.element("span", "board-status");
        let (state, label) = if board.picked_option().is_some() {
            self.page
                .append(&status, &self.icon("0 0 24 24", &["M20 6 9 17l-5-5"]));
            ("resolved", &self.labels.resolved)
        } else {
            ("open", &self.labels.open)
        };
        self.page.set_attribute(&status, "data-state", state);
        self.page.append(&status, &self.word(label));
        Some(status)
    }

    /// A word that a narrow header hides. A screen reader still reads it.
    fn word(&self, text: &str) -> P::Node {
        let word = self.element("span", "board-word");
        self.page.append_text(&word, text);
        word
    }

    /// One button of a board's tab: its icon and its word.
    fn tab_button(&self, class: &str, icon: &P::Node, label: &str) -> P::Node {
        let button = self.element("button", class);
        self.page.set_attribute(&button, "type", "button");
        self.page.watch_button(&button);
        let word = self.word(label);
        // Drawn bold and unseen under the word, so a lit button is as wide as one that is not.
        self.page.set_attribute(&word, "data-word", label);
        self.append_all(&button, &[icon, &word]);
        button
    }

    /// Play is lit on the live board.
    fn render_play(&self, play: &P::Node, live: bool) {
        let tip = if live {
            &self.labels.leave_tip
        } else {
            &self.labels.play_tip
        };
        self.page
            .set_attribute(play, "aria-pressed", &live.to_string());
        self.page.set_attribute(play, "aria-description", tip);
    }

    /// Fit is lit while the view is fitted to its board.
    pub(super) fn render_fit(&self, fit: &P::Node, file: &str) {
        let is_lit = self.lit_fit.as_deref() == Some(file);
        self.page
            .set_attribute(fit, "aria-pressed", &is_lit.to_string());
    }

    /// The page of an artifact that is no canvas, as the one board of one.
    pub(super) fn page_board(&self) -> CanvasBoard {
        let room = self.viewport().width - 2.0 * CANVAS_PADDING;
        let width = if room > 0.0 {
            js::min(
                MAX_PAGE_BOARD_WIDTH,
                js::max(f64::from(MIN_BOARD_WIDTH), room),
            )
        } else {
            FALLBACK_PAGE_BOARD_WIDTH
        };
        CanvasBoard {
            file: PAGE_ENTRY_FILE.to_owned(),
            title: String::new(),
            width: width.into(),
            options: None,
            fidelity: None,
        }
    }

    /// A sandboxed frame, its box, and the element that covers it so the canvas gets the pointer.
    fn board_frame(
        &self,
        element: P::Node,
        width: f64,
        title: &str,
        url: &str,
        shield: &str,
    ) -> BoardFrame<P::Node> {
        self.page.set_style(&element, "width", &px(width));
        let frame = self.page.create("iframe");
        for (name, value) in [
            ("sandbox", "allow-scripts"),
            ("referrerpolicy", "no-referrer"),
            ("scrolling", "no"),
            ("title", title),
            ("width", &written(width)),
        ] {
            self.page.set_attribute(&frame, name, value);
        }
        self.page.set_style(&frame, "width", &px(width));
        self.page
            .set_style(&frame, "height", &px(starting_board_height(width)));
        self.page.watch_frame(&frame);
        self.page.set_attribute(&frame, "src", url);
        let frame_box = self.element("div", "board-frame");
        self.append_all(&frame_box, &[&frame, &self.element("div", shield)]);
        BoardFrame {
            element,
            frame,
            frame_box,
            width,
            sizing: Cell::new(BoardSizing::starting(width)),
            loaded: Cell::new(false),
            heard: Cell::new(false),
            painted: Cell::new(false),
        }
    }

    /// The Original, faded, to the right of the boards.
    pub(super) fn mount_beside(&self, folder_url: &str) -> Rc<BoardFrame<P::Node>> {
        let width = self.page_board().width.get();
        let element = self.element("section", "board board-beside");
        let header = self.element("div", "board-header");
        self.page
            .append(&header, &self.title(&self.labels.original));
        let url = format!("{folder_url}{PAGE_ENTRY_FILE}");
        let page = self.board_frame(
            element,
            width,
            &self.labels.original,
            &url,
            "board-beside-shield",
        );
        self.append_all(&page.element, &[&header, &page.frame_box]);
        self.page.append(&self.layer, &page.element);
        Rc::new(page)
    }

    pub(super) fn mount_board(
        &self,
        board: CanvasBoard,
        folder_url: &str,
        on_canvas: bool,
    ) -> Rc<MountedBoard<P::Node>> {
        let element = self.element("section", "board");
        let header = self.element("div", "board-header");
        // A page is no decision, so it has no title.
        let title = on_canvas.then(|| self.title(&board.title));
        let status = self.board_status(&board).filter(|_| on_canvas);
        let is_wireframe = on_canvas && board.fidelity == Some(CanvasBoardFidelity::Wireframe);
        let fidelity = is_wireframe.then(|| {
            let fidelity = self.element("span", "board-fidelity");
            self.page.append_text(&fidelity, &self.labels.wireframe);
            fidelity
        });
        for part in [&title, &status, &fidelity].into_iter().flatten() {
            self.page.append(&header, part);
        }
        let labels = &self.labels;
        // Lucide's Maximize2.
        let fit_icon = self.stroke_icon(&["M15 3h6v6", "m21 3-7 7", "m3 21 7-7", "M9 21H3v-6"]);
        let fit = self.tab_button("board-action board-fit", &fit_icon, &labels.fit);
        self.page
            .set_attribute(&fit, "aria-description", &labels.fit_tip);
        let copy = self.tab_button("board-action board-copy", &self.copy_icon(), &labels.copy);
        let play_icon = self.icon("0 0 12 12", &["M3 1.5v9l7.5-4.5z"]);
        let play = self.tab_button("board-action board-play", &play_icon, &labels.play);
        let actions = self.element("div", "board-actions");
        self.append_all(&actions, &[&fit, &copy, &play]);
        self.page.append(&header, &actions);
        let parts: Vec<String> = board.file.split('/').map(encode_uri_component).collect();
        let url = format!("{folder_url}{}", parts.join("/"));
        let page = self.board_frame(
            element,
            board.width.get(),
            &board.title,
            &url,
            "board-shield",
        );
        let marks = self.element("div", "board-marks");
        let side_tab = self.element("div", "board-side-tab");
        self.page.set_attribute(&side_tab, "data-hidden", "true");
        self.page.set_attribute(&page.element, "data-live", "false");
        self.page.set_attribute(&page.element, "data-tab", "top");
        self.append_all(
            &page.element,
            &[&header, &page.frame_box, &side_tab, &marks],
        );
        self.page.append(&self.layer, &page.element);
        self.render_play(&play, false);
        self.render_fit(&fit, &board.file);
        Rc::new(MountedBoard {
            board,
            page,
            marks,
            fit,
            copy,
            play,
            title,
            status,
            fidelity,
            sizes: Cell::default(),
            step: Cell::default(),
            header,
            header_style: RefCell::default(),
            actions,
            side_tab,
            tab_side: Cell::new(BoardTabSide::Top),
            side_tab_style: RefCell::new(SideTabStyle {
                translate: String::new(),
                hidden: true,
            }),
            origin: Cell::default(),
            drawn_at: Cell::default(),
            played: Cell::new(false),
        })
    }

    /// Whether this board of the new version is one of the last version's, still drawn where that put it.
    pub(super) fn shows_version_before(&self, entry: &MountedBoard<P::Node>) -> bool {
        self.leaving.contains(&entry.page.element)
    }

    /// Puts each tab on its side and measures what was not yet. Anything that reads a tab's size, or makes room for
    /// one, comes after it. A button that loses the focus to the move gets it back in [`Viewer::hold_headers_in_view`].
    fn place_tabs(&mut self) {
        for entry in &self.mounted {
            let side = board_tab_side(entry.page.width, entry.page.sizing.get().height);
            if side == entry.tab_side.replace(side) {
                continue;
            }
            let focused = self.page.focused();
            if let Some(node) = focused.filter(|node| self.page.contains(&entry.actions, node)) {
                self.moved_focus = Some(node);
            }
            let place = match side {
                BoardTabSide::Side => &entry.side_tab,
                BoardTabSide::Top => &entry.header,
            };
            self.page.append(place, &entry.actions);
            self.page
                .set_attribute(&entry.page.element, "data-tab", side.as_str());
        }
        self.measure_chrome();
    }

    /// Measures the headers and tabs that were not yet, all in two layouts: with their words, and without.
    fn measure_chrome(&self) {
        let is_due = |entry: &&Rc<MountedBoard<P::Node>>| {
            let sizes = entry.sizes.get();
            let has_tab = match entry.tab_side.get() {
                BoardTabSide::Side => sizes.side.is_some(),
                BoardTabSide::Top => sizes.top.is_some(),
            };
            (sizes.row.is_none() || !has_tab) && !self.shows_version_before(entry)
        };
        let due: Vec<_> = self.mounted.iter().filter(is_due).collect();
        if due.is_empty() {
            return;
        }
        let width_of = |part: &Option<P::Node>| {
            let size = part.as_ref().map(|part| self.page.offset_size(part));
            size.map_or(0.0, |size| size.width)
        };
        for entry in &due {
            self.page
                .set_attribute(&entry.page.element, "data-measure", "");
            self.apply_step(entry, HeaderStep::default());
        }
        let with_words: Vec<(HeaderParts, Size)> = due
            .iter()
            .map(|entry| {
                let title = width_of(&entry.title);
                let parts = HeaderParts {
                    // One more than it says, because a width comes back rounded and a title cut by less than a
                    // pixel ends in dots.
                    title: if entry.title.is_some() {
                        title + 1.0
                    } else {
                        title
                    },
                    chip: width_of(&entry.status),
                    fidelity: width_of(&entry.fidelity),
                    ..HeaderParts::default()
                };
                (parts, self.page.offset_size(&entry.actions))
            })
            .collect();
        let without_words = HeaderStep {
            icons: true,
            chip_mark: true,
        };
        for entry in &due {
            self.apply_step(entry, without_words);
        }
        let marks_alone: Vec<(f64, f64)> = due
            .iter()
            .map(|entry| {
                let tab = self.page.offset_size(&entry.actions);
                (width_of(&entry.status), tab.width)
            })
            .collect();
        for ((entry, (parts, tab)), (chip_mark, icons)) in
            due.into_iter().zip(with_words).zip(marks_alone)
        {
            self.page
                .remove_attribute(&entry.page.element, "data-measure");
            self.apply_step(entry, HeaderStep::default());
            // A page that is not laid out has no sizes. The next layout measures again.
            if tab.width == 0.0 {
                continue;
            }
            let mut sizes = entry.sizes.get();
            sizes.row = Some(HeaderParts { chip_mark, ..parts });
            match entry.tab_side.get() {
                BoardTabSide::Side => sizes.side = Some(tab),
                BoardTabSide::Top => {
                    sizes.top = Some(TabWidths {
                        words: tab.width,
                        icons,
                    });
                }
            }
            entry.sizes.set(sizes);
        }
    }

    /// Writes what gives way in a header.
    fn apply_step(&self, entry: &MountedBoard<P::Node>, step: HeaderStep) {
        let was = entry.step.replace(step);
        let toggle = |node: &P::Node, name: &str, on: bool| {
            if on {
                self.page.set_attribute(node, name, "");
            } else {
                self.page.remove_attribute(node, name);
            }
        };
        if was.icons != step.icons {
            toggle(&entry.actions, "data-icons", step.icons);
        }
        if let Some(status) = entry
            .status
            .as_ref()
            .filter(|_| was.chip_mark != step.chip_mark)
        {
            toggle(status, "data-icon-only", step.chip_mark);
        }
    }

    /// Puts each tab on its side, and holds titles and tabs inside the view.
    pub(super) fn hold_headers_in_view(&mut self) {
        self.place_tabs();
        let viewport = self.viewport();
        for entry in &self.mounted {
            if !self.shows_version_before(entry) {
                self.hold_header(entry, viewport.width);
            }
        }
        if let Some(node) = self.moved_focus.take() {
            self.page.focus(&node);
            if self.page.focused().as_ref() != Some(&node) {
                self.page.focus(&self.canvas);
            }
        }
    }

    fn hold_header(&self, entry: &MountedBoard<P::Node>, viewport_width: f64) {
        let on_side = entry.tab_side.get() == BoardTabSide::Side;
        let origin = entry.page_origin();
        let sizes = entry.sizes.get();
        let tab = sizes.top.filter(|_| !on_side);
        let parts = HeaderParts {
            tab_words: tab.map_or(0.0, |tab| tab.words),
            tab_icons: tab.map_or(0.0, |tab| tab.icons),
            ..sizes.row.unwrap_or_default()
        };
        let held = held_header(
            &self.view,
            viewport_width,
            origin,
            entry.page.width,
            least_beside_title(&parts),
        );
        let whole_width = || entry.page.width / header_scale(self.view.zoom.get());
        let step = header_step(held.header_width.unwrap_or_else(whole_width), &parts);
        self.apply_step(entry, step);
        let tab_width = if step.icons {
            parts.tab_icons
        } else {
            parts.tab_words
        };
        let header = HeaderStyle {
            translate: if held.shift_x > 0.0 {
                format!("{} 0px", px(held.shift_x))
            } else {
                String::new()
            },
            width: held.header_width.map(px).unwrap_or_default(),
            // The tab hangs over the header's right end, so the title stops short of it.
            padding_right: if tab_width > 0.0 {
                px(tab_width + HEADER_PART_GAP)
            } else {
                String::new()
            },
        };
        let was = entry.header_style.replace(header.clone());
        if was.translate != header.translate {
            self.page
                .set_style(&entry.header, "translate", &header.translate);
        }
        if was.width != header.width {
            self.page.set_style(&entry.header, "width", &header.width);
        }
        if was.padding_right != header.padding_right {
            self.page
                .set_style(&entry.header, "padding-right", &header.padding_right);
        }

        let band_top = self.insets.top.get() + HEADER_TOP_ROOM;
        let held = sizes.side.filter(|_| on_side).map(|tab| {
            held_side_tab(
                &self.view,
                viewport_width,
                band_top,
                origin,
                entry.size(),
                tab,
            )
        });
        let shift = held.map_or(0.0, |held| held.shift_y);
        let side = SideTabStyle {
            translate: if shift > 0.0 {
                format!("0px {}", px(shift))
            } else {
                String::new()
            },
            hidden: !held.is_some_and(|held| held.shown),
        };
        let was = entry.side_tab_style.replace(side.clone());
        if was.translate != side.translate {
            self.page
                .set_style(&entry.side_tab, "translate", &side.translate);
        }
        if was.hidden != side.hidden {
            self.page
                .set_attribute(&entry.side_tab, "data-hidden", &side.hidden.to_string());
            let holds_focus = |node: P::Node| self.page.contains(&entry.side_tab, &node);
            if side.hidden && self.page.focused().is_some_and(holds_focus) {
                self.page.focus(&self.canvas);
            }
        }
    }

    pub(super) fn lay_out_boards(&mut self) {
        let tops = self.tops();
        let widths: Vec<f64> = self.mounted.iter().map(|entry| entry.page.width).collect();
        let width = column_width(&widths);
        let mut content = Size::new(width + CANVAS_PADDING * 2.0, 0.0);
        for (entry, top) in self.mounted.iter().zip(tops) {
            let origin = Origin {
                left: CANVAS_PADDING,
                top,
            };
            entry.origin.set(origin);
            if !self.shows_version_before(entry) {
                entry.drawn_at.set(origin);
                self.page.set_style(&entry.page.element, "top", &px(top));
                self.page
                    .set_style(&entry.page.element, "left", &px(CANVAS_PADDING));
            }
            let height = entry.page.sizing.get().height;
            self.page
                .set_style(&entry.page.frame, "height", &px(height));
            content.height = top + BOARD_HEADER_HEIGHT + height;
        }
        if let Some(beside) = &self.beside {
            let height = beside.sizing.get().height;
            self.page
                .set_style(&beside.element, "top", &px(CANVAS_PADDING));
            let left = CANVAS_PADDING + width + BOARD_GAP;
            self.page.set_style(&beside.element, "left", &px(left));
            self.page.set_style(&beside.frame, "height", &px(height));
            content.width += BOARD_GAP + beside.width;
            content.height = js::max(
                content.height,
                CANVAS_PADDING + BOARD_HEADER_HEIGHT + height,
            );
        }
        content.height += CANVAS_PADDING;
        if !self.leaving.is_empty() {
            content.height = js::max(content.height, self.leaving_size.height);
        }
        self.content = content;
        self.page
            .set_style(&self.layer, "width", &px(content.width));
        self.page
            .set_style(&self.layer, "height", &px(content.height));
        // Before the view is held, because a fit leaves room for a tab beside its board.
        self.place_tabs();
        if self.leaving.is_empty() {
            self.reclamp_view();
        }
        self.hold_headers_in_view();
        self.render_all_marks();
    }

    /// Gives one board the pointer and the keys, or none.
    pub(super) fn set_live(&mut self, board: Option<usize>) {
        let board = board.filter(|index| *index < self.mounted.len());
        if board == self.live_board {
            return;
        }
        self.live_board = board;
        self.forget_live_presses();
        // Play's tip says what a press does, and that just changed.
        self.hide_tip();
        for (index, entry) in self.mounted.iter().enumerate() {
            let live = board == Some(index);
            if live {
                entry.played.set(true);
            }
            self.page
                .set_attribute(&entry.page.element, "data-live", &live.to_string());
            self.render_play(&entry.play, live);
        }
        if board.is_none() {
            self.page.focus(&self.canvas);
        }
        self.emit(ViewerEvent::Live {
            board: board.map(number_of_index),
        });
    }

    pub fn on_button(&mut self, button: &P::Node, event: ButtonEvent) -> Verdict {
        if event != ButtonEvent::Click {
            return self.on_tip_event(button, event);
        }
        let holds = |entry: &Rc<MountedBoard<P::Node>>| self.page.contains(&entry.actions, button);
        if let Some(index) = self.mounted.iter().position(holds) {
            let entry = Rc::clone(&self.mounted[index]);
            if entry.play == *button {
                self.set_live((self.live_board != Some(index)).then_some(index));
            } else if entry.copy == *button {
                self.emit(ViewerEvent::CopyBoard {
                    board: number_of_index(index),
                });
            } else {
                self.toggle_board_fit(&entry.board.file);
            }
        }
        Verdict {
            prevent: false,
            stop: true,
        }
    }

    /// What the tip of a tab's button says, or `None` for none now.
    pub(super) fn tip_of(&self, button: &P::Node) -> Option<TipText> {
        let leaving = self.leaving_version.iter();
        let mut boards = self
            .mounted
            .iter()
            .chain(leaving.flat_map(|version| &version.boards));
        let entry = boards.find(|entry| self.page.contains(&entry.actions, button))?;
        let says = |text: &String| TipText {
            text: text.clone(),
            key: None,
        };
        if entry.fit == *button {
            return Some(says(&self.labels.fit_tip));
        }
        if entry.copy == *button {
            // Its word says it all, so it has a tip only once the word is gone.
            let has_no_word = entry.step.get().icons;
            return has_no_word.then(|| says(&self.labels.copy));
        }
        let live = self.live_board.and_then(|index| self.mounted.get(index));
        if !live.is_some_and(|live| Rc::ptr_eq(live, entry)) {
            return Some(says(&self.labels.play_tip));
        }
        Some(TipText {
            key: self.escape_leaves_live().then_some("Esc"),
            ..says(&self.labels.leave_tip)
        })
    }

    // One version after another.

    /// Every frame of the shown version.
    pub(super) fn frames(&self) -> impl Iterator<Item = &BoardFrame<P::Node>> {
        let boards = self.mounted.iter().map(|entry| &entry.page);
        boards.chain(self.beside.as_deref())
    }

    pub(super) fn drop_leaving(&mut self) {
        for element in std::mem::take(&mut self.leaving) {
            if self
                .mounted
                .iter()
                .any(|entry| entry.page.element == element)
            {
                self.page.remove_attribute(&element, "data-leaving");
            } else {
                self.page.remove(&element);
            }
        }
        self.leaving_version = None;
        self.put_boards_in_order();
    }

    /// Orders the elements as the boards are, for a screen reader and Tab. Moving a frame any other way
    /// would load it again.
    fn put_boards_in_order(&self) {
        if !self.page.can_move() {
            return;
        }
        let elements: Vec<&P::Node> = self
            .mounted
            .iter()
            .map(|entry| &entry.page.element)
            .collect();
        let mut present = self.page.children(&self.layer);
        let is_run = |run: &[P::Node]| run.iter().eq(elements.iter().copied());
        if elements.is_empty() || present.windows(elements.len()).any(is_run) {
            return;
        }
        for (index, element) in elements.into_iter().enumerate() {
            if present.get(index) == Some(element) {
                continue;
            }
            self.page
                .move_before(&self.layer, element, present.get(index));
            present.retain(|node| node != element);
            present.insert(index.min(present.len()), element.clone());
        }
    }

    /// Leaves the boards on screen where they are while the next version loads.
    pub(super) fn keep_shown_boards(&mut self) {
        self.mount_generation += 1;
        self.page.stop_timer(Timer::Leaving);
        if !self.leaving.is_empty() {
            return;
        }
        self.leaving = self.frames().map(|page| page.element.clone()).collect();
        self.leaving_size = self.content;
        self.leaving_version.clone_from(&self.mounted_version);
        for element in &self.leaving {
            self.page.set_attribute(element, "data-leaving", "");
        }
    }

    fn set_state(&self, state: &str) {
        self.page
            .set_attribute(&self.root, "data-viewer-state", state);
    }

    fn mark_laid_out(&self) {
        if self.frames_loaded && self.frames().all(|page| page.heard.get()) {
            self.set_state("laid-out");
        }
    }

    pub(super) fn start_drawing(&mut self) {
        self.set_state("loading");
        self.frames_loaded = false;
    }

    /// Waits for the new frames to load and paint, then takes the last version away.
    pub(super) fn drop_leaving_once_drawn(&mut self) {
        let fresh = self
            .mounted
            .iter()
            .filter(|entry| !self.shows_version_before(entry));
        let fresh = fresh.map(|entry| &entry.page).chain(self.beside.as_deref());
        self.drawing = Drawing {
            generation: self.mount_generation,
            loading: fresh.map(|page| page.frame.clone()).collect(),
            painting: false,
        };
        if self.drawing.loading.is_empty() {
            self.once_all_loaded();
        } else {
            self.page.start_timer(Timer::Leaving, LEAVING_MAX_MS);
        }
    }

    fn once_all_loaded(&mut self) {
        self.page.start_timer(Timer::Leaving, LEAVING_PAINT_MAX_MS);
        self.drawing.painting = true;
        self.settle_once_painted();
    }

    fn settle_once_painted(&mut self) {
        if !self.drawing.painting || self.drawing.generation != self.mount_generation {
            return;
        }
        if self
            .frames()
            .all(|page| page.painted.get() || !self.is_frame_in_view(&page.frame))
        {
            self.drawing.painting = false;
            self.page.start_timer(Timer::Leaving, BOARDS_SETTLE_MS);
        }
    }

    fn is_frame_in_view(&self, frame: &P::Node) -> bool {
        let shown = self.page.bounds(frame);
        let window = self.page.window_size();
        shown.width > 0.0
            && shown.height > 0.0
            && shown.right() > 0.0
            && shown.bottom() > 0.0
            && shown.left < window.width
            && shown.top < window.height
    }

    /// The new boards are drawn, or have had their time.
    pub(super) fn boards_drawn(&mut self) {
        self.drawing.painting = false;
        if self.picture_generation < self.mount_generation {
            self.show_picture(&Loose::Null);
        }
        if !self.leaving.is_empty() {
            self.drop_leaving();
            self.lay_out_boards();
            self.announce_view();
        }
        self.opening = false;
        self.opens = false;
        self.reveal_boards();
        if self.drawing.loading.is_empty() {
            self.frames_loaded = true;
            self.mark_laid_out();
        } else {
            self.set_state("timed-out");
        }
    }

    pub fn on_frame_loaded(&mut self, frame: &P::Node) {
        let leaving = self
            .leaving_version
            .iter()
            .flat_map(|version| &version.boards);
        for page in self.frames().chain(leaving.map(|entry| &entry.page)) {
            if page.frame == *frame {
                page.loaded.set(true);
            }
        }
        let was_loading = self.drawing.loading.len();
        self.drawing.loading.retain(|loading| loading != frame);
        let is_last = was_loading > 0 && self.drawing.loading.is_empty();
        if is_last && self.drawing.generation == self.mount_generation {
            self.once_all_loaded();
        }
        self.on_still_loaded(frame);
    }

    pub(super) fn hide_boards_until_drawn(&mut self) {
        self.waiting = true;
        self.page
            .set_style(&self.layer, "opacity", HIDDEN_BOARDS_OPACITY);
    }

    fn reveal_boards(&mut self) {
        if !self.waiting {
            return;
        }
        self.waiting = false;
        self.page.set_style(&self.layer, "opacity", "");
        self.emit_view();
        self.send_rested_view();
    }

    /// Shows a saved picture over the first board until the next version is drawn. Any value but a PNG or
    /// a JPEG in a `data:` address takes it away.
    pub(super) fn show_picture(&mut self, value: &Loose) {
        self.picture_request += 1;
        self.next_picture = None;
        let is_picture = |url: &&str| {
            ["png", "jpeg"].iter().any(|kind| {
                url.strip_prefix("data:image/")
                    .and_then(|rest| rest.strip_prefix(kind))
                    .is_some_and(|rest| rest.starts_with(";base64,"))
            })
        };
        let url = value.as_text().filter(is_picture);
        let (Some(url), Some(entry)) = (url, self.mounted.first().cloned()) else {
            if let Some(picture) = self.picture.take() {
                self.page.remove(&picture);
            }
            return;
        };
        self.picture_generation = self.mount_generation;
        let image = self.page.create("img");
        self.page.set_attribute(&image, "src", url);
        self.page.decode(&image, self.picture_request);
        self.next_picture = Some(NextPicture { image, entry });
    }

    /// The picture with this number is decoded.
    pub fn on_picture(&mut self, request: u32) {
        if request != self.picture_request {
            return;
        }
        let Some(NextPicture { image, entry }) = self.next_picture.take() else {
            return;
        };
        let picture = match self.picture.take() {
            Some(picture) => picture,
            None => self.element("div", "board-picture"),
        };
        let Origin { left, top } = entry.page_origin();
        // Inside the frame's border.
        self.page.set_style(&picture, "left", &px(left + 1.0));
        self.page.set_style(&picture, "top", &px(top + 1.0));
        self.page
            .set_style(&picture, "width", &px(entry.page.width - 2.0));
        self.page
            .set_style(&picture, "height", &px(entry.page.sizing.get().height));
        self.page.set_style(&image, "width", &px(entry.page.width));
        self.page.clear(&picture);
        self.page.append(&picture, &image);
        self.page.append(&self.layer, &picture);
        self.picture = Some(picture);
    }

    /// Takes down what is shown, but for the boards that leave later.
    pub(super) fn clear_artifact(&mut self) {
        self.stop_glide();
        self.hide_tip();
        self.forget_live_presses();
        for child in self.page.children(&self.layer) {
            if self.picture.as_ref() != Some(&child) && !self.leaving.contains(&child) {
                self.page.remove(&child);
            }
        }
        self.mounted.clear();
        self.mounted_version = None;
        self.beside = None;
        self.live_board = None;
        self.content = Size::default();
        self.end_restore();
        self.before_marks = None;
        self.marks.clear();
        self.mark_gesture = None;
        self.cancel_view_click();
        self.page_showing = false;
        self.page.set_attribute(&self.document, "hidden", "");
        self.page.remove_attribute(&self.document, "src");
        self.page.remove_attribute(&self.canvas, "hidden");
    }

    // What the boards' pages say.

    fn color_frame_box(&self, frame_box: &P::Node, color: &Loose) {
        let color = match color {
            Loose::Null => "",
            _ => match self.color(color) {
                Some(color) => color,
                None => return,
            },
        };
        let is_first = || {
            self.mounted
                .first()
                .is_some_and(|entry| entry.page.frame_box == *frame_box)
        };
        if self.still.on && is_first() {
            self.page.set_style(&self.canvas, "background-color", color);
        }
        self.page.set_style(frame_box, "background-color", color);
    }

    /// The board of the version before that a window belongs to, unless the new one kept it.
    fn leaving_board(&self, source: &P::Window) -> Option<Rc<MountedBoard<P::Node>>> {
        let version = self.leaving_version.as_ref()?;
        let leaves = |entry: &&Rc<MountedBoard<P::Node>>| {
            self.page.is_window_of(source, &entry.page.frame)
                && !self.mounted.iter().any(|kept| Rc::ptr_eq(kept, entry))
        };
        version.boards.iter().find(leaves).cloned()
    }

    /// Runs `then` on the frame a window belongs to, and says whether there is one.
    fn with_page_of(&self, source: &P::Window, then: impl FnOnce(&BoardFrame<P::Node>)) -> bool {
        let leaving = self.leaving_board(source);
        let shown = self
            .frames()
            .find(|page| self.page.is_window_of(source, &page.frame));
        let page = shown.or(leaving.as_ref().map(|entry| &entry.page));
        page.map(then).is_some()
    }

    pub fn on_message(&mut self, message: &Message<P::Window>) {
        let Message { source, data } = message;
        if !data.is_record() {
            return;
        }
        if data.get("kngBoardPainted").is_true() {
            if self.with_page_of(source, |page| page.painted.set(true)) {
                self.settle_once_painted();
            }
            return;
        }
        let color = data.get("kngBoardColor");
        if !color.is_missing()
            && self.with_page_of(source, |page| self.color_frame_box(&page.frame_box, color))
        {
            return;
        }
        let height = data.get("kngBoardHeight").as_number();
        let is_source = |page: &BoardFrame<P::Node>| self.page.is_window_of(source, &page.frame);
        if let Some(beside) = self.beside.clone().filter(|beside| is_source(beside)) {
            if self.hear_height(&beside, data) {
                self.lay_out_boards();
            }
            self.mark_laid_out();
            return;
        }
        if height.is_some()
            && let Some(leaving) = self.leaving_board(source)
        {
            self.hear_height(&leaving.page, data);
            return;
        }
        let Some(index) = self.mounted.iter().position(|entry| is_source(&entry.page)) else {
            return;
        };
        let entry = Rc::clone(&self.mounted[index]);
        let gesture = data.get("kngGesture");
        if gesture.is_record() {
            if self.live_board == Some(index) {
                self.on_board_gesture(&entry, gesture);
            }
            return;
        }
        let pressed = data.get(PRESSED_KEY);
        if pressed.is_record() {
            self.hear_live_press(&entry, pressed);
            return;
        }
        if self.hear_height(&entry.page, data) {
            self.lay_out_boards();
            self.announce_view();
        }
        if self.still.on && index == 0 {
            self.report_still(entry.page.heard.get());
        }
        self.mark_laid_out();
    }

    /// Whether the board takes another height.
    fn hear_height(&self, page: &BoardFrame<P::Node>, data: &Loose) -> bool {
        let height = data.get("kngBoardHeight").as_number();
        let own_change = data.get("kngOwnChange").is_true();
        let sizing = accept_board_height(&page.sizing.get(), height, own_change);
        if let Some(sizing) = sizing {
            page.sizing.set(sizing);
        }
        if height.is_some() {
            page.heard.set(true);
        }
        sizing.is_some()
    }
}

/// A place in a list as the view reads it.
#[expect(
    clippy::cast_precision_loss,
    reason = "a canvas holds at most 60 boards"
)]
pub(super) fn number_of_index(index: usize) -> kangentic_shared_types::Number {
    (index as f64).into()
}
