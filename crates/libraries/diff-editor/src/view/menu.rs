//! The menu beside deleted lines. A port of what `menu.js`, `actionbar.js`, `contextview.js` and
//! `inlineDiffDeletedCodeMargin.js` do for it.

use super::copied::System;
use super::pane::ROW_HEIGHT;
use super::scroll::{round, whole};
use super::text::Text;
use super::wrap::as_float;
use crate::ranges::{Change, Position, Range};

const UP: u32 = 38;
const DOWN: u32 = 40;
const HOME: u32 = 36;
const END: u32 = 35;
const PAGE_UP: u32 = 33;
const PAGE_DOWN: u32 = 34;
const ENTER: u32 = 13;
const SPACE: u32 = 32;
const ESCAPE: u32 = 27;
const TAB: u32 = 9;
/// What is kept free below a menu.
const FREE_BELOW: f64 = 35.0;
const LOWEST: f64 = 10.0;
/// How far a place can be from a whole pixel of the screen and still count as on it.
const NEAR_PIXEL: f64 = 1.05 / 64.0;
const USUAL_COLOR: &str = "var(--vscode-menu-foreground)";
const FOCUSED_COLOR: &str = "var(--vscode-list-hoverForeground)";

/// What the menu opens at when the mouse pressed a sign that ends there: its top, left, width and height.
#[must_use]
pub fn anchor_below(sign: f64, mouse: f64) -> [f64; 4] {
    [sign + as_float(BELOW_SIGN), mouse, 1.0, 2.0]
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// Nothing, so it is for what the menu is in.
    Nothing,
    Handled,
    Chosen(usize),
    Closed,
}

/// The looks of one line, which change while the menu is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowLook {
    pub class: String,
    pub tab_index: &'static str,
    pub style: String,
    pub check_style: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// What each line says.
    items: Vec<String>,
    focused: Option<usize>,
    /// The one that looks focused. With one line the two can differ, see [`Self::go_to_end`].
    drawn: Option<usize>,
    /// The one that Tab can get to.
    stops: Vec<bool>,
    pressed: Option<usize>,
    by_keys: Option<bool>,
}

impl Menu {
    #[must_use]
    pub fn new(items: Vec<String>) -> Self {
        let stops = (0..items.len()).map(|index| index == 0).collect();
        let mut menu = Self {
            items,
            stops,
            ..Self::default()
        };
        menu.focus(Some(0));
        menu
    }

    /// The line that has the focus. Without one the whole list has it.
    #[must_use]
    pub fn holder(&self) -> Option<usize> {
        self.drawn
    }

    fn focus(&mut self, index: Option<usize>) {
        self.focused = index;
        if let Some(old) = self.drawn.filter(|old| Some(*old) != index) {
            self.stops[old] = false;
        }
        if let Some(new) = index {
            self.stops[new] = true;
        }
        self.drawn = index;
    }

    fn step(&mut self, by: usize, from_nothing: usize) -> bool {
        let count = self.items.len();
        if self.focused.is_some() && count <= 1 {
            return false;
        }
        let from = self.focused.unwrap_or(from_nothing);
        self.focus(Some((from + by) % count.max(1)));
        true
    }

    /// Goes to the first or the last line. Of only one the original notes that it has the focus, and neither shows it
    /// nor says that the key did something. The Enter key chooses it then. Kept.
    fn go_to_end(&mut self, is_last: bool) -> bool {
        let last = self.items.len().saturating_sub(1);
        self.focused = Some(if is_last { 0 } else { last });
        self.step(if is_last { last } else { 1 }, 0)
    }

    /// Does what a key means. `is_plain` says that no other key is held.
    pub fn press_key(&mut self, code: u32, is_plain: bool, system: System) -> Pressed {
        self.by_keys = Some(true);
        if !is_plain {
            return Pressed::Nothing;
        }
        let last = self.items.len().saturating_sub(1);
        let on_linux = system == System::Linux;
        let is_handled = match code {
            UP => self.step(last, 0),
            DOWN => self.step(1, last),
            HOME => self.go_to_end(false),
            END => self.go_to_end(true),
            ESCAPE => return Pressed::Closed,
            ENTER => return self.focused.map_or(Pressed::Handled, Pressed::Chosen),
            SPACE if system != System::Windows => {
                return self.focused.map_or(Pressed::Handled, Pressed::Chosen);
            }
            TAB => true,
            _ => false,
        };
        // On Linux a second listener hears what the first one did nothing with.
        let is_first = code == PAGE_UP || code == HOME;
        if on_linux && !is_handled && (is_first || code == PAGE_DOWN || code == END) {
            self.go_to_end(!is_first);
            return Pressed::Handled;
        }
        if is_handled {
            Pressed::Handled
        } else {
            Pressed::Nothing
        }
    }

    /// Hears that the mouse moved on a line. Returns whether another one has the focus now.
    pub fn move_over(&mut self, index: usize) -> bool {
        self.by_keys = Some(false);
        let is_new = self.focused != Some(index);
        if is_new {
            self.focus(Some(index));
        }
        is_new
    }

    /// Hears that the mouse left the list.
    pub fn leave(&mut self) {
        self.focus(None);
    }

    /// Hears that a button of the mouse went down on a line.
    pub fn press(&mut self, index: usize, is_main: bool) {
        self.by_keys = Some(false);
        if is_main {
            self.pressed = Some(index);
        }
    }

    pub fn release(&mut self) {
        self.pressed = None;
    }

    #[must_use]
    pub fn class(&self) -> &'static str {
        match self.by_keys {
            None => "monaco-menu",
            Some(true) => "monaco-menu keyboard-navigation",
            Some(false) => "monaco-menu mouse-navigation",
        }
    }

    #[must_use]
    pub fn look(&self, index: usize) -> RowLook {
        let is_focused = self.drawn == Some(index);
        let mut class = "action-item".to_owned();
        if is_focused {
            class.push_str(" focused");
        }
        if self.pressed == Some(index) {
            class.push_str(" active");
        }
        let color = if is_focused {
            FOCUSED_COLOR
        } else {
            USUAL_COLOR
        };
        let mut style = format!("color: {color};");
        if is_focused {
            style.push_str(
                " background-color: var(--vscode-list-hoverBackground); \
                 outline: 1px solid var(--vscode-menu-selectionBorder); outline-offset: -1px;",
            );
        }
        RowLook {
            class,
            tab_index: if self.stops[index] { "0" } else { "-1" },
            style,
            check_style: format!("color: {color};"),
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.items.len()
    }

    fn row_markup(&self, index: usize) -> String {
        let RowLook {
            class,
            tab_index,
            style,
            check_style,
        } = self.look(index);
        let label = &self.items[index];
        let (place, count) = (index + 1, self.items.len());
        format!(
            "<li class=\"{class}\" role=\"presentation\" tabindex=\"{tab_index}\"><a aria-checked=\"\" \
             aria-posinset=\"{place}\" aria-setsize=\"{count}\" class=\"action-menu-item\" role=\"menuitem\" \
             style=\"{style}\" tabindex=\"0\"><span class=\"menu-item-check codicon codicon-menu-selection\" \
             role=\"none\" style=\"{check_style}\"></span><span aria-label=\"{label}\" class=\"action-label\">\
             {label}</span><span class=\"keybinding\"></span></a></li>"
        )
    }

    /// What the element of a menu has in it. No label of one has a sign that markup needs.
    #[must_use]
    pub fn markup(&self, highest: f64) -> String {
        let rows: String = (0..self.items.len())
            .map(|index| self.row_markup(index))
            .collect();
        format!(
            "<div class=\"monaco-scrollable-element \" role=\"presentation\" style=\"overflow: hidden; \
             border-radius: var(--vscode-cornerRadius-large); color: var(--vscode-menu-foreground); \
             background-color: var(--vscode-menu-background);\"><div class=\"{}\" role=\"presentation\" \
             style=\"overflow: hidden; max-height: {highest}px;\"><div class=\"monaco-action-bar vertical\">\
             <ul class=\"actions-container\" role=\"menu\" tabindex=\"0\">{rows}</ul></div></div></div>",
            self.class()
        )
    }
}

/// How high a menu can be that starts this far down a window.
#[must_use]
pub fn highest(window_height: f64, top: f64) -> f64 {
    (window_height - top - FREE_BELOW).max(LOWEST)
}

/// What the menu beside the deleted lines of a change has, with the pointer on one of these lines.
#[must_use]
pub fn deleted_items(change: &Change, line: usize) -> Vec<String> {
    let what = if change.modified.is_empty() {
        "deleted"
    } else {
        "changed"
    };
    if change.original.len() <= 1 {
        return vec![format!("Copy {what} line")];
    }
    vec![
        format!("Copy {what} lines"),
        format!("Copy {what} line ({line})"),
    ]
}

/// What one of these copies.
#[must_use]
pub fn deleted_copy(original: &Text, change: &Change, line: usize, index: usize) -> String {
    let line_end = original.line_end();
    if index == 0 {
        let start = Position::new(change.original.start, 1);
        let range = original.valid_range(Range::new(start, Position::new(change.original.end, 1)));
        return original.between(range, line_end);
    }
    let units = original.line(line);
    if units.is_empty() {
        line_end.to_owned()
    } else {
        String::from_utf16_lossy(units)
    }
}

/// The class of the sign beside deleted lines.
pub const SIGN_CLASS: &str = "codicon codicon-light-bulb lightbulb-glyph";

/// The look of the sign, which has no height before it was shown.
#[must_use]
pub fn sign_style(is_shown: bool, top: Option<usize>) -> String {
    let seen = if is_shown { "visible" } else { "hidden" };
    let top = top.map(|top| format!(" top: {top}px;")).unwrap_or_default();
    format!(
        "position: absolute; right: 0px; visibility: {seen}; height: {ROW_HEIGHT}px; \
         line-height: {ROW_HEIGHT}px;{top}"
    )
}

/// How far below the sign its menu opens.
const BELOW_SIGN: usize = ROW_HEIGHT / 3;

/// Where the sign beside deleted lines goes, and which of the lines it is for, for a pointer this far down their zone.
/// `rows` says how many rows each line has.
#[must_use]
pub fn sign_place(down: f64, rows: &[usize]) -> (usize, usize) {
    let row = whole((down / as_float(ROW_HEIGHT)).floor());
    let row = usize::try_from(row).unwrap_or(0);
    let mut after = 0;
    let index = rows.iter().position(|count| {
        after += count;
        row < after
    });
    (row * ROW_HEIGHT, index.unwrap_or(row))
}

/// What a menu is opened at, along one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Anchor {
    start: f64,
    size: f64,
}

/// `layout`: after the anchor where there is room, or before it, or over it. The last tells which.
fn lay_out(room: f64, size: f64, after: f64, before: f64) -> (f64, bool) {
    if size <= room - after {
        (after, false)
    } else if size <= before {
        (before - size, true)
    } else {
        ((room - size).max(0.0), false)
    }
}

#[derive(Clone, Copy)]
enum Rounding {
    Nearest,
    NearestEnd,
    Start,
    End,
}

/// `getDevicePixelAlignmentOffset`
fn pixel_offset(position: f64, ratio: f64, rounding: Rounding, size: f64, end: Option<f64>) -> f64 {
    let tolerance = ratio.max(1.0) * NEAR_PIXEL;
    let device = position * ratio;
    let nearest = round(device);
    let target = match rounding {
        Rounding::NearestEnd if end.is_none() && (nearest - device).abs() <= tolerance => {
            return 0.0;
        }
        Rounding::NearestEnd => round(end.unwrap_or(position + size) * ratio) - round(size * ratio),
        Rounding::Start => (device + tolerance).floor(),
        Rounding::End => (device - tolerance).ceil(),
        Rounding::Nearest => nearest,
    };
    if (target - device).abs() <= tolerance {
        0.0
    } else {
        (target - device) / ratio
    }
}

/// `getViewDevicePixelAlignmentOffset`: the place of the edge at the anchor is on a whole pixel of the screen.
fn on_pixels(start: f64, (size, drawn): (f64, f64), anchor: Anchor, room: f64, ratio: f64) -> f64 {
    const NEAR: f64 = 0.01;
    let anchor_end = anchor.start + anchor.size;
    let is_before = start + size <= anchor.start + NEAR;
    let is_beside = is_before || start + NEAR >= anchor_end;
    let ends_with_anchor =
        (start + size - anchor_end).abs() <= NEAR && (start - anchor.start).abs() > NEAR;
    let first = if is_before || (!is_beside && ends_with_anchor) {
        Rounding::NearestEnd
    } else {
        Rounding::Nearest
    };
    let edge = if is_before { anchor.start } else { anchor_end };
    let end = ((start + size - edge).abs() <= NEAR).then_some(edge);
    let more = if is_beside {
        &[][..]
    } else {
        &[Rounding::Start, Rounding::End][..]
    };
    let fits = |offset: &f64| {
        (*offset >= 0.0 || start + offset >= -0.001)
            && (*offset <= 0.0 || start + drawn + offset <= room + 0.001)
    };
    let mut offsets = std::iter::once(&first)
        .chain(more)
        .map(|rounding| pixel_offset(start, ratio, *rounding, drawn, end));
    start + offsets.find(fits).unwrap_or(0.0)
}

/// Where a menu is put in a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub top: f64,
    pub left: f64,
    pub is_above: bool,
    pub ends_at_anchor: bool,
}

impl Placed {
    /// The two classes that tell where a menu is from its anchor.
    #[must_use]
    pub fn classes(&self) -> [&'static str; 2] {
        [
            if self.is_above { "top" } else { "bottom" },
            if self.ends_at_anchor { "right" } else { "left" },
        ]
    }
}

/// Finds the place of a menu for an anchor, given as its top, left, width and height: `doLayout`. The menu is `size` in
/// whole pixels, and `drawn` on the screen.
#[must_use]
pub fn place(
    room: (f64, f64),
    size: (f64, f64),
    drawn: (f64, f64),
    anchor: [f64; 4],
    ratio: f64,
) -> Placed {
    let [top, left, width, height] = anchor;
    let down = Anchor {
        start: top,
        size: height,
    };
    let across = Anchor {
        start: left,
        size: width,
    };
    let (own_top, is_above) = lay_out(room.1, size.1, top + height, top);
    let covers_anchor = own_top < top + height && top < own_top + size.1;
    let (after, before) = if covers_anchor {
        (left + width, left)
    } else {
        (left, left + width)
    };
    let (own_left, ends_at_anchor) = lay_out(room.0, size.0, after, before);
    Placed {
        top: on_pixels(own_top, (size.1, drawn.1), down, room.1, ratio),
        left: on_pixels(own_left, (size.0, drawn.0), across, room.0, ratio),
        is_above,
        ends_at_anchor,
    }
}
