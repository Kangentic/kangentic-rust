//! Reads what the view sends, keeping only what is well formed.

use kangentic_shared_content::artifacts::viewer_protocol::{
    VIEWER_MAX_STROKE_POINTS, VIEWER_MAX_STROKES, ViewerInsets, ViewerMark, ViewerPoint,
    ViewerPressedTool, ViewerZoomKey,
};
use kangentic_shared_content::keybindings::combo_match::{ComboKeyState, key_state_matches_combo};
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_types::{StringEnum, ViewerRect, ViewerVersionRef, ViewerVersionRefOriginal};

use super::{Page, Viewer};
use crate::js;
use crate::loose::Loose;
use crate::mark_math::{point_at, rect_at};
use crate::view_math::no_insets;

const MAX_LABEL_LENGTH: usize = 60;
const MAX_INSET: f64 = 400.0;
const MAX_MARKS: usize = 200;
const MAX_MARK_RECTS: usize = 20;
const MAX_COMBO_LENGTH: usize = 40;
const MAX_COLOR_LENGTH: usize = 80;

/// The text the page draws, until the view sends the reader's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Labels {
    pub play: String,
    pub fit: String,
    pub original: String,
    pub copy: String,
    pub wireframe: String,
    pub open: String,
    pub resolved: String,
    pub play_tip: String,
    pub leave_tip: String,
    pub fit_tip: String,
}

impl Default for Labels {
    fn default() -> Self {
        Self {
            play: "Play".into(),
            fit: "Fit".into(),
            original: "Original".into(),
            copy: "Copy".into(),
            wireframe: "Wireframe".into(),
            open: "Open".into(),
            resolved: "Resolved".into(),
            play_tip: "Click and type in this board".into(),
            leave_tip: "Leave this board".into(),
            fit_tip: "Zoom to this board".into(),
        }
    }
}

impl Labels {
    pub fn take(&mut self, value: &Loose) {
        let slots = [
            ("play", &mut self.play),
            ("fit", &mut self.fit),
            ("original", &mut self.original),
            ("copy", &mut self.copy),
            ("wireframe", &mut self.wireframe),
            ("open", &mut self.open),
            ("resolved", &mut self.resolved),
            ("playTip", &mut self.play_tip),
            ("leaveTip", &mut self.leave_tip),
            ("fitTip", &mut self.fit_tip),
        ];
        for (key, slot) in slots {
            let is_label =
                |label: &&str| !trim(label).is_empty() && length(label) <= MAX_LABEL_LENGTH;
            if let Some(label) = value.get(key).as_text().filter(is_label) {
                *slot = label.to_owned();
            }
        }
    }
}

/// The shortcuts a key on the canvas is matched against.
#[derive(Debug, Clone, Default)]
pub(super) struct ToolKeys {
    tools: Vec<(ViewerPressedTool, String)>,
    zooms: Vec<(ViewerZoomKey, String)>,
    toggle_view: Option<String>,
    is_mac: bool,
}

fn combo(value: &Loose) -> Option<String> {
    let is_combo = |text: &&str| (1..=MAX_COMBO_LENGTH).contains(&length(text));
    value.as_text().filter(is_combo).map(str::to_owned)
}

fn combos<Name: StringEnum + Copy>(value: &Loose, names: &[Name]) -> Vec<(Name, String)> {
    let bound = |name: &Name| Some((*name, combo(value.get(name.as_str()))?));
    names.iter().filter_map(bound).collect()
}

impl ToolKeys {
    /// `None` for a value without combos, which changes nothing.
    pub fn take(value: &Loose) -> Option<Self> {
        let tools = value.get("combos");
        tools.is_record().then(|| Self {
            tools: combos(tools, ViewerPressedTool::ALL),
            zooms: combos(value.get("zoom"), ViewerZoomKey::ALL),
            toggle_view: combo(value.get("toggleView")),
            is_mac: value.get("isMac").is_true(),
        })
    }

    fn pressed<Name: Copy>(&self, bound: &[(Name, String)], keys: &ComboKeyState) -> Option<Name> {
        let matches =
            |(_, combo): &&(Name, String)| key_state_matches_combo(keys, combo, self.is_mac);
        bound.iter().find(matches).map(|(name, _)| *name)
    }

    pub fn tool(&self, keys: &ComboKeyState) -> Option<ViewerPressedTool> {
        self.pressed(&self.tools, keys)
    }

    pub fn zoom(&self, keys: &ComboKeyState) -> Option<ViewerZoomKey> {
        self.pressed(&self.zooms, keys)
    }

    pub fn is_toggle_view(&self, keys: &ComboKeyState) -> bool {
        let matches = |combo: &String| key_state_matches_combo(keys, combo, self.is_mac);
        self.toggle_view.as_ref().is_some_and(matches)
    }
}

/// A value of a union, by its text.
pub(super) fn known<Name: StringEnum>(value: &Loose) -> Option<Name> {
    Name::from_text(value.as_text()?)
}

/// A place in a list. A number below zero is none.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a number too large for a place becomes the largest one, which is no place either"
)]
pub(super) fn index_of(number: f64) -> Option<usize> {
    (number >= 0.0).then_some(number as usize)
}

pub(super) fn version_ref(value: &Loose) -> Option<ViewerVersionRef> {
    if value.as_text() == Some("original") {
        return Some(ViewerVersionRef::Original(
            ViewerVersionRefOriginal::Original,
        ));
    }
    let number = value.as_integer().filter(|number| *number >= 1.0)?;
    Some(ViewerVersionRef::Number(number.into()))
}

pub(super) fn insets(value: &Loose) -> ViewerInsets {
    if !value.is_record() {
        return no_insets();
    }
    let side = |key: &str| {
        let size = value.get(key).as_finite().unwrap_or(0.0);
        js::min(MAX_INSET, js::max(0.0, size)).into()
    };
    ViewerInsets {
        top: side("top"),
        bottom: side("bottom"),
    }
}

fn mark_rect(value: &Loose) -> Option<ViewerRect> {
    let part = |key: &str| value.get(key).as_finite();
    Some(rect_at(
        part("x")?,
        part("y")?,
        part("width")?,
        part("height")?,
    ))
}

fn stroke(points: &[Loose]) -> Vec<ViewerPoint> {
    let point = |value: &Loose| {
        Some(point_at(
            value.get("x").as_finite()?,
            value.get("y").as_finite()?,
        ))
    };
    let kept = points.iter().take(VIEWER_MAX_STROKE_POINTS);
    kept.filter_map(point).collect()
}

fn mark(value: &Loose) -> Option<ViewerMark> {
    let rects = value.get("rects").as_list();
    let strokes = value.get("strokes").as_list();
    Some(ViewerMark {
        number: value.get("number").as_integer()?.into(),
        board: value.get("board").as_integer()?.into(),
        rects: rects.map(|rects| {
            let kept = rects.iter().take(MAX_MARK_RECTS);
            kept.filter_map(mark_rect).collect()
        }),
        strokes: strokes.map(|strokes| {
            let kept = strokes.iter().take(VIEWER_MAX_STROKES);
            kept.filter_map(Loose::as_list).map(stroke).collect()
        }),
        pending: value.get("pending").is_true().then_some(true),
    })
}

pub(super) fn take_marks(value: &Loose) -> Vec<ViewerMark> {
    let marks = value.as_list().unwrap_or_default();
    marks.iter().take(MAX_MARKS).filter_map(mark).collect()
}

impl<P: Page> Viewer<P> {
    /// A text the browser reads as a color.
    pub(super) fn color<'value>(&self, value: &'value Loose) -> Option<&'value str> {
        let is_color =
            |text: &&str| length(text) <= MAX_COLOR_LENGTH && self.page.supports_color(text);
        value.as_text().filter(is_color)
    }

    pub(super) fn set_theme(&mut self, theme: &Loose, colors: &Loose) {
        let theme = match theme.as_text() {
            Some("light") => "light",
            _ => "dark",
        };
        self.page.set_attribute(&self.root, "data-theme", theme);
        for (property, key) in [
            ("--viewer-background", "background"),
            ("--viewer-dot", "dot"),
            ("--viewer-muted", "muted"),
            ("--viewer-border", "border"),
            ("--viewer-working", "accent"),
        ] {
            if let Some(color) = self.color(colors.get(key)) {
                self.page.set_style(&self.root, property, color);
            }
        }
    }

    pub(super) fn hear_motion(&mut self, motion_off: &Loose) {
        if let Some(off) = motion_off.as_bool() {
            self.reduce_motion = off;
        }
    }
}
