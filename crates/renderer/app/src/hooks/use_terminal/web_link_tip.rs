//! Draws the tip of a terminal's link by hand, because a link is cells on a canvas and no element to wrap:
//! the page's half of `src/renderer/utils/terminal-links/link-tip.ts`.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use kangentic_terminal_view::web::Terminal;
use kangentic_ui_common::page::{self, Listener, target_node};
use kangentic_ui_utils_text::links::link_open::LinkTarget;
use kangentic_ui_utils_text::look::tooltip::{
    KEY_CHIP_CLASS, LABEL_TIP_ROW_CLASS, LABEL_TIP_TEXT_CLASS, STACK_TIP_HEAD_CLASS,
    STACK_TIP_ROW_KEYS_CLASS, STACK_TIP_ROWS_CLASS, STACK_TIP_RULE_CLASS, TIP_KEYS_CLASS, TipSide,
    TipSize, place_tip,
};
use kangentic_ui_utils_text::terminal::terminal_links::link_tip::{
    CellGrid, LinkTipRow, LinkTipShape, LinkTipView, ShownLinkTip, TerminalLinkTip,
};
use wasm_bindgen::{JsCast as _, JsValue};
use web_sys::{Document, Element, HtmlElement, KeyboardEvent};

/// The tip on the page, and what closes it.
struct Drawn {
    element: Element,
    _listeners: Vec<Listener>,
}

/// Where the tip of one terminal's links is drawn.
pub(super) struct WebLinkTip {
    terminal: Terminal,
    tip: RefCell<Weak<TerminalLinkTip>>,
    drawn: RefCell<Option<Drawn>>,
}

impl WebLinkTip {
    pub(super) const fn new(terminal: Terminal) -> Self {
        Self {
            terminal,
            tip: RefCell::new(Weak::new()),
            drawn: RefCell::new(None),
        }
    }

    /// Whom to tell that the tip has to close. Gives the listeners of the terminal itself.
    pub(super) fn follow(&self, tip: &Rc<TerminalLinkTip>) -> [Listener; 2] {
        self.tip.replace(Rc::downgrade(tip));
        ["mousedown", "wheel"].map(|name| {
            let tip = Rc::downgrade(tip);
            Listener::capture(self.terminal.root(), name, move |_| {
                if let Some(tip) = tip.upgrade() {
                    tip.close_cold();
                }
            })
        })
    }

    fn listen(&self) -> Vec<Listener> {
        let Some(window) = page::window() else {
            return Vec::new();
        };
        let close = {
            let tip = self.tip.borrow().clone();
            move || {
                if let Some(tip) = tip.upgrade() {
                    tip.close_shown();
                }
            }
        };
        let (by_key, by_scroll, by_size) = (close.clone(), close.clone(), close.clone());
        let terminal = self.terminal.root().clone();
        vec![
            Listener::capture(&window, "keydown", move |event| {
                let is_escape = event
                    .dyn_ref::<KeyboardEvent>()
                    .is_some_and(|event| event.key() == "Escape" && !event.is_composing());
                if is_escape {
                    by_key();
                }
            }),
            Listener::capture(&window, "scroll", move |event| {
                // The document holds the terminal too.
                if target_node(&event).is_some_and(|target| target.contains(Some(&terminal))) {
                    by_scroll();
                }
            }),
            Listener::bubble(&window, "resize", move |_| by_size()),
            Listener::bubble(&window, "blur", move |_| close()),
        ]
    }

    fn try_draw(&self, tip: &ShownLinkTip) -> Result<Element, JsValue> {
        let missing = || JsValue::from("the page has no document");
        let document = self.terminal.root().owner_document().ok_or_else(missing)?;
        let element = element_of(&document, tip)?;
        document
            .body()
            .ok_or_else(missing)?
            .append_child(&element)?;
        place(&element, tip)?;
        Ok(element.into())
    }
}

fn add(document: &Document, name: &str, class: &str) -> Result<Element, JsValue> {
    let element = document.create_element(name)?;
    if !class.is_empty() {
        element.set_class_name(class);
    }
    Ok(element)
}

const fn target_name(target: LinkTarget) -> &'static str {
    match target {
        LinkTarget::DefaultBrowser => "default-browser",
        LinkTarget::KangenticBrowser => "kangentic-browser",
    }
}

fn label_of(document: &Document, row: &LinkTipRow, class: &str) -> Result<Element, JsValue> {
    let label = add(document, "span", class)?;
    label.set_text_content(Some(&row.label));
    if let Some(target) = row.target {
        label.set_attribute("data-link-target", target_name(target))?;
    }
    Ok(label)
}

fn keys_of(document: &Document, row: &LinkTipRow, class: &str) -> Result<Element, JsValue> {
    let keys = add(document, "span", class)?;
    keys.set_attribute("data-tooltip-part", "keys")?;
    for key in &row.keys {
        let chip = add(document, "kbd", KEY_CHIP_CLASS)?;
        chip.set_text_content(Some(key));
        keys.append_child(&chip)?;
    }
    Ok(keys)
}

fn element_of(document: &Document, shown: &ShownLinkTip) -> Result<HtmlElement, JsValue> {
    let tip = add(document, "div", &shown.class_name)?;
    let shape = match shown.shape {
        LinkTipShape::Label => "label",
        LinkTipShape::Stack => "stack",
    };
    for (name, value) in [
        ("role", "tooltip"),
        ("data-tooltip", ""),
        ("data-testid", "terminal-link-tip"),
        ("data-shape", shape),
    ] {
        tip.set_attribute(name, value)?;
    }
    let (rows, label_class, keys_class) = match shown.shape {
        LinkTipShape::Label => (
            add(document, "span", LABEL_TIP_ROW_CLASS)?,
            LABEL_TIP_TEXT_CLASS,
            TIP_KEYS_CLASS,
        ),
        LinkTipShape::Stack => (
            add(document, "div", STACK_TIP_ROWS_CLASS)?,
            "",
            STACK_TIP_ROW_KEYS_CLASS,
        ),
    };
    if let Some(destination) = &shown.content.destination {
        let head = add(document, "div", STACK_TIP_HEAD_CLASS)?;
        head.set_attribute("data-tooltip-part", "destination")?;
        head.set_text_content(Some(destination));
        let rule = add(document, "div", STACK_TIP_RULE_CLASS)?;
        rule.set_attribute("aria-hidden", "true")?;
        tip.append_child(&head)?;
        tip.append_child(&rule)?;
    }
    for row in &shown.content.rows {
        let label = label_of(document, row, label_class)?;
        let keys = keys_of(document, row, keys_class)?;
        rows.append_child(&label)?;
        rows.append_child(&keys)?;
    }
    tip.append_child(&rows)?;
    Ok(tip.unchecked_into())
}

fn place(element: &HtmlElement, tip: &ShownLinkTip) -> Result<(), JsValue> {
    // Not its rectangle: a tip that fades in is drawn smaller at first.
    let size = TipSize {
        width: element.offset_width().into(),
        height: element.offset_height().into(),
    };
    let (width, height) = page::window_size();
    let place = place_tip(tip.anchor, size, TipSize { width, height }, false);
    let (side, origin) = match place.side {
        TipSide::Above => ("above", "bottom center"),
        TipSide::Below => ("below", "top center"),
        TipSide::Right => ("right", "top center"),
    };
    let style = element.style();
    style.set_property("left", &format!("{}px", place.left))?;
    style.set_property("top", &format!("{}px", place.top))?;
    style.set_property("transform-origin", origin)?;
    element.set_attribute("data-side", side)
}

impl LinkTipView for WebLinkTip {
    fn grid(&self) -> Option<CellGrid> {
        if !self.terminal.root().is_connected() {
            return None;
        }
        let rect = self.terminal.screen().get_bounding_client_rect();
        let (columns, rows) = self.terminal.size();
        let top = self.terminal.read(|content| content.buffer().display_top);
        CellGrid::of_screen(
            (rect.left(), rect.top()),
            (rect.width(), rect.height()),
            (u32::try_from(columns).ok()?, u32::try_from(rows).ok()?),
            u32::try_from(top).ok()?,
        )
    }

    fn draw(&self, tip: ShownLinkTip) {
        match self.try_draw(&tip) {
            Ok(element) => {
                let drawn = Drawn {
                    element,
                    _listeners: self.listen(),
                };
                self.drawn.replace(Some(drawn));
            }
            Err(error) => tracing::error!(?error, "the tip of a link could not be drawn"),
        }
    }

    fn remove(&self) {
        let drawn = self.drawn.take();
        if let Some(drawn) = drawn {
            drawn.element.remove();
        }
    }
}
