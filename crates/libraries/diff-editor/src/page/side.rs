//! One of the two texts, as elements. A port of what `view.js` and the parts under `browser/viewParts` draw.

use std::cell::Cell;
use std::collections::VecDeque;

use wasm_bindgen::JsCast;
use web_sys::Range as PageRange;

use super::diff::Side;
use super::dom::font::FontStyle;
use super::dom::layer::{RowContent, RowLayer};
use super::dom::measure::{Reader, RowText};
use super::dom::node::Node;
use super::dom::styles::Colors;
use super::widgets::bar::{BarView, Direction};
use super::widgets::folds::FoldBar;
use super::widgets::ruler::Canvas;
use super::widgets::sticky::Sticky;
use super::{Error, document, window};
use crate::ranges::{Position, Range};
use crate::tokens::Theme;
use crate::view::cursor::Shown;
use crate::view::cursor::cursors::Cursors;
use crate::view::diff::align::Filling;
pub(super) use crate::view::diff::align::Maker;
use crate::view::draw::layout::{PlacedZone, VisibleRows, Zone};
use crate::view::draw::line::Places;
use crate::view::draw::overlays::RulerColor;
use crate::view::draw::overlays::{Decoration, Measure};
use crate::view::draw::ruler::Ruler;
use crate::view::pane::{DOWN_BAR, Pane, ROW_HEIGHT};
use crate::view::reveal::{RevealAcross, Stage};
use crate::view::scroll::{Axis, Reveal, Room, float};
use crate::view::text::font::Platform;
use crate::view::text::wrap::as_float;

/// The highest an element is made.
const HIGHEST: i64 = 1_000_000;
/// The size of the element that holds the text, and is moved under the window.
const LARGE: &str = "16777216px";
/// Where a zone stands among others after the same line, when nobody says.
pub(super) const USUAL_ORDER: usize = 10_000;

/// What a zone shows, over the text and over the margin.
pub(super) struct ZoneNodes {
    pub node: Node,
    pub margin: Option<Node>,
}

impl ZoneNodes {
    fn each(&mut self) -> impl Iterator<Item = &mut Node> {
        std::iter::once(&mut self.node).chain(self.margin.as_mut())
    }

    /// Puts them at a height, or hides them.
    fn place(&mut self, place: Option<(usize, usize)>, was_seen: bool) {
        let (top, height) = place.unwrap_or_default();
        for node in self.each() {
            node.pixels("top", top);
            node.pixels("height", height);
            node.show(place.is_some());
        }
        if was_seen == place.is_some() {
            return;
        }
        let element = &self.node.element;
        // It only tells tools which zones are seen.
        if place.is_some() {
            element
                .set_attribute("monaco-visible-view-zone", "true")
                .ok();
        } else {
            element.remove_attribute("monaco-visible-view-zone").ok();
        }
    }
}

/// Room between two lines that shows something of its own.
pub(super) struct ViewZone {
    pub id: usize,
    pub after: usize,
    pub order: usize,
    pub height: usize,
    pub min_width: usize,
    pub shows_when_hidden: bool,
    /// One of the comparison has none before it is seen. A long text can have thousands of them, and few are ever in
    /// view.
    nodes: Option<ZoneNodes>,
    /// What to show, for one of the comparison.
    pub filling: Filling,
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

    /// One that shows an element of its maker.
    pub(super) fn new(after: usize, height: usize, node: Node, maker: Maker) -> Self {
        Self {
            nodes: Some(ZoneNodes { node, margin: None }),
            maker,
            ..Self::of_changes(after, height, Filling::Nothing)
        }
    }

    pub(super) fn of_changes(after: usize, height: usize, filling: Filling) -> Self {
        Self {
            id: 0,
            after,
            order: USUAL_ORDER,
            height,
            min_width: 0,
            shows_when_hidden: true,
            nodes: None,
            filling,
            maker: Maker::Changes,
            takes_press: true,
            is_hidden: false,
            is_seen: false,
            drawn_at: 0,
        }
    }
}

const RULER_COLORS: [RulerColor; 6] = [
    RulerColor::Bracket,
    RulerColor::Found,
    RulerColor::Same,
    RulerColor::Word,
    RulerColor::Unusual,
    RulerColor::Previewed,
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
    /// The cursors beside the main one.
    others: Vec<Node>,
    /// Each cursor in view as it was drawn: its place, how far right it is and how far down. The main one is first.
    cursors_at: Vec<(Position, f64, f64)>,
    pub across: BarView,
    pub down: BarView,
    ruler: Canvas,
    shadow: Node,
    pub overlay: Node,
    pub sticky: Sticky,
    /// By their makers, and of one maker by their names.
    view_zones: Vec<ViewZone>,
    /// The names of those that were in view when they were last drawn.
    seen_zones: Vec<usize>,
    pub bars: Vec<FoldBar>,
    /// What the element of the text is called while a fold is dragged.
    pub drag_class: String,
    last_zone: usize,
    texts: VecDeque<RowText>,
    first: usize,
    version: Option<u64>,
    range: PageRange,
    resting: Node,
    /// Whether a character could not be measured since somebody last asked.
    pub missed: Cell<bool>,
    reveal: Option<RevealAcross>,
    pub is_focused: bool,
    font: FontStyle,
    /// Its styles let the browser look up a word under the mouse there.
    system_class: &'static str,
    /// How far it could be scrolled when it was last drawn: across and down.
    scrolls: Option<[(i64, i64); 2]>,
    /// The cursors as they were last drawn, and how many of the others were there before that.
    drawn_cursors: Cursors,
    old_others: usize,
    /// The color the cursors have in the ruler.
    ruler_cursor: Option<String>,
}

/// What a drawing leaves to be done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Drawn {
    /// Some rows have not said how wide they are.
    pub widths_are_open: bool,
    /// There is more or less to scroll than before.
    pub has_new_size: bool,
    /// The marks beside the texts are drawn by it.
    pub has_new_height: bool,
}

/// How far to the right of a place that is scrolled to there is still room. The side with the changes has more.
fn room(side: Side) -> i64 {
    match side {
        Side::Original => 15,
        Side::Modified => 45,
    }
}

/// Where a cursor is, in pixels of the drawn rows.
#[derive(Clone, Copy, Debug)]
struct DrawnCursor {
    top: usize,
    left: f64,
    padding: f64,
    width: f64,
}

fn show_cursor(node: &mut Node, cursor: Option<DrawnCursor>, is_focused: bool) {
    node.show(cursor.is_some());
    let Some(cursor) = cursor else {
        return;
    };
    node.pixels("top", cursor.top);
    node.pixels("left", cursor.left);
    node.pixels("padding-left", cursor.padding);
    node.pixels("width", cursor.width);
    node.pixels("line-height", ROW_HEIGHT);
    node.style("visibility", if is_focused { "inherit" } else { "hidden" });
}

/// Puts what a zone shows into the page, out of sight. It goes before what the next zones show, or last.
fn attach(
    nodes: &mut ZoneNodes,
    id: usize,
    parents: [&Node; 2],
    next: [Option<&Node>; 2],
) -> Result<(), Error> {
    for ((node, parent), next) in nodes.each().zip(parents).zip(next) {
        node.styles(&[
            ("position", "absolute"),
            ("width", "100%"),
            ("display", "none"),
            ("top", "0px"),
            ("height", "0px"),
        ]);
        node.attribute("monaco-view-zone", &id.to_string())?;
        parent.add_before(node, next)?;
    }
    Ok(())
}

impl SideView {
    pub(super) fn new(
        side: Side,
        pane: Pane,
        font: &FontStyle,
        platform: Platform,
        theme: Theme,
    ) -> Result<Self, Error> {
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
            others: Vec::new(),
            cursors_at: Vec::new(),
            across,
            down,
            ruler,
            shadow,
            overlay,
            sticky: Sticky::new(font)?,
            view_zones: Vec::new(),
            seen_zones: Vec::new(),
            bars: Vec::new(),
            drag_class: String::new(),
            last_zone: 0,
            texts: VecDeque::new(),
            first: 1,
            version: None,
            range: document()?.create_range()?,
            resting: Node::new("div", "")?,
            missed: Cell::new(false),
            reveal: None,
            is_focused: false,
            font: font.clone(),
            system_class: if platform == Platform::Mac {
                "mac "
            } else {
                ""
            },
            scrolls: None,
            drawn_cursors: Cursors::default(),
            old_others: 0,
            ruler_cursor: None,
        };
        view.set_theme(theme);
        Ok(view)
    }

    pub(super) fn set_theme(&mut self, theme: Theme) {
        let theme = theme.class_name();
        let focus = if self.is_focused { " focused" } else { "" };
        let (name, drag, system) = (self.side.name(), &self.drag_class, self.system_class);
        self.editor.class(&format!(
            "monaco-editor {name}-in-monaco-diff-editor no-user-select {system} showUnused showDeprecated{focus} {theme}{drag}"
        ));
        self.scrolled.class(&format!(
            "monaco-scrollable-element editor-scrollable {theme}"
        ));
    }

    /// Adds a zone and gives it a name.
    pub(super) fn add_zone(&mut self, zone: ViewZone) -> Result<usize, Error> {
        self.add_zones([zone])?;
        Ok(self.last_zone)
    }

    pub(super) fn add_zones(
        &mut self,
        zones: impl IntoIterator<Item = ViewZone>,
    ) -> Result<(), Error> {
        for mut zone in zones {
            self.last_zone += 1;
            zone.id = self.last_zone;
            if let Some(nodes) = &mut zone.nodes {
                attach(nodes, zone.id, [&self.zones, &self.margin_zones], [None; 2])?;
            }
            self.view_zones.push(zone);
        }
        self.view_zones.sort_by_key(|zone| zone.maker);
        Ok(())
    }

    fn zone_index(&self, id: usize) -> Option<usize> {
        let find = |maker| {
            let zones = &self.view_zones;
            zones.binary_search_by_key(&(maker, id), |zone| (zone.maker, zone.id))
        };
        let mut makers = [Maker::Find, Maker::Changes, Maker::Folds].into_iter();
        makers.find_map(|maker| find(maker).ok())
    }

    pub(super) fn zone(&self, id: usize) -> Option<&ViewZone> {
        self.view_zones.get(self.zone_index(id)?)
    }

    /// What a zone shows over the margin.
    pub(super) fn margin_of(&self, id: usize) -> Option<&Node> {
        self.zone(id)?.nodes.as_ref()?.margin.as_ref()
    }

    pub(super) fn zone_mut(&mut self, id: usize) -> Option<&mut ViewZone> {
        let index = self.zone_index(id)?;
        self.view_zones.get_mut(index)
    }

    /// The names of the zones that are neither of the comparison nor of its folds.
    pub(super) fn other_zones(&self) -> Vec<usize> {
        let others = self.view_zones.iter();
        others
            .take_while(|zone| zone.maker == Maker::Find)
            .map(|zone| zone.id)
            .collect()
    }

    fn zones_in_view(&self) -> Vec<PlacedZone> {
        let top = usize::try_from(self.pane.down().position()).unwrap_or(0);
        let height = usize::try_from(self.pane.sizes().height).unwrap_or(0);
        self.pane.layout().zones_between(top, top + height)
    }

    /// The zones in view that have nothing to show yet, and what that has to be.
    pub(super) fn empty_zones(&self) -> Vec<(usize, Filling)> {
        let zones = self.zones_in_view().into_iter();
        let zones = zones.filter_map(|placed| self.zone(placed.zone.id));
        zones
            .filter(|zone| zone.nodes.is_none() && !zone.is_hidden)
            .map(|zone| (zone.id, zone.filling))
            .collect()
    }

    /// The browser selects from one to another by their order in the page, so that is the one of the text.
    pub(super) fn fill_zone(&mut self, id: usize, mut nodes: ZoneNodes) -> Result<(), Error> {
        let index = self.zone_index(id).ok_or(Error::Missing("zone"))?;
        let after = self.view_zones[index + 1..].iter();
        let after = after.take_while(|zone| zone.maker == Maker::Changes);
        let mut after = after.filter_map(|zone| zone.nodes.as_ref());
        let next = [
            after.clone().next().map(|nodes| &nodes.node),
            after.find_map(|nodes| nodes.margin.as_ref()),
        ];
        attach(&mut nodes, id, [&self.zones, &self.margin_zones], next)?;
        let zone = &mut self.view_zones[index];
        zone.nodes = Some(nodes);
        // The next drawing tells the new elements that they are seen, also when the zone already was.
        zone.is_seen = false;
        Ok(())
    }

    pub(super) fn remove_zones(&mut self, goes: impl Fn(&ViewZone) -> bool) {
        self.view_zones.retain(|zone| {
            let goes = goes(zone);
            if let Some(nodes) = zone.nodes.as_ref().filter(|_| goes) {
                nodes.node.element.remove();
                if let Some(margin) = &nodes.margin {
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
    pub(super) fn reveal(&mut self, range: Range, how: Reveal, room: Room, goes_across: bool) {
        let before = self.pane.down().position();
        self.pane.reveal_rows(range, how, room);
        self.reveal = None;
        if !goes_across {
            return;
        }
        if range.start.line != range.end.line {
            self.pane.scroll_across(0);
            return;
        }
        self.reveal_across(vec![range], room, before);
    }

    pub(super) fn reveal_main_cursor(&mut self) {
        let cursor = self.pane.cursor_in_rows();
        self.reveal(Range::new(cursor, cursor), Reveal::Near, Room::Usual, true);
    }

    /// Scrolls to all cursors after a key, unless they are too far apart to be seen at once: `revealAllCursors`.
    pub(super) fn reveal_cursors(&mut self) {
        if !self.pane.cursors().has_several() {
            return self.reveal_main_cursor();
        }
        let before = self.pane.down().position();
        if let Some(pieces) = self.pane.reveal_cursors() {
            self.reveal_across(pieces, Room::Usual, before);
        }
    }

    /// Scrolls to the first or the last row of a block of columns.
    pub(super) fn reveal_end_of_block(&mut self, shown: Shown, room: Room) {
        let (first, last) = self.pane.cursors().outermost_in_rows();
        let place = if shown == Shown::First { first } else { last };
        self.reveal(Range::new(place, place), Reveal::Near, room, true);
    }

    fn reveal_across(&mut self, pieces: Vec<Range>, room: Room, before: i64) {
        let after = self.pane.down().position();
        self.reveal = Some(RevealAcross {
            pieces,
            by_mouse: room == Room::Nothing,
            across: self.pane.across().position(),
            down: (before.min(after), before.max(after)),
        });
    }

    pub(super) fn forget_reveal(&mut self) {
        self.reveal = None;
    }

    /// Forgets what only the view of a text that is gone knew.
    pub(super) fn forget_text(&mut self) {
        self.forget_reveal();
        self.ruler_cursor = None;
        self.scrolled.pixels("width", 0);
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
        self.draw_cursors(&view)?;
        self.draw_ruler(colors);
        self.place(&view)?;
        self.draw_sticky()?;
        let size = |axis: Axis| (axis.size(), axis.content());
        let scrolls = Some([size(self.pane.across()), size(self.pane.down())]);
        let has_new_size = self.scrolls != scrolls;
        let height = |of: Option<[(i64, i64); 2]>| of.map(|[_, down]| down);
        let has_new_height = height(self.scrolls) != height(scrolls);
        self.scrolls = scrolls;
        Ok(Drawn {
            widths_are_open,
            has_new_size,
            has_new_height,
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
        let contents = self
            .texts
            .iter()
            .zip(&view.tops)
            .map(|(text, top)| RowContent {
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
        match reveal.stage(self.pane.scroll_position(), view) {
            Stage::Over => {}
            Stage::Waiting => self.reveal = Some(reveal),
            Stage::Ready => {
                let mut reader = self.reader();
                let measure = |row, from, to| reader.pieces(row, from, to);
                if let Some(edges) = reveal.edges(measure) {
                    let room = room(self.side);
                    self.pane.reveal_edges(&reveal, edges, room);
                }
            }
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
            &self.missed,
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
            &self.missed,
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
        for gone in self
            .glyph_signs
            .drain(signs.len().min(self.glyph_signs.len())..)
        {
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
        let placed = self.zones_in_view().into_iter();
        let shown = placed.filter_map(|placed| Some((self.zone_index(placed.zone.id)?, placed)));
        let seen: Vec<(usize, PlacedZone)> = shown
            .filter(|(index, _)| !self.view_zones[*index].is_hidden)
            .collect();
        let new = seen.iter().map(|(_, placed)| placed.zone.id).collect();
        for gone in std::mem::replace(&mut self.seen_zones, new) {
            if !self.seen_zones.contains(&gone)
                && let Some(zone) = self.zone_mut(gone)
            {
                (zone.is_seen, zone.drawn_at) = (false, 0);
                if let Some(nodes) = &mut zone.nodes {
                    nodes.place(None, true);
                }
            }
        }
        for (index, PlacedZone { zone: placed, top }) in &seen {
            let top = top - view.shift;
            let zone = &mut self.view_zones[*index];
            let was_seen = std::mem::replace(&mut zone.is_seen, true);
            zone.drawn_at = top;
            if let Some(nodes) = &mut zone.nodes {
                nodes.place(Some((top, placed.height)), was_seen);
            }
        }
        if !seen.is_empty() {
            self.zones
                .pixels("width", self.pane.across().content().max(sizes.content));
            self.margin_zones.pixels("width", sizes.margin);
        }
    }

    pub(super) fn cursor_places(&self) -> &[(Position, f64, f64)] {
        &self.cursors_at
    }

    /// Has as many cursors in the page as there are: `_onCursorPositionChanged`.
    fn need_cursors(&mut self) -> Result<(), Error> {
        let count = self.pane.cursors().count() - 1;
        for gone in self.others.drain(..self.others.len().saturating_sub(count)) {
            gone.element.remove();
        }
        if self.drawn_cursors != *self.pane.cursors() {
            self.drawn_cursors = self.pane.cursors().clone();
            self.ruler_cursor = None;
            self.old_others = self.others.len();
        }
        while self.others.len() < count {
            // Each new one stands right after the main one.
            let next = self.others.last();
            let mut cursor = Node::new("div", "")?;
            self.font.apply(&mut cursor);
            cursor.pixels("height", ROW_HEIGHT);
            self.cursors.add_before(&cursor, next)?;
            self.others.push(cursor);
        }
        if self.is_focused {
            self.old_others = self.others.len();
        }
        let main = if count > 0 { "cursor-primary" } else { "" };
        self.cursor
            .class(&format!("cursor {main} monaco-mouse-cursor-text "));
        Ok(())
    }

    fn draw_cursors(&mut self, view: &VisibleRows) -> Result<(), Error> {
        self.need_cursors()?;
        let is_selected = !self.pane.selection().range().is_empty();
        let selected = if is_selected { " has-selection" } else { "" };
        self.cursors.class(&format!(
            "cursors-layer{selected} cursor-line-style cursor-solid"
        ));
        let place = self.pane.cursor_in_rows();
        let measured = self.measure_cursor(view, place);
        let note =
            |place, cursor: DrawnCursor| (place, cursor.left, as_float(cursor.top + view.shift));
        self.cursors_at.clear();
        self.cursors_at
            .extend(measured.map(|cursor| note(place, cursor)));
        let is_focused = self.is_focused;
        show_cursor(&mut self.cursor, measured, is_focused);
        if !self.others.is_empty() {
            let places: Vec<Position> = self
                .pane
                .cursors()
                .iter()
                .skip(1)
                .map(|cursor| cursor.selection_in_rows().cursor)
                .collect();
            let measured: Vec<_> = places
                .iter()
                .map(|place| self.measure_cursor(view, *place))
                .collect();
            let seen = places.iter().zip(&measured);
            self.cursors_at
                .extend(seen.filter_map(|(place, cursor)| Some(note(*place, (*cursor)?))));
            for (index, (cursor, measured)) in self.others.iter_mut().zip(measured).enumerate() {
                cursor.class("cursor cursor-secondary monaco-mouse-cursor-text ");
                // Without the focus the original hides the ones it has, and then makes the new ones. Kept.
                show_cursor(cursor, measured, is_focused || index >= self.old_others);
            }
        }
        Ok(())
    }

    /// Where a cursor is to be drawn. Nothing when it is out of view.
    fn measure_cursor(&self, view: &VisibleRows, place: Position) -> Option<DrawnCursor> {
        let at = place
            .line
            .checked_sub(view.first)
            .and_then(|index| view.tops.get(index));
        let top = *at?;
        let measured = self
            .reader()
            .pieces(place.line, place.column, place.column)?;
        // On a whole pixel, as the original's `HorizontalPosition` is.
        let left = measured.pieces.first()?.left.round();
        if measured.is_past_end {
            return None;
        }
        // Two pixels, or as many whole ones of the screen as fit into them: `computeScreenAwareSize`.
        let ratio = window().map_or(1.0, |window| window.device_pixel_ratio());
        let width = (ratio * 2.0).floor().max(1.0) / ratio;
        // It stands a bit between the characters.
        let padding = if width >= 2.0 && left >= 1.0 {
            1.0
        } else {
            0.0
        };
        Some(DrawnCursor {
            top,
            left: left - padding,
            padding,
            width,
        })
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
                let is_whole = color == RulerColor::Previewed;
                let width = if is_whole {
                    width
                } else {
                    (width / 2.0).floor()
                };
                self.ruler.fill(name, &marks, 1.0, width);
            }
        }
        let cursors = self.pane.cursors().iter();
        let marks = ruler.cursors(
            cursors
                .map(|cursor| cursor.selection_in_rows().cursor.line)
                .collect(),
        );
        // In another theme they keep their color until one moves. Kept.
        let color = &*self
            .ruler_cursor
            .get_or_insert_with(|| colors.cursor.clone());
        self.ruler.fill(color, &marks, 1.0, width);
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
        // Of a text that is narrower than its margin the original sets a width below zero, which the browser refuses. So
        // the one of before stays, and the bar down is out of sight. Kept.
        if sizes.width >= sizes.margin {
            self.scrolled.pixels("width", sizes.content);
        }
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
