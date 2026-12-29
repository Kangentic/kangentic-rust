//! The elements a terminal is made of, and their styles.
//!
//! Follows `open` in `CoreBrowserTerminal.ts`, `css/xterm.css` and `scrollableElement.ts` of xterm.js.
//! Copyright (c) 2014 The xterm.js authors. MIT License.

use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlElement, HtmlTextAreaElement};

use super::Error;
use crate::draw::color::Colors;
use crate::input::compose::TextBox;

/// The classes of a scrollbar that is not shown.
pub(super) const NO_BAR: &str = "xterm-invisible xterm-scrollbar xterm-vertical";

const STYLE: &str = "
.xterm { cursor: text; position: relative; user-select: none; -webkit-user-select: none; }
.xterm.focus, .xterm:focus { outline: none; }
.xterm .xterm-helpers { position: absolute; top: 0; z-index: 5; }
.xterm .xterm-helper-textarea { padding: 0; border: 0; margin: 0; position: absolute; opacity: 0;
  left: -9999em; top: 0; width: 0; height: 0; z-index: -5; white-space: nowrap; overflow: hidden; resize: none; }
.xterm .composition-view { background: #000; color: #FFF; display: none; position: absolute;
  white-space: nowrap; z-index: 1; }
.xterm .composition-view.active { display: block; }
.xterm .xterm-viewport { overflow-y: scroll; cursor: default; position: absolute; right: 0; left: 0; top: 0;
  bottom: 0; }
.xterm .xterm-screen { position: relative; }
.xterm .xterm-screen canvas { position: absolute; left: 0; top: 0; }
.xterm.enable-mouse-events { cursor: default; }
.xterm .xterm-cursor-pointer { cursor: pointer; }
.xterm.column-select.focus { cursor: crosshair; }
.xterm .xterm-scrollable-element > .xterm-scrollbar { cursor: default; }
.xterm .xterm-scrollable-element > .xterm-visible { opacity: 1; background: rgba(0,0,0,0);
  transition: opacity 100ms linear; z-index: 11; }
.xterm .xterm-scrollable-element > .xterm-invisible { opacity: 0; pointer-events: none; }
.xterm .xterm-scrollable-element > .xterm-invisible.xterm-fade { transition: opacity 800ms linear; }
";

pub(super) struct Elements {
    pub root: HtmlElement,
    pub viewport: HtmlElement,
    pub scrollable: HtmlElement,
    pub screen: HtmlElement,
    pub text_box: HtmlTextAreaElement,
    pub composition: HtmlElement,
    pub bar: HtmlElement,
    pub slider: HtmlElement,
    style: HtmlElement,
}

fn element(document: &Document, name: &str, class: &str) -> Result<HtmlElement, Error> {
    let element: HtmlElement = document
        .create_element(name)?
        .dyn_into()
        .map_err(|_| Error::Missing("element"))?;
    element.set_class_name(class);
    Ok(element)
}

pub(super) fn set_style(element: &HtmlElement, values: &[(&str, &str)]) {
    let style = element.style();
    for (name, value) in values {
        // A value the browser cannot read leaves the old one.
        style.set_property(name, value).ok();
    }
}

pub(super) fn pixels(value: f64) -> String {
    format!("{value}px")
}

impl Elements {
    pub(super) fn new(document: &Document) -> Result<Self, Error> {
        let root = element(document, "div", "terminal xterm")?;
        root.set_dir("ltr");
        let viewport = element(document, "div", "xterm-viewport")?;
        let scrollable = element(document, "div", "xterm-scrollable-element ")?;
        scrollable.set_attribute("role", "presentation")?;
        let screen = element(document, "div", "xterm-screen")?;
        let helpers = element(document, "div", "xterm-helpers")?;
        let text_box: HtmlTextAreaElement = element(document, "textarea", "xterm-helper-textarea")?
            .dyn_into()
            .map_err(|_| Error::Missing("text box"))?;
        for (name, value) in [
            ("aria-label", "Terminal input"),
            ("aria-multiline", "false"),
            ("autocomplete", "off"),
            ("autocorrect", "off"),
            ("autocapitalize", "off"),
            ("spellcheck", "false"),
        ] {
            text_box.set_attribute(name, value)?;
        }
        text_box.set_tab_index(0);
        let composition = element(document, "div", "composition-view")?;
        let bar = element(document, "div", NO_BAR)?;
        bar.set_attribute("role", "presentation")?;
        bar.set_attribute("aria-hidden", "true")?;
        let slider = element(document, "div", "xterm-slider")?;
        let style = element(document, "style", "")?;

        set_style(&scrollable, &[("position", "relative")]);
        set_style(
            &bar,
            &[
                ("position", "absolute"),
                ("width", "14px"),
                ("right", "0px"),
                ("top", "0px"),
            ],
        );
        set_style(
            &slider,
            &[
                ("position", "absolute"),
                ("left", "0px"),
                ("width", "14px"),
                ("contain", "strict"),
            ],
        );
        helpers.append_child(&text_box)?;
        helpers.append_child(&composition)?;
        screen.append_child(&helpers)?;
        bar.append_child(&slider)?;
        scrollable.append_child(&screen)?;
        scrollable.append_child(&bar)?;
        for child in [&style, &viewport, &scrollable] {
            root.append_child(child)?;
        }
        Ok(Self {
            root,
            viewport,
            scrollable,
            screen,
            text_box,
            composition,
            bar,
            slider,
            style,
        })
    }

    pub(super) fn set_colors(&self, colors: &Colors) {
        let background = colors.background.to_string();
        for element in [&self.root, &self.scrollable] {
            set_style(element, &[("background-color", &background)]);
        }
        let [rest, hover, active] = colors.slider;
        let slider = ".xterm .xterm-scrollable-element > .xterm-scrollbar > .xterm-slider";
        self.style.set_text_content(Some(&format!(
            "{STYLE}{slider} {{ background: {rest}; }}\n{slider}:hover {{ background: {hover}; }}\n\
             {slider}.xterm-active {{ background: {active}; }}\n"
        )));
    }

    pub(super) fn text(&self) -> TextBox {
        let text: Vec<u16> = self.text_box.value().encode_utf16().collect();
        let end = text.len() as u32;
        let start = self.text_box.selection_start().ok().flatten();
        let start = start.unwrap_or(end) as usize;
        TextBox {
            start,
            end: (self.text_box.selection_end().ok().flatten()).map_or(start, |end| end as usize),
            text,
        }
    }
}
