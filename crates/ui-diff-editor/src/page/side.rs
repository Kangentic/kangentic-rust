//! One of the two texts, as elements. A port of what `view.js` and the parts under `browser/viewParts` draw.

use std::collections::VecDeque;

use wasm_bindgen::JsCast;
use web_sys::Range as PageRange;

use super::bar::{BarView, Direction};
use super::diff::Side;
use super::folds::FoldBar;
use super::font::FontStyle;
use super::layer::{RowContent, RowLayer};
use super::measure::{Reader, RowText};
use super::node::Node;
use super::ruler::Canvas;
use super::sticky::Sticky;
use super::styles::Colors;
use super::{Error, document, window};
use crate::ranges::{Position, Range};
use crate::tokens::Theme;
use crate::view::layout::{VisibleRows, Zone};
use crate::view::line::Places;
use crate::view::overlays::RulerColor;
use crate::view::overlays::{Decoration, Measure};
use crate::view::pane::{DOWN_BAR, Pane, ROW_HEIGHT};
use crate::view::ruler::Ruler;
use crate::view::scroll::{Axis, Reveal, float};
use crate::view::wrap::as_float;

/// The highest an element is made.
const HIGHEST: i64 = 1_000_000;
/// The size of the element that holds the text, and is moved under the window.
const LARGE: &str = "16777216px";
/// Where a zone stands among others after the same line, when nobody says.
pub(super) const USUAL_ORDER: usize = 10_000;

/// Who put a zone there. After the same line they stand in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Maker {
    Changes,
    Folds,
    /// The room for the find widget.
    Find,
}

/// Room between two lines that shows something of its own.
pub(super) struct ViewZone {
    pub id: usize,
    pub after: usize,
    pub order: usize,
    pub height: usize,
    pub min_width: usize,
    pub shows_when_hidden: bool,
    pub node: Node,
    pub margin: Option<Node>,
    pub maker: Maker,
    /// Whether a press on it goes to the text.
    pub takes_press: bool,
    is_hidden: bool,
    is_seen: bool,
    /// Where it was drawn, from the top of the first row in view.
    drawn_at: usize,
}

impl ViewZone {
    /// How far down the whole text it is, when it is in view.
    pub(super) fn top_in(&self, view: &VisibleRows) -> Option<i64> {
        let top = i64::try_from(self.drawn_at + view.shift).unwrap_or(0);
        self.is_seen.then_some(top)
    }

    pub(super) fn new(after: usize, height: usize, node: Node, margin: Option<Node>) -> Self {
        Self {
            id: 0,
            after,
            order: USUAL_ORDER,
            height,
            min_width: 0,
            shows_when_hidden: true,
            node,
            margin,
            maker: Maker::Changes,
            takes_press: true,
            is_hidden: false,
            is_seen: false,
            drawn_at: 0,
        }
    }
}

/// A piece of a row to scroll to once it is drawn.
struct RevealAcross {
    row: usize,
    from: usize,
    to: usize,
    by_mouse: bool,
    /// Scrolling to somewhere else ends it.
    across: i64,
    down: (i64, i64),
}

const RULER_COLORS: [RulerColor; 5] = [
    RulerColor::Bracket,
    RulerColor::Found,
    RulerColor::Same,
    RulerColor::Word,
    RulerColor::Unusual,
];

pub(super) struct SideView {
    pub side: Side,
    pub pane: Pane,
    /// The element that is placed beside the other text.
    pub outer: Node,
    pub editor: Node,
    pub guard: Node,
    pub input: Node,
    margin: Node,
    glyphs: Node,
    margin_zones: Node,
    margin_rows: RowLayer,
    glyph_widgets: Node,
    glyph_signs: Vec<Node>,
    pub scrolled: Node,
    content: Node,
    behind: RowLayer,
    zones: Node,
    lines: RowLayer,
    pub widgets: Node,
    cursors: Node,
    cursor: Node,
    cursor_at: Option<(Position, f64, f64)>,
    pub across: BarView,
    pub down: BarView,
    ruler: Canvas,
    shadow: Node,
    pub overlay: Node,
    pub sticky: Sticky,
    pub view_zones: Vec<ViewZone>,
    pub bars: Vec<FoldBar>,
    /// What the element of the text is called while a fold is dragged.
    pub drag_class: String,
    last_zone: usize,
    texts: VecDeque<RowText>,
    first: usize,
    version: Option<u64>,
    range: PageRange,
    resting: Node,
    reveal: Option<RevealAcross>,
    pub is_focused: bool,
    /// How far it could be scrolled when it was last drawn: across and down.
    scrolls: Option<[(i64, i64); 2]>,
}

/// What a drawing leaves to be done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Drawn {
    /// Some rows have not said how wide they are.
    pub widths_are_open: bool,
    /// There is more or less to scroll than before.
    pub has_new_size: bool,
}

/// How far to the right of a place that is scrolled to there is still room. The side with the changes has more.
fn room(side: Side) -> i64 {
    match side {
        Side::Original => 15,
        Side::Modified => 45,
    }
}

impl SideView {
    pub(super) fn new(side: Side, pane: Pane, font: &FontStyle, theme: Theme) -> Result<Self, Error> {
        let name = side.name();
        let mut outer = Node::new("div", &format!("editor {name}"))?;
        outer.styles(&[
            ("position", "absolute"),
            ("height", "100%"),
            ("visibility", "visible"),
        ]);
        let editor = Node::new("div", "")?;
        editor.attribute("role", "code")?;
        let guard = Node::new("div", "overflow-guard")?;
        let mut input = Node::new("div", "native-edit-context")?;
        for (name, value) in [
            ("autocorrect", "off"),
            ("autocapitalize", "off"),
            ("autocomplete", "off"),
            ("spellcheck", "false"),
            ("tabindex", "0"),
            ("role", "textbox"),
            ("aria-required", "false"),
            ("aria-multiline", "true"),
            ("aria-autocomplete", "none"),
            ("aria-roledescription", "editor"),
            ("aria-label", ""),
        ] {
            input.attribute(name, value)?;
        }
        font.apply(&mut input);
        input.styles(&[
            ("top", "0px"),
            ("left", "0px"),
            ("width", "0px"),
            ("height", "0px"),
        ]);

        let mut margin = Node::silent("margin")?;
        margin.styles(&[
            ("position", "absolute"),
            ("transform", "translate3d(0px, 0px, 0px)"),
            ("contain", "strict"),
        ]);
        let mut glyphs = Node::new("div", "glyph-margin")?;
        glyphs.pixels("left", 0);
        let mut margin_zones = Node::silent("margin-view-zones")?;
        margin_zones.style("position", "absolute");
        let mut margin_rows = Node::silent("margin-view-overlays")?;
        margin_rows.style("position", "absolute");
        font.apply(&mut margin_rows);
        let mut glyph_widgets = Node::new("div", "glyph-margin-widgets")?;
        glyph_widgets.styles(&[("position", "absolute"), ("top", "0px")]);
        for child in [&glyphs, &margin_zones, &margin_rows, &glyph_widgets] {
            margin.add(child)?;
        }

        let mut scrolled = Node::new("div", "")?;
        scrolled.attribute("role", "presentation")?;
        scrolled.styles(&[("position", "absolute"), ("overflow", "hidden")]);
        let mut content = Node::new("div", "lines-content monaco-editor-background")?;
        content.styles(&[
            ("position", "absolute"),
            ("overflow", "hidden"),
            ("width", LARGE),
            ("height", LARGE),
            ("transform", "translate3d(0px, 0px, 0px)"),
            ("contain", "strict"),
        ]);
        let mut behind = Node::silent("view-overlays")?;
        behind.style("position", "absolute");
        font.apply(&mut behind);
        behind.pixels("height", 0);
        let rulers = Node::silent("view-rulers")?;
        let mut zones = Node::silent("view-zones")?;
        zones.style("position", "absolute");
        let mut lines = Node::silent("view-lines monaco-mouse-cursor-text")?;
        lines.style("position", "absolute");
        font.apply(&mut lines);
        let mut widgets = Node::new("div", "contentWidgets")?;
        widgets.styles(&[("position", "absolute"), ("top", "0px")]);
        let cursors = Node::silent("")?;
        let mut cursor = Node::new("div", "cursor  monaco-mouse-cursor-text ")?;
        cursor.pixels("height", ROW_HEIGHT);
        cursor.styles(&[("top", "0px"), ("left", "0px")]);
        font.apply(&mut cursor);
        cursor.style("display", "none");
        cursors.add(&cursor)?;
        for child in [&behind, &rulers, &zones, &lines, &widgets, &cursors] {
            content.add(child)?;
        }
        let across = BarView::new(Direction::Across)?;
        let down = BarView::new(Direction::Down)?;
        let mut ruler = Canvas::new("decorationsOverviewRuler", "size")?;
        ruler.node.attribute("aria-hidden", "true")?;
        ruler
            .node
            .styles(&[("top", "0px"), ("right", "0px"), ("display", "block")]);
        for child in [&content, &across.node, &ruler.node, &down.node] {
            scrolled.add(child)?;
        }

        let shadow = Node::silent("")?;
        let overlay = Node::new("div", "overlayWidgets")?;
        for child in [&input, &margin, &scrolled, &shadow, &overlay] {
            guard.add(child)?;
        }
        editor.add(&guard)?;
        outer.add(&editor)?;
        let mut view = Self {
            side,
            pane,
            outer,
            editor,
            guard,
            input,
            margin,
            glyphs,
            margin_zones,
            margin_rows: RowLayer::new(margin_rows, ""),
            glyph_widgets,
            glyph_signs: Vec::new(),
            scrolled,
            content,
            behind: RowLayer::new(behind, ""),
            zones,
            lines: RowLayer::new(lines, " class=\"view-line\""),
            widgets,
            cursors,
            cursor,
            cursor_at: None,
            across,
            down,
            ruler,
            shadow,
            overlay,
            sticky: Sticky::new(font)?,
            view_zones: Vec::new(),
            bars: Vec::new(),
            drag_class: String::new(),
            last_zone: 0,
            texts: VecDeque::new(),
            first: 1,
            version: None,
            range: document()?.create_range()?,
            resting: Node::new("div", "")?,
            reveal: None,
            is_focused: false,
            scrolls: None,
        };
        view.set_theme(theme);
        Ok(view)
    }

    pub(super) fn set_theme(&mut self, theme: Theme) {
        let theme = theme.class_name();
        let focus = if self.is_focused { " focused" } else { "" };
        let (name, drag) = (self.side.name(), &self.drag_class);
        self.editor.class(&format!(
            "monaco-editor {name}-in-monaco-diff-editor no-user-select  showUnused showDeprecated{focus} {theme}{drag}"
        ));
        self.scrolled
            .class(&format!("monaco-scrollable-element editor-scrollable {theme}"));
    }

    /// Adds a zone and gives it a name.
    pub(super) fn add_zone(&mut self, mut zone: ViewZone) -> Result<usize, Error> {
        self.last_zone += 1;
        zone.id = self.last_zone;
        let places = [
            (Some(&mut zone.node), &self.zones),
            (zone.margin.as_mut(), &self.margin_zones),
        ];
        for (node, parent) in places {
            if let Some(node) = node {
                node.styles(&[("position", "absolute"), ("width", "100%"), ("display", "none")]);
                node.attribute("monaco-view-zone", &zone.id.to_string())?;
                parent.add(node)?;
            }
        }
        self.view_zones.push(zone);
        self.view_zones.sort_by_key(|zone| zone.maker);
        Ok(self.last_zone)
    }

    pub(super) fn remove_zones(&mut self, goes: impl Fn(&ViewZone) -> bool) {
        self.view_zones.retain(|zone| {
            let goes = goes(zone);
            if goes {
                zone.node.element.remove();
                if let Some(margin) = &zone.margin {
                    margin.element.remove();
                }
            }
            !goes
        });
    }

    /// Puts the zones after their rows again, which other rows or other zones made necessary.
    pub(super) fn place_zones(&mut self) {
        let mut zones = Vec::with_capacity(self.view_zones.len());
        for zone in &mut self.view_zones {
            let (row, is_shown) = self.pane.zone_row(zone.after, zone.shows_when_hidden);
            zone.is_hidden = !is_shown;
            zones.push(Zone {
                id: zone.id,
                after: row,
                ordinal: zone.order,
                height: if is_shown { zone.height } else { 0 },
                min_width: zone.min_width,
            });
        }
        self.pane.set_zones(zones);
    }

    /// Scrolls to a range of the rows. Across it goes once its row is drawn.
    pub(super) fn reveal(&mut self, range: Range, how: Reveal, by_mouse: bool, goes_across: bool) {
        let before = self.pane.down().position();
        self.pane.reveal_rows(range, how, by_mouse);
        self.reveal = None;
        if !goes_across {
            return;
        }
        if range.start.line != range.end.line {
            self.pane.scroll_across(0);
            return;
        }
        let after = self.pane.down().position();
        self.reveal = Some(RevealAcross {
            row: range.start.line,
            from: range.start.column,
            to: range.end.column,
            by_mouse,
            across: self.pane.across().position(),
            down: (before.min(after), before.max(after)),
        });
    }

    pub(super) fn forget_reveal(&mut self) {
        self.reveal = None;
    }

    pub(super) fn draw(&mut self, colors: &Colors) -> Result<Drawn, Error> {
        let view = self.pane.visible();
        self.pane.note_drawn(view.first);
        let marks = self.pane.marks_between(view.first, view.last);
        self.draw_lines(&view, &marks)?;
        self.follow_reveal(&view);
        let widths_are_open = !self.read_widths(false);
        self.draw_overlays(&view, &marks)?;
        self.draw_glyphs(&view, &marks)?;
        self.draw_zones(&view);
        self.draw_bars(&view);
        self.draw_cursor(&view);
        self.draw_ruler(colors);
        self.place(&view)?;
        self.draw_sticky()?;
        let size = |axis: Axis| (axis.size(), axis.content());
        let scrolls = Some([size(self.pane.across()), size(self.pane.down())]);
        let has_new_size = self.scrolls != scrolls;
        self.scrolls = scrolls;
        Ok(Drawn {
            widths_are_open,
            has_new_size,
        })
    }

    fn draw_lines(&mut self, view: &VisibleRows, marks: &[Decoration]) -> Result<(), Error> {
        let version = self.pane.version();
        let is_same = self.version == Some(version);
        self.version = Some(version);
        let font = self.pane.font();
        // On Linux the original does not trust that all characters are as wide as the first ones.
        let is_monospace = font.is_monospace && !font.is_linux;
        let mut old = std::mem::take(&mut self.texts);
        let old_first = self.first;
        let mut old: Vec<Option<RowText>> = old.drain(..).map(Some).collect();
        self.first = view.first;
        for row in view.first..=view.last {
            let known = row
                .checked_sub(old_first)
                .and_then(|index| old.get_mut(index))
                .and_then(Option::take);
            let text = match known {
                Some(known) if is_same => known,
                known => {
                    let fresh = RowText::new(self.pane.draw_row(row, marks), is_monospace);
                    // What was read about a row is kept while it looks the same.
                    match known {
                        Some(known) if known.html == fresh.html => known,
                        _ => fresh,
                    }
                }
            };
            self.texts.push_back(text);
        }
        let contents = self.texts.iter().zip(&view.tops).map(|(text, top)| RowContent {
            top: *top,
            html: std::rc::Rc::clone(&text.html),
            is_right_to_left: text.row.is_right_to_left,
        });
        let contents = contents.collect();
        self.lines.show(view.first, contents)
    }

    /// Scrolls across to what was asked for, now that its row can be measured.
    fn follow_reveal(&mut self, view: &VisibleRows) {
        let Some(reveal) = self.reveal.take() else {
            return;
        };
        let (across, down) = self.pane.scroll_position();
        if across != reveal.across || down < reveal.down.0 || down > reveal.down.1 {
            return;
        }
        if !(view.first..=view.last).contains(&reveal.row) {
            self.reveal = Some(reveal);
            return;
        }
        let pieces = self.reader().pieces(reveal.row, reveal.from, reveal.to);
        let Some(pieces) = pieces.map(|measured| measured.pieces) else {
            return;
        };
        let left = pieces
            .iter()
            .map(|piece| piece.left)
            .fold(f64::INFINITY, f64::min);
        let right = pieces
            .iter()
            .map(|piece| piece.left + piece.width)
            .fold(0.0, f64::max);
        if left.is_finite() {
            self.pane
                .reveal_across(left, right, room(self.side), reveal.by_mouse);
        }
    }

    pub(super) fn reader(&self) -> Reader<'_> {
        Reader::new(
            &self.texts,
            self.first,
            &self.lines,
            self.pane.font().space,
            &self.range,
            &self.resting.element,
        )
    }

    /// Finds the widest row in view. Without `slowly` those that need a look at the page are left out, and then it
    /// says no.
    pub(super) fn read_widths(&mut self, slowly: bool) -> bool {
        let rows: Vec<usize> = (self.first..self.first + self.texts.len()).collect();
        let mut widest = 1;
        let mut is_whole = true;
        let mut reader = self.reader();
        for (row, text) in rows.into_iter().zip(&self.texts) {
            if slowly || text.width_is_known() {
                widest = reader.width(row).max(widest);
            } else {
                is_whole = false;
            }
        }
        let shows_all = self.first == 1 && self.texts.len() == self.pane.rows().count();
        self.pane.saw_rows(widest, is_whole && shows_all);
        is_whole
    }

    fn draw_overlays(&mut self, view: &VisibleRows, marks: &[Decoration]) -> Result<(), Error> {
        let mut reader = Reader::new(
            &self.texts,
            self.first,
            &self.lines,
            self.pane.font().space,
            &self.range,
            &self.resting.element,
        );
        let shown: Vec<_> = self.texts.iter().map(|text| &text.row.shown).collect();
        let overlays = self.pane.draw_overlays(view, &shown, marks, &mut reader);
        let contents = |texts: Vec<String>| {
            texts
                .into_iter()
                .zip(&view.tops)
                .map(|(html, top)| RowContent {
                    top: *top,
                    html: html.into(),
                    is_right_to_left: false,
                })
                .collect()
        };
        self.behind.show(view.first, contents(overlays.content))?;
        self.margin_rows.show(view.first, contents(overlays.margin))
    }

    /// The signs to the left of the line numbers: `GlyphMarginWidgets`.
    fn draw_glyphs(&mut self, view: &VisibleRows, marks: &[Decoration]) -> Result<(), Error> {
        let width = self.pane.sizes().glyphs;
        let mut signs = Vec::new();
        for mark in marks.iter().filter(|_| width > 0) {
            let Some(class) = &mark.look.glyph_class else {
                continue;
            };
            let rows = mark.range.start.line.max(view.first)..=mark.range.end.line.min(view.last);
            signs.extend(rows.map(|row| (row, class)));
        }
        signs.sort_by_key(|(row, _)| *row);
        for gone in self.glyph_signs.drain(signs.len().min(self.glyph_signs.len())..) {
            gone.element.remove();
        }
        while self.glyph_signs.len() < signs.len() {
            let mut sign = Node::new("div", "")?;
            sign.styles(&[("position", "absolute"), ("left", "0px")]);
            sign.pixels("height", ROW_HEIGHT);
            self.glyph_widgets.add(&sign)?;
            self.glyph_signs.push(sign);
        }
        for (sign, (row, class)) in self.glyph_signs.iter_mut().zip(signs) {
            sign.class(&format!("cgmr codicon {class}"));
            sign.pixels("top", view.tops.get(row - view.first).copied().unwrap_or(0));
            sign.pixels("width", width);
        }
        Ok(())
    }

    fn draw_zones(&mut self, view: &VisibleRows) {
        let sizes = self.pane.sizes();
        let top = usize::try_from(self.pane.down().position()).unwrap_or(0);
        let height = usize::try_from(sizes.height).unwrap_or(0);
        let seen = self.pane.layout().zones_between(top, top + height);
        let mut has_any = false;
        for zone in &mut self.view_zones {
            let place = seen
                .iter()
                .find(|placed| placed.zone.id == zone.id && !zone.is_hidden);
            let (top, height) = place.map_or((0, 0), |placed| (placed.top - view.shift, placed.zone.height));
            has_any |= place.is_some();
            zone.drawn_at = top;
            if zone.is_seen != place.is_some() {
                zone.is_seen = place.is_some();
                let element = &zone.node.element;
                // It only tells tools which zones are seen.
                if zone.is_seen {
                    element.set_attribute("monaco-visible-view-zone", "true").ok();
                } else {
                    element.remove_attribute("monaco-visible-view-zone").ok();
                }
            }
            for node in [Some(&mut zone.node), zone.margin.as_mut()].into_iter().flatten() {
                node.pixels("top", top);
                node.pixels("height", height);
                node.show(place.is_some());
            }
        }
        if has_any {
            self.zones
                .pixels("width", self.pane.across().content().max(sizes.content));
            self.margin_zones.pixels("width", sizes.margin);
        }
    }

    /// The place of the cursor as it was drawn, how far right it is and how far down. Nothing when it is out of view.
    pub(super) fn cursor_place(&self) -> Option<(Position, f64, f64)> {
        self.cursor_at
    }

    fn draw_cursor(&mut self, view: &VisibleRows) {
        let place = self.pane.cursor_in_rows();
        let is_selected = !self.pane.selection().range().is_empty();
        let selected = if is_selected { " has-selection" } else { "" };
        self.cursors
            .class(&format!("cursors-layer{selected} cursor-line-style cursor-solid"));
        let at = place
            .line
            .checked_sub(view.first)
            .and_then(|index| view.tops.get(index));
        let measured = at.and_then(|top| {
            let measured = self.reader().pieces(place.line, place.column, place.column)?;
            let left = measured.pieces.first()?.left;
            (!measured.is_past_end).then_some((*top, left))
        });
        // Two pixels, or as many whole ones of the screen as fit into them: `computeScreenAwareSize`.
        let ratio = window().map_or(1.0, |window| window.device_pixel_ratio());
        let width = (ratio * 2.0).floor().max(1.0) / ratio;
        // It stands a bit between the characters.
        let has_padding = width >= 2.0 && measured.is_some_and(|(_, left)| left >= 1.0);
        let padding = if has_padding { 1.0 } else { 0.0 };
        self.cursor_at = measured.map(|(top, left)| (place, left - padding, as_float(top + view.shift)));
        let Some((top, left)) = measured else {
            self.cursor.show(false);
            return;
        };
        self.cursor.show(true);
        self.cursor.pixels("top", top);
        self.cursor.pixels("left", left - padding);
        self.cursor.pixels("padding-left", padding);
        self.cursor.pixels("width", width);
        self.cursor.pixels("line-height", ROW_HEIGHT);
        self.cursor
            .style("visibility", if self.is_focused { "inherit" } else { "hidden" });
    }

    fn draw_ruler(&mut self, colors: &Colors) {
        let height = float(self.pane.sizes().height);
        self.ruler.size(DOWN_BAR, height);
        let ruler = Ruler {
            layout: self.pane.layout(),
            content: self.pane.down().content(),
            height: self.ruler.height,
            ratio: self.ruler.ratio,
        };
        self.ruler.clear();
        let width = self.ruler.width.floor() - 1.0;
        let mut groups = RULER_COLORS.map(|color| (colors.ruler(color), color));
        groups.sort_unstable_by_key(|(name, _)| *name);
        for (name, color) in groups {
            let rows = self.pane.ruler_rows(color);
            if !rows.is_empty() {
                let marks = ruler.decorations(&rows);
                self.ruler.fill(name, &marks, 1.0, (width / 2.0).floor());
            }
        }
        let row = self.pane.cursor_in_rows().line;
        self.ruler.fill(&colors.cursor, &[ruler.cursor(row)], 1.0, width);
        self.ruler.draw_border(&colors.ruler_border);
    }

    /// Moves everything to where the text is scrolled to.
    fn place(&mut self, view: &VisibleRows) -> Result<(), Error> {
        let sizes = self.pane.sizes();
        let (across, down) = (self.pane.across(), self.pane.down());
        let shift = i64::try_from(view.shift).unwrap_or(0);
        let top = shift - down.position();
        let height = down.content().min(HIGHEST);
        for node in [&mut self.editor, &mut self.guard] {
            node.pixels("width", sizes.width);
            node.pixels("height", sizes.height);
        }
        self.margin.pixels("top", top);
        self.margin.pixels("height", height);
        self.margin.pixels("width", sizes.margin);
        self.glyphs.pixels("width", sizes.glyphs);
        self.glyphs.pixels("height", height);
        self.margin_rows.node.pixels("height", height);
        self.margin_rows.node.pixels("width", sizes.margin);
        self.scrolled.pixels("left", sizes.margin);
        self.scrolled.pixels("width", sizes.content);
        self.scrolled.pixels("height", sizes.height);
        self.content.pixels("top", top);
        self.content.pixels("left", -across.position());
        let width = across.content();
        self.behind.node.pixels("width", width.max(sizes.content));
        self.behind.node.class(if self.is_focused {
            "view-overlays focused"
        } else {
            "view-overlays"
        });
        self.lines.node.pixels("width", width);
        self.lines.node.pixels("height", height);
        self.across.draw(across)?;
        self.down.draw(down)?;
        self.shadow.pixels("width", sizes.width);
        self.shadow.class(if down.position() > 0 {
            "scroll-decoration"
        } else {
            ""
        });
        self.overlay.pixels("width", sizes.width);
        Ok(())
    }

    /// The place of the text under a place of the window, for a place in a row.
    pub(super) fn place_in_text(&self, place: Position) -> Position {
        self.pane.rows().to_text(self.pane.text(), place)
    }

    pub(super) fn guard(&self) -> &web_sys::HtmlElement {
        &self.guard.element
    }

    /// Which row an element is.
    pub(super) fn row_of(&self, element: &web_sys::Element) -> Option<usize> {
        self.lines.row_of(element)
    }

    /// Where the characters of a drawn row are.
    pub(super) fn places_of(&self, row: usize) -> Option<&Places> {
        let text = self.texts.get(row.checked_sub(self.first)?)?;
        Some(&text.row.line.places)
    }

    /// The element all rows are in, for finding out what the pointer is on.
    pub(super) fn lines_element(&self) -> &web_sys::Element {
        self.lines.node.element.unchecked_ref()
    }
}
