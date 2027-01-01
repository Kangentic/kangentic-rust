//! The lines that stay at the top while the block they start goes on. A port of `stickyScrollWidget.js` and of what
//! `stickyScrollController.js` does with the mouse and the keys.

use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use web_sys::{Element, FocusEvent, KeyboardEvent, MouseEvent};

use crate::page::diff::{BOTH, Side, State, act};
use crate::page::dom::font::FontStyle;
use crate::page::dom::listen::Order;
use crate::page::dom::node::Node;
use crate::page::dom::timer::Timer;
use crate::page::side::SideView;
use crate::page::{Error, window};
use crate::ranges::{Position, Range};
use crate::view::cursor::Selection;
use crate::view::draw::line::{Place, Places};
use crate::view::draw::sticky::{Block, StickyLines, blocks_by_indent, nested, sticky_lines};
use crate::view::pane::{DOWN_BAR, ROW_HEIGHT};
use crate::view::scroll::{Reveal, Room};
use crate::view::text::wrap::Side as BreakSide;

/// Until the blocks of a text are looked for, in milliseconds.
const BLOCKS_WAIT: i32 = 300;
/// Which of the lines an element belongs to.
const INDEX: &str = "data-sticky-line-index";

struct StickyRow {
    line: usize,
    content: Node,
    number: Node,
    inner: Node,
    html: Rc<str>,
    places: Places,
}

pub(in crate::page) struct Sticky {
    root: Node,
    numbers: Node,
    scrollable: Node,
    lines: Node,
    font: FontStyle,
    rows: Vec<StickyRow>,
    is_on: bool,
    blocks: Vec<Block>,
    finding: Option<Timer>,
    shown: StickyLines,
    /// Which of the lines is the last line of its block instead of the first, while shift is held.
    shows_end: Option<usize>,
    /// Which one the pointer is on.
    over: Option<usize>,
    /// How far down the text was, and which version of it was drawn.
    drawn: (i64, u64),
    /// What was drawn: the lines, how far the last one is moved up, and which one is a last line.
    drawn_lines: (StickyLines, Option<usize>),
    is_pressed: bool,
    /// Which one has the focus.
    focused: Option<usize>,
}

impl StickyRow {
    fn new(index: usize, font: &FontStyle) -> Result<Self, Error> {
        let mut content = Node::new("span", "")?;
        content.attribute(INDEX, &index.to_string())?;
        content.attribute("data-sticky-is-line", "")?;
        content.attribute("role", "listitem")?;
        content.attribute("tabindex", "0")?;
        let mut number = Node::new("span", "sticky-line-number")?;
        number.attribute(INDEX, &index.to_string())?;
        number.attribute("data-sticky-is-line-number", "")?;
        for node in [&mut content, &mut number] {
            font.apply(node);
            node.pixels("height", ROW_HEIGHT);
        }
        let inner = Node::new("span", "sticky-line-number-inner")?;
        number.add(&inner)?;
        Ok(Self {
            line: 0,
            content,
            number,
            inner,
            html: "".into(),
            places: Places::default(),
        })
    }

    fn remove(&self) {
        self.content.element.remove();
        self.number.element.remove();
    }
}

impl Sticky {
    pub(in crate::page) fn new(font: &FontStyle) -> Result<Self, Error> {
        let mut root = Node::new("div", "sticky-widget")?;
        root.attribute("widgetid", "editor.contrib.stickyScrollWidget")?;
        root.styles(&[
            ("position", "absolute"),
            ("display", "none"),
            ("top", "0px"),
            ("right", "50%"),
        ]);
        let numbers = Node::new("div", "sticky-widget-line-numbers")?;
        numbers.attribute("role", "none")?;
        let scrollable = Node::new("div", "sticky-widget-lines-scrollable")?;
        let lines = Node::new("div", "sticky-widget-lines")?;
        lines.attribute("role", "list")?;
        scrollable.add(&lines)?;
        root.add(&numbers)?;
        root.add(&scrollable)?;
        Ok(Self {
            root,
            numbers,
            scrollable,
            lines,
            font: font.clone(),
            rows: Vec::new(),
            is_on: false,
            blocks: Vec::new(),
            finding: None,
            shown: StickyLines::default(),
            shows_end: None,
            over: None,
            drawn: (0, 0),
            drawn_lines: Default::default(),
            is_pressed: false,
            focused: None,
        })
    }

    /// Forgets the blocks of a text that is gone.
    pub(in crate::page) fn forget(&mut self) {
        self.blocks.clear();
        self.finding = None;
        self.shows_end = None;
    }

    /// Which of the lines an element is in.
    fn index_of(&self, element: &Element) -> Option<usize> {
        let owner = element.closest(&format!("[{INDEX}]")).ok()??;
        let index: usize = owner.get_attribute(INDEX)?.parse().ok()?;
        (index < self.rows.len()).then_some(index)
    }

    /// The column a piece of a line starts at. Texts of the app before a line are counted along, as in the original.
    fn column_at(&self, index: usize, piece: &Element) -> usize {
        if piece.child_element_count() > 0 {
            return 1;
        }
        let mut part = 0;
        let mut before = piece.previous_sibling();
        while let Some(node) = before {
            part += 1;
            before = node.previous_sibling();
        }
        let length = piece
            .text_content()
            .map_or(0, |text| text.encode_utf16().count());
        self.rows[index]
            .places
            .offset_of(Place { part, character: 0 }, length)
            + 1
    }

    fn focus_row(&self) -> Result<(), Error> {
        if let Some(row) = self.focused.and_then(|index| self.rows.get(index)) {
            row.content.element.focus()?;
        }
        Ok(())
    }

    fn show_end(&mut self) -> bool {
        let is_new = self.over.is_some() && self.shows_end != self.over;
        if is_new {
            self.shows_end = self.over;
        }
        is_new
    }
}

impl SideView {
    /// A line is drawn again only when other lines stay, when it has new colors or when the view has another size. So the
    /// marks and the notes in it can be those of before, as in the original.
    pub(in crate::page) fn draw_sticky(&mut self) -> Result<(), Error> {
        let sticky = &mut self.sticky;
        if !sticky.is_on {
            return Ok(());
        }
        let pane = &self.pane;
        let drawn = (pane.down().position(), pane.sticky_version());
        if drawn.0 != sticky.drawn.0 {
            sticky.shows_end = None;
        }
        let is_same_text = std::mem::replace(&mut sticky.drawn, drawn).1 == drawn.1;
        sticky.shown = sticky_lines(pane, &sticky.blocks);
        let new_lines = (sticky.shown.clone(), sticky.shows_end);
        let is_same = is_same_text && sticky.drawn_lines == new_lines;
        sticky.drawn_lines = new_lines;
        let blocks = sticky.shown.blocks.iter().enumerate();
        let lines = blocks.map(|(index, (first, after))| {
            if sticky.shows_end == Some(index) {
                *after
            } else {
                *first
            }
        });
        let lines: Vec<usize> = lines.collect();
        let old: Vec<usize> = sticky.rows.iter().map(|row| row.line).collect();
        let focused_line = sticky.focused.and_then(|index| old.get(index)).copied();
        let moved_focus = match focused_line {
            Some(line) if !is_same && !lines.contains(&line) => Some(lines.len().checked_sub(1)),
            _ => None,
        };
        let has_focus = sticky.focused.is_some() && !is_same;
        let first_new = if is_same {
            lines.len()
        } else if is_same_text {
            // With no new line among them all are drawn again.
            lines
                .iter()
                .position(|line| !old.contains(line))
                .unwrap_or(0)
        } else {
            0
        };
        for gone in sticky.rows.drain(lines.len().min(sticky.rows.len())..) {
            gone.remove();
        }
        while sticky.rows.len() < lines.len() {
            let row = StickyRow::new(sticky.rows.len(), &sticky.font)?;
            sticky.lines.add(&row.content)?;
            sticky.numbers.add(&row.number)?;
            sticky.rows.push(row);
        }
        let sizes = pane.sizes();
        let last = lines.len().saturating_sub(1);
        let mut top = 0;
        for (index, (row, line)) in sticky.rows.iter_mut().zip(lines).enumerate() {
            if index >= first_new {
                row.line = line;
                let (html, places) = pane.draw_sticky_line(line);
                row.places = places;
                if *row.html != *html {
                    row.content.element.set_inner_html(&html);
                    row.html = html.into();
                }
                row.content
                    .class(&format!("sticky-line-content stickyLine{line}"));
                row.inner.element.set_text_content(Some(&line.to_string()));
            }
            row.number.pixels("width", sizes.margin);
            row.inner.pixels("width", sizes.numbers_width);
            row.inner.pixels("padding-left", sizes.glyphs);
            let shift = if index == last { sticky.shown.shift } else { 0 };
            for node in [&mut row.content, &mut row.number] {
                node.style("z-index", if index == last { "0" } else { "1" });
                node.pixels("top", top + shift);
            }
            top += i64::try_from(ROW_HEIGHT).unwrap_or(0);
        }
        let height = top + sticky.shown.shift;
        sticky.root.show(height != 0);
        for node in [
            &mut sticky.numbers,
            &mut sticky.scrollable,
            &mut sticky.root,
        ] {
            node.pixels("height", height);
        }
        sticky.numbers.pixels("width", sizes.margin);
        sticky.scrollable.pixels(
            "--vscode-editorStickyScroll-scrollableWidth",
            pane.across().content() - DOWN_BAR,
        );
        sticky.root.pixels("width", sizes.width - DOWN_BAR);
        sticky.lines.pixels("left", -pane.across().position());
        if has_focus {
            sticky.focused = moved_focus.unwrap_or(sticky.focused);
            sticky.focus_row()?;
        }
        Ok(())
    }
}

impl State {
    pub(in crate::page) fn listen_to_sticky(&mut self) -> Result<(), Error> {
        for side in BOTH {
            let root = self.side(side).sticky.root.element.clone();
            self.hear(
                &root,
                "mousedown",
                Order::Usual,
                move |state, _: &MouseEvent| {
                    state.side(side).sticky.is_pressed = true;
                    Ok(())
                },
            );
            self.hear(
                &root,
                "click",
                Order::Usual,
                move |state, event: &MouseEvent| state.click_sticky(side, event),
            );
            self.hear(
                &root,
                "mousemove",
                Order::Usual,
                move |state, event: &MouseEvent| {
                    let sticky = &mut state.side(side).sticky;
                    let target: Option<Element> =
                        event.target().and_then(|target| target.dyn_into().ok());
                    sticky.over = target.and_then(|target| sticky.index_of(&target));
                    let is_new = event.shift_key() && sticky.show_end();
                    state.wants_frame |= is_new;
                    Ok(())
                },
            );
            self.hear(
                &root,
                "mouseleave",
                Order::Usual,
                move |state, _: &MouseEvent| {
                    state.side(side).sticky.over = None;
                    Ok(())
                },
            );
            // Monaco opens a menu here, and then its text takes the focus back, which closes the menu in the same event.
            self.hear(
                &root,
                "contextmenu",
                Order::Usual,
                move |state, _: &MouseEvent| state.focus(side),
            );
            self.hear(
                &root,
                "focusin",
                Order::Usual,
                move |state, _: &FocusEvent| state.focus_sticky(side),
            );
            self.hear(
                &root,
                "focusout",
                Order::Usual,
                move |state, event: &FocusEvent| {
                    let sticky = &mut state.side(side).sticky;
                    let to = event
                        .related_target()
                        .and_then(|to| to.dyn_into::<web_sys::Node>().ok());
                    if !sticky.root.element.contains(to.as_ref()) {
                        sticky.focused = None;
                        sticky.is_pressed = false;
                    }
                    state.mark_for_focus(side)
                },
            );
            self.hear(
                &root,
                "keydown",
                Order::Usual,
                move |state, event: &KeyboardEvent| state.key_in_sticky(side, event),
            );
        }
        let page = window()?;
        self.hear(
            &page,
            "keydown",
            Order::Usual,
            |state, event: &KeyboardEvent| {
                for side in BOTH {
                    let is_new = event.shift_key() && state.side(side).sticky.show_end();
                    state.wants_frame |= is_new;
                }
                Ok(())
            },
        );
        self.hear(&page, "keyup", Order::Usual, |state, _: &KeyboardEvent| {
            for side in BOTH {
                let had_end = state.side(side).sticky.shows_end.take().is_some();
                state.wants_frame |= had_end;
            }
            Ok(())
        });
        Ok(())
    }

    pub(in crate::page) fn turn_sticky(&mut self, side: Side, is_on: bool) -> Result<(), Error> {
        let view = self.side(side);
        if view.sticky.is_on == is_on {
            return Ok(());
        }
        view.sticky.is_on = is_on;
        view.sticky.forget();
        if is_on {
            view.overlay.add(&view.sticky.root)?;
            self.find_blocks(side)
        } else {
            view.sticky.root.element.remove();
            Ok(())
        }
    }

    /// Looks for the blocks of a text a bit later.
    pub(in crate::page) fn find_blocks(&mut self, side: Side) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        let view = self.side(side);
        if view.sticky.is_on && !view.pane.text().is_huge() {
            view.sticky.finding = Some(Timer::after(BLOCKS_WAIT, move || {
                act(&itself, move |state| {
                    let view = state.side(side);
                    let language = view.pane.coloring().language();
                    view.sticky.blocks = nested(&blocks_by_indent(view.pane.text(), language));
                    view.sticky.finding = None;
                    state.wants_frame = true;
                    Ok(())
                });
            })?);
        }
        Ok(())
    }

    fn click_sticky(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        let has_other_key = event.ctrl_key() || event.alt_key() || event.meta_key();
        let target: Option<Element> = event.target().and_then(|target| target.dyn_into().ok());
        let Some(target) = target.filter(|_| !has_other_key && event.button() == 0) else {
            return Ok(());
        };
        let sticky = &self.side(side).sticky;
        let index = sticky.index_of(&target);
        let blocks = &sticky.shown.blocks;
        let Some((index, (_, after))) = index.and_then(|index| Some((index, blocks.get(index)?)))
        else {
            return Ok(());
        };
        if event.shift_key() {
            let place = Position::new(*after, 1);
            return self.go_to(side, place, Reveal::CenterIfOutside);
        }
        let row = &sticky.rows[index];
        if !row.content.element.contains(Some(&target)) {
            return Ok(());
        }
        let place = Position::new(row.line, sticky.column_at(index, &target));
        self.go_to(side, place, Reveal::Near)
    }

    /// Scrolls to a place and has the cursor and the focus there.
    fn go_to(&mut self, side: Side, place: Position, how: Reveal) -> Result<(), Error> {
        let view = self.side(side);
        view.sticky.focused = None;
        let pane = &view.pane;
        let place = pane.text().valid(place);
        let shown = pane.rows().to_rows(pane.text(), place, BreakSide::Either);
        view.reveal(
            Range::new(shown, shown),
            how,
            Room::Usual,
            how == Reveal::Near,
        );
        view.pane.select(Selection::at(place));
        self.wants_frame = true;
        self.focus(side)
    }

    /// A press gives the focus to the text. Any other way in goes to the last line.
    fn focus_sticky(&mut self, side: Side) -> Result<(), Error> {
        let sticky = &mut self.side(side).sticky;
        if std::mem::take(&mut sticky.is_pressed) {
            return self.focus(side);
        }
        if sticky.focused.is_none() {
            sticky.focused = sticky.rows.len().checked_sub(1);
            sticky.focus_row()?;
        }
        Ok(())
    }

    fn key_in_sticky(&mut self, side: Side, event: &KeyboardEvent) -> Result<(), Error> {
        let sticky = &mut self.side(side).sticky;
        let has_other_key =
            event.ctrl_key() || event.alt_key() || event.meta_key() || event.shift_key();
        let Some(index) = sticky.focused.filter(|_| !has_other_key) else {
            return Ok(());
        };
        let key = event.key();
        if !["ArrowDown", "ArrowUp", "Enter", "Escape"].contains(&key.as_str()) {
            return Ok(());
        }
        event.prevent_default();
        event.stop_propagation();
        match key.as_str() {
            "Enter" => {
                let line = sticky.rows.get(index).map_or(1, |row| row.line);
                self.go_to(side, Position::new(line, 1), Reveal::Near)
            }
            "Escape" => self.focus(side),
            key => {
                let next = if key == "ArrowDown" {
                    index + 1
                } else {
                    index.saturating_sub(1)
                };
                if next < sticky.rows.len() {
                    sticky.focused = Some(next);
                }
                sticky.focus_row()
            }
        }
    }
}
