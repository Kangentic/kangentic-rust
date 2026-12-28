//! The scripts that draw annotations into the page, so they scroll with it and stand in every capture of it.
//!
//! They stay JavaScript, because the page runs them, and are the original's letter for letter.
//! `scripts/annotation-layer.js` puts the layer into a page that has none, with the rules for where a badge goes
//! (`annotation-layout.ts`) inside it. Every call carries that, so a page that loaded again since is fixed by the
//! call itself.
//!
//! The pane holds the state and hands it over whole. A press in the page never reaches the pane, so a click on a
//! badge comes back as the answer of [`next_badge_click`], which waits for as long as it takes.

use indexmap::IndexMap;
use kangentic_shared_types::{BrowserAnnotationStroke, Number};
use serde::{Deserialize, Serialize};

const LAYER_SOURCE: &str = concat!("\n", include_str!("../scripts/annotation-layer.js"));

/// An item as the layer draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AnnotationLayerItem {
    Element {
        id: String,
        kind: ElementKind,
        selector: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        role: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        tag: String,
        #[serde(rename = "testId", skip_serializing_if = "Option::is_none")]
        test_id: Option<String>,
    },
    Drawing {
        id: String,
        kind: DrawingKind,
        strokes: Vec<BrowserAnnotationStroke>,
    },
}

/// Written as `element`, after the id. A derived tag would come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ElementKind {
    #[serde(rename = "element")]
    Element,
}

/// Written as `drawing`, after the id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrawingKind {
    #[serde(rename = "drawing")]
    Drawing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Emphasis {
    /// The active annotation.
    Strong,
    Faded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnotationLayerAnnotation {
    pub number: usize,
    pub emphasis: Emphasis,
    pub items: Vec<AnnotationLayerItem>,
}

/// What the pointer is over in the pane's list. It is drawn stronger, without sending the marks again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationLayerHover {
    /// The number of a row under the pointer, drawn as strong as the active one.
    pub hovered_number: Option<usize>,
    /// An item under the pointer in the item list. It shows, and the rest dim.
    pub hovered_item_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnnotationLayerRect {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

/// The fields stand in the order the original writes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationLayerState {
    pub hidden: bool,
    pub annotations: Vec<AnnotationLayerAnnotation>,
    #[serde(flatten)]
    pub hover: AnnotationLayerHover,
    /// The floating bar in the window's pixels, which the badges of drawings keep clear of.
    pub bar_rect: Option<AnnotationLayerRect>,
}

/// What the layer answers after it drew.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationLayerStatus {
    pub scroll_x: Number,
    pub scroll_y: Number,
    pub width: Number,
    pub height: Number,
    pub url: String,
    pub items: IndexMap<String, AnnotationLayerItemStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationLayerItemStatus {
    pub on_page: bool,
    pub in_viewport: bool,
}

fn layer_call(expression: &str) -> String {
    format!("{LAYER_SOURCE}\nwindow.__kangenticAnnotations.{expression};")
}

/// `JSON.stringify(value)`. What is written here always has a JSON form, so it is never empty.
fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

#[must_use]
pub fn render_annotation_layer_script(state: &AnnotationLayerState) -> String {
    layer_call(&format!("render({})", json(state)))
}

/// Draws what is there again for a pointer that moved in the list. It puts no layer into the page and carries no
/// marks: a page without a layer has nothing to draw again.
#[must_use]
pub fn hover_annotation_layer_script(hover: &AnnotationLayerHover) -> String {
    format!(
        "window.__kangenticAnnotations && window.__kangenticAnnotations.hover({});",
        json(hover)
    )
}

/// `ANNOTATION_LAYER_SCROLL_SCRIPT`: how far the page is scrolled.
#[must_use]
pub fn scroll() -> String {
    layer_call("scroll()")
}

/// `ANNOTATION_LAYER_NEXT_BADGE_CLICK_SCRIPT`: answers once a badge is clicked, or with `null` once cancelled.
#[must_use]
pub fn next_badge_click() -> String {
    layer_call("nextBadgeClick()")
}

/// `ANNOTATION_LAYER_CANCEL_BADGE_WAIT_SCRIPT`
#[must_use]
pub fn cancel_badge_wait() -> String {
    layer_call("cancelBadgeWait()")
}

/// `ANNOTATION_LAYER_CLEAR_SCRIPT`
#[must_use]
pub fn clear() -> String {
    layer_call("clear()")
}

/// `ANNOTATION_LAYER_AFTER_PAINT_SCRIPT`: answers once the last drawing is on the screen.
#[must_use]
pub fn after_paint() -> String {
    layer_call("afterPaint()")
}
