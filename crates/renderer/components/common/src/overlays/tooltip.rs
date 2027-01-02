//! The one tooltip of the app.
//!
//! ```ignore
//! Tooltip { label: t!("Close"), draw: move |tip: Vec<Attribute>| rsx! {
//!     button { "aria-label": t!("Close"), onclick: close, ..tip, Icon { icon: X } }
//! } }
//! ```
//!
//! `draw` draws the trigger and puts `..tip` on it. A trigger that is a component takes them as
//! `attributes: tip`, and then the tooltip cannot read its name: say it in `trigger_name`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::core::{
    AttributeValue, DynamicNode, TemplateAttribute, TemplateNode, queue_effect, schedule_update,
};
use dioxus::prelude::*;
use kangentic_ui_utils_board::input::keybindings::{format_combo, format_combo_segments};
use kangentic_ui_utils_text::input::rebind_state::RebindCapture;
use kangentic_ui_utils_text::look::tooltip::{
    CloseTip, KEY_CHIP_CLASS, LABEL_TIP_CLASS, LABEL_TIP_ROW_CLASS, LABEL_TIP_TEXT_CLASS,
    STACK_TIP_CLASS, STACK_TIP_DESTINATION_CLASS, STACK_TIP_FACTS_CLASS,
    STACK_TIP_FACTS_HEAD_CLASS, STACK_TIP_HEAD_CLASS, STACK_TIP_HEAD_WITH_ICON_CLASS,
    STACK_TIP_ROW_KEYS_CLASS, STACK_TIP_ROWS_CLASS, STACK_TIP_RULE_CLASS, STACK_TIP_TITLE_CLASS,
    TIP_BASE_CLASS, TIP_KEYS_CLASS, TOOLTIP_DWELL_MS, TipAnchor, TipSide, TipSize, TipSlot,
    place_tip, repeats_trigger_name, tip_description,
};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element as WebElement, HtmlElement};

use crate::outside::{use_effective_combo, use_outside};
use crate::overlays::portal::{Draw, Portal};
use crate::page::{self, ElementRef, Listener, SizeWatch, Timeout, WebEvent};
use crate::tab_focus::use_tab_focus;
use crate::window_wide;

/// The head of a rich tip.
#[derive(Debug, Clone, PartialEq)]
pub struct TooltipHeader {
    pub icon: Option<Element>,
    pub title: String,
}

/// One action of a stacked tip with its keys, or one fact with its mark.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TooltipRow {
    pub label: String,
    pub keys: Vec<String>,
    pub icon: Option<Element>,
    pub id: Option<String>,
}

const RICH_TIP_CLASS: &str = "w-max max-w-[calc(100vw-16px)] overflow-hidden border border-fg-muted bg-surface-raised text-fg";

/// Set on an event that an inner tooltip took, so the one around it leaves it alone.
const ANSWERED: &str = "tooltipAnswered";

/// How a tip came: after the pointer rested, or at once because another tip was just there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Cold,
    Warm,
}

/// What a tooltip remembers between events. None of it is drawn.
struct Tip {
    trigger: ElementRef,
    slot: Rc<TipSlot>,
    rebind: Rc<RebindCapture>,
    ///`None` while no tip shows. Only the layer reads it, so opening a tip draws its trigger again the first time alone,
    /// when the layer comes.
    shown: Signal<Option<Shown>>,
    /// Whether a tip was ever asked for. Until then there is no layer, because a board has thousands of tooltips and
    /// each part of one takes time when a project opens and again when it goes.
    has_layer: Cell<bool>,
    /// Draws the tooltip once more, with its layer.
    redraw: Arc<dyn Fn() + Send + Sync>,
    is_hovered: Cell<bool>,
    /// The pointer already started or opened this tip.
    is_armed: Cell<bool>,
    /// A press closed the tip, and it stays closed until the pointer leaves.
    is_hover_blocked: Cell<bool>,
    /// The focus that comes now belongs to a press.
    is_press_focus: Cell<bool>,
    is_focus_opened: Cell<bool>,
    is_enabled: Cell<bool>,
    dwell: RefCell<Option<Timeout>>,
    /// The `pointerup` and `pointercancel` of a press.
    release: RefCell<Vec<Listener>>,
    /// Everything the open tip listens to.
    open: RefCell<Vec<Listener>>,
    /// The wait until a scroll counts.
    scroll_counts: RefCell<Option<Timeout>>,
    watch: RefCell<Option<SizeWatch>>,
    close: RefCell<Option<CloseTip>>,
}

impl Tip {
    fn new(shown: Signal<Option<Shown>>) -> Rc<Self> {
        let tip = Rc::new(Self {
            trigger: ElementRef::default(),
            slot: window_wide::tip_slot(),
            rebind: window_wide::rebind_capture(),
            shown,
            has_layer: Cell::default(),
            redraw: schedule_update(),
            is_hovered: Cell::default(),
            is_armed: Cell::default(),
            is_hover_blocked: Cell::default(),
            is_press_focus: Cell::default(),
            is_focus_opened: Cell::default(),
            is_enabled: Cell::default(),
            dwell: RefCell::default(),
            release: RefCell::default(),
            open: RefCell::default(),
            scroll_counts: RefCell::default(),
            watch: RefCell::default(),
            close: RefCell::default(),
        });
        let weak = Rc::downgrade(&tip);
        *tip.close.borrow_mut() = Some(Rc::new(move || {
            if let Some(tip) = weak.upgrade() {
                tip.hide(true);
            }
        }));
        tip
    }

    fn clear_dwell(&self) {
        self.dwell.borrow_mut().take();
    }

    fn show(&self, how: Shown) {
        if self.shown.peek().is_some() {
            return;
        }
        let close = self.close.borrow().clone();
        if let Some(close) = close {
            self.slot.claim(&close);
        }
        let mut shown = self.shown;
        shown.set(Some(how));
        if !self.has_layer.replace(true) {
            (self.redraw)();
        }
    }

    /// `warm` lets the next tip open at once.
    fn hide(&self, warm: bool) {
        if self.shown.peek().is_none() {
            return;
        }
        self.let_go(warm);
        let mut shown = self.shown;
        shown.set(None);
        self.is_focus_opened.set(false);
    }

    fn let_go(&self, warm: bool) {
        self.open.borrow_mut().clear();
        self.scroll_counts.borrow_mut().take();
        self.watch.borrow_mut().take();
        let close = self.close.borrow().clone();
        if let Some(close) = close {
            self.slot.release(&close, warm, page::now());
        }
    }

    fn show_after_warmth(&self) {
        let is_warm = self.slot.is_warm(page::now());
        self.show(if is_warm { Shown::Warm } else { Shown::Cold });
    }

    fn pointer_enter(&self, event: &PointerEvent) {
        if self.is_usable(event) {
            self.is_hovered.set(true);
            self.is_hover_blocked.set(false);
        }
    }

    fn pointer_move(self: &Rc<Self>, event: &PointerEvent) {
        if !self.is_usable(event) {
            return;
        }
        self.is_hovered.set(true);
        if !self.is_enabled.get() {
            return;
        }
        if !answer_first(event) {
            // An inner tooltip has the pointer now.
            if self.is_armed.replace(false) {
                self.clear_dwell();
                self.hide(true);
            }
            return;
        }
        if self.is_armed.get() || self.is_hover_blocked.get() {
            return;
        }
        self.is_armed.set(true);
        if self.slot.is_warm(page::now()) {
            self.show(Shown::Warm);
            return;
        }
        let tip = Rc::clone(self);
        #[expect(clippy::cast_possible_truncation, reason = "it is 400")]
        let dwell = Timeout::new(TOOLTIP_DWELL_MS as i32, move || {
            if tip.is_hovered.get() && !tip.is_hover_blocked.get() && tip.is_enabled.get() {
                tip.show(Shown::Cold);
            }
        });
        *self.dwell.borrow_mut() = dwell;
    }

    fn pointer_leave(&self) {
        self.is_hovered.set(false);
        self.is_armed.set(false);
        self.is_hover_blocked.set(false);
        self.clear_dwell();
        if !self.is_focus_opened.get() {
            self.hide(true);
        }
    }

    fn pointer_down(self: &Rc<Self>) {
        self.is_press_focus.set(true);
        self.press();
        let Some(window) = page::window() else {
            return;
        };
        let listener = |name| {
            let tip = Rc::clone(self);
            Listener::capture(&window, name, move |_| {
                tip.is_press_focus.set(false);
                tip.release.borrow_mut().clear();
            })
        };
        *self.release.borrow_mut() = vec![listener("pointerup"), listener("pointercancel")];
    }

    /// A press or a click closes the tip and keeps it closed.
    fn press(&self) {
        self.is_hover_blocked.set(true);
        self.clear_dwell();
        self.hide(false);
    }

    fn key_down(&self, event: &KeyboardEvent) {
        let is_own = event.web().is_some_and(|event| {
            let target = event
                .target()
                .and_then(|target| target.dyn_into::<WebElement>().ok());
            target.is_some() && target == self.trigger.get()
        });
        if is_own && (event.key() == Key::Enter || event.key() == Key::Character(" ".to_owned())) {
            self.press();
        }
    }

    fn focus(&self, event: &FocusEvent, came_from_tab: impl Fn() -> bool) {
        if !self.is_enabled.get() || !self.is_own(event) || !answer_first(event) {
            return;
        }
        if self.is_press_focus.get() || !came_from_tab() {
            return;
        }
        self.is_focus_opened.set(true);
        self.clear_dwell();
        self.show_after_warmth();
    }

    fn blur(&self, event: &FocusEvent) {
        let next = event
            .web()
            .and_then(|event| event.dyn_into::<web_sys::FocusEvent>().ok());
        let next = next.and_then(|event| event.related_target()?.dyn_into::<web_sys::Node>().ok());
        if self.trigger.contains(next.as_ref()) {
            return;
        }
        self.is_press_focus.set(false);
        self.is_focus_opened.set(false);
        if self.is_hovered.get() && self.is_armed.get() && !self.is_hover_blocked.get() {
            return;
        }
        self.hide(true);
    }

    fn disable(&self) {
        self.is_armed.set(false);
        self.is_focus_opened.set(false);
        self.clear_dwell();
        self.hide(false);
    }

    /// Not from a menu that was drawn in the trigger and moved out of it.
    fn is_own<Data: 'static>(&self, event: &Event<Data>) -> bool
    where
        Event<Data>: WebEvent,
    {
        let trigger = self.trigger.get();
        event
            .web()
            .zip(trigger)
            .is_some_and(|(event, trigger)| page::is_within(&event, &trigger))
    }

    fn is_usable(&self, event: &PointerEvent) -> bool {
        let pointer = event
            .web()
            .and_then(|event| event.dyn_into::<web_sys::PointerEvent>().ok());
        pointer.is_some_and(|pointer| pointer.pointer_type() != "touch" && pointer.buttons() == 0)
            && self.is_own(event)
    }

    fn position(&self, tip: &HtmlElement, prefers_right: bool) {
        let Some(trigger) = self.trigger.get() else {
            return;
        };
        let anchor = trigger.get_bounding_client_rect();
        if !trigger.is_connected() || (anchor.width() == 0.0 && anchor.height() == 0.0) {
            self.hide(false);
            return;
        }
        let (width, height) = page::window_size();
        let placement = place_tip(
            TipAnchor {
                left: anchor.left(),
                top: anchor.top(),
                bottom: anchor.bottom(),
                width: anchor.width(),
            },
            TipSize {
                width: f64::from(tip.offset_width()),
                height: f64::from(tip.offset_height()),
            },
            TipSize { width, height },
            prefers_right,
        );
        let (origin, side) = match placement.side {
            TipSide::Right => ("left center", "right"),
            TipSide::Above => ("bottom center", "above"),
            TipSide::Below => ("top center", "below"),
        };
        let style = tip.style();
        for (name, value) in [
            ("left", format!("{}px", placement.left)),
            ("top", format!("{}px", placement.top)),
            ("transform-origin", origin.to_owned()),
        ] {
            // Fails only for a style sheet that is read-only, which an element's own is not.
            let _ = style.set_property(name, &value);
        }
        let _ = tip.set_attribute("data-side", side);
    }

    /// Follows its trigger and its own size, and closes for Escape, a scroll or a change of the window.
    fn opened(self: &Rc<Self>, element: &WebElement, prefers_right: bool) {
        let (Some(window), Some(tip)) = (page::window(), element.dyn_ref::<HtmlElement>().cloned())
        else {
            return;
        };
        self.position(&tip, prefers_right);
        // Its trigger is gone, so it closed again. A listener added now would take every Escape from here on.
        if self.shown.peek().is_none() {
            return;
        }
        let watch = SizeWatch::new({
            let this = Rc::clone(self);
            move || this.position(&tip, prefers_right)
        });
        if let Some(watch) = &watch {
            watch.watch(element);
            if let Some(trigger) = self.trigger.get() {
                watch.watch(&trigger);
            }
        }
        *self.watch.borrow_mut() = watch;
        let key = {
            let tip = Rc::clone(self);
            move |event: web_sys::Event| tip.window_key_down(&event)
        };
        let scroll = {
            let tip = Rc::clone(self);
            move |event: web_sys::Event| {
                let target = page::target_node(&event);
                let is_page = target
                    .as_ref()
                    .is_some_and(|target| target.is_instance_of::<web_sys::Document>());
                let trigger = tip.trigger.get();
                let has_trigger = target.is_some_and(|target| {
                    trigger.is_some_and(|trigger| target.contains(Some(&trigger)))
                });
                if is_page || has_trigger {
                    tip.hide(false);
                }
            }
        };
        let close = |name| {
            let tip = Rc::clone(self);
            Listener::bubble(&window, name, move |_| tip.hide(false))
        };
        *self.open.borrow_mut() = vec![
            Listener::capture(&window, "keydown", key),
            close("resize"),
            close("blur"),
        ];
        // React draws a tip that focus opens within that event, so the scroll that Tab caused closes it.
        if self.is_focus_opened.get() {
            let listener = Listener::capture(&window, "scroll", scroll);
            self.open.borrow_mut().push(listener);
            return;
        }
        // The browser tells of a move and then of the scroll before it in one frame. React draws the tip after that
        // frame's events and Dioxus between the two, so the scroll that brought the trigger here would close it.
        let tip = Rc::clone(self);
        *self.scroll_counts.borrow_mut() = Timeout::new(0, move || {
            let listener = Listener::capture(&window, "scroll", scroll);
            tip.open.borrow_mut().push(listener);
        });
    }

    fn window_key_down(&self, event: &web_sys::Event) {
        let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() else {
            return;
        };
        if key.key() != "Escape" || key.is_composing() {
            return;
        }
        self.hide(false);
        if self.rebind.is_active() {
            return;
        }
        // A terminal gets its Escape too: an agent reads it.
        let in_terminal =
            page::focused().and_then(|focused| focused.closest(".xterm").ok().flatten());
        if in_terminal.is_none() {
            event.stop_propagation();
        }
    }
}

/// True for the first tooltip that asks, which is the innermost.
fn answer_first<Data: 'static>(event: &Event<Data>) -> bool
where
    Event<Data>: WebEvent,
{
    let Some(event) = event.web() else {
        return true;
    };
    let name = JsValue::from(ANSWERED);
    let answered = js_sys::Reflect::get(&event, &name).is_ok_and(|answered| answered.is_truthy());
    // Fails only on a frozen object, which an event is not.
    let _ = js_sys::Reflect::set(&event, &name, &JsValue::TRUE);
    !answered
}

/// Says something about an element, or one of its parts, when a pointer rests on it or Tab reaches it.
///
/// Nothing opens while `label` is empty and there is no other content.
#[component]
pub fn Tooltip(
    #[props(into)] label: String,
    /// Several lines, each with its keys or its mark.
    #[props(default)]
    rows: Vec<TooltipRow>,
    /// Where a link goes. It stands under the label of a tip with `rows`.
    destination: Option<String>,
    /// A second, muted line.
    detail: Option<String>,
    /// The id of the shortcut whose keys it shows.
    keys: Option<String>,
    icon: Option<Element>,
    head_icon: Option<Element>,
    note: Option<String>,
    /// A rich tip: anything, under a head and over a foot.
    content: Option<Element>,
    header: Option<TooltipHeader>,
    footer: Option<Element>,
    list: Option<Element>,
    /// Whether a screen reader hears the label too. By default it does unless the trigger's name says it.
    describe: Option<bool>,
    #[props(default = true)] enabled: bool,
    /// Beside the trigger, for one in a stack along the window's left edge.
    #[props(default)]
    prefers_right: bool,
    test_id: Option<String>,
    /// The trigger's name, for a trigger that is a component. An element's own is read.
    trigger_name: Option<String>,
    #[props(into)] draw: Draw,
) -> Element {
    let shown = use_signal(|| None::<Shown>);
    let tip = use_hook(|| Tip::new(shown));
    let tab_focus = use_tab_focus();
    let rich = content.is_some() || header.is_some() || footer.is_some();
    let active = enabled && (!label.is_empty() || rich || !rows.is_empty() || list.is_some());
    if tip.is_enabled.replace(active) && !active {
        let tip = Rc::clone(&tip);
        queue_effect(move || tip.disable());
    }
    use_drop({
        let tip = Rc::clone(&tip);
        move || {
            tip.clear_dwell();
            tip.release.borrow_mut().clear();
            if tip.shown.try_peek().is_ok_and(|shown| shown.is_some()) {
                tip.let_go(true);
            }
        }
    });

    let outside = use_outside();
    let combo = use_effective_combo(keys.as_deref());
    let is_mac = !combo.is_empty() && outside.is_mac();
    let description = |trigger_name: Option<&str>| {
        if !active {
            return String::new();
        }
        let read_label = describe.unwrap_or_else(|| !repeats_trigger_name(&label, trigger_name));
        let combo = if combo.is_empty() {
            String::new()
        } else {
            format_combo(&combo, is_mac)
        };
        let detail = detail.as_deref().filter(|_| describe != Some(false));
        let mut parts = vec![tip_description(&label, read_label, &combo, detail)];
        if !rows.is_empty() {
            parts.push(note.clone().unwrap_or_default());
            let rows: Vec<String> = rows.iter().map(row_text).collect();
            parts.push(rows.join("\n"));
        }
        parts.retain(|part| !part.is_empty());
        parts.join("\n")
    };
    let trigger = draw.with(tip_attributes(
        &tip,
        move || tab_focus.focus_came_from_tab(),
        &description(trigger_name.as_deref()),
    ));
    let trigger = match (&trigger_name, trigger) {
        // Without a name the label was read. Only a name that repeats it changes that.
        (None, Ok(trigger)) if active && describe.is_none() => Ok(match name_of(&trigger) {
            Some(name) if repeats_trigger_name(&label, Some(&name)) => {
                with_description(&trigger, &description(Some(&name)))
            }
            _ => trigger,
        }),
        (_, trigger) => trigger,
    };

    rsx! {
        {trigger}
        if tip.has_layer.get() {
            TipLayer {
                shown,
                tip: Held(tip),
                rich,
                label,
                detail,
                rows,
                destination,
                combo: format_combo_segments(&combo, is_mac),
                icon,
                head_icon,
                note,
                content,
                header,
                footer,
                list,
                prefers_right,
                test_id,
            }
        }
    }
}

fn row_text(row: &TooltipRow) -> String {
    if row.keys.is_empty() {
        row.label.clone()
    } else {
        format!("{} ({})", row.label, row.keys.join("+"))
    }
}

/// What makes an element a trigger.
fn tip_attributes(
    tip: &Rc<Tip>,
    came_from_tab: impl Fn() -> bool + 'static,
    description: &str,
) -> Vec<Attribute> {
    use dioxus_elements::events;

    let with = |handle: fn(&Rc<Tip>)| {
        let tip = Rc::clone(tip);
        move || handle(&tip)
    };
    let (leave, down, press) = (
        with(|tip| tip.pointer_leave()),
        with(|tip| tip.pointer_down()),
        with(|tip| tip.press()),
    );
    let tip = || Rc::clone(tip);
    let (blurred, focused, key, mounted, entered, moved) =
        (tip(), tip(), tip(), tip(), tip(), tip());
    // Dioxus compares the attributes of two renders in the order of their names.
    vec![
        Attribute::new(DESCRIPTION, described(description), None, false),
        events::onclick(move |_: MouseEvent| press()),
        events::onfocusin(move |event: FocusEvent| focused.focus(&event, &came_from_tab)),
        events::onfocusout(move |event: FocusEvent| blurred.blur(&event)),
        events::onkeydown(move |event: KeyboardEvent| key.key_down(&event)),
        events::onmounted(move |event: MountedEvent| {
            // A tip that shows belongs to the element this one took the place of.
            mounted.hide(false);
            mounted.trigger.keep(&event);
            if cfg!(debug_assertions)
                && let Some(trigger) = mounted.trigger.get()
            {
                warn_about_trigger(&trigger);
            }
        }),
        events::onpointerdown(move |_: PointerEvent| down()),
        events::onpointerenter(move |event: PointerEvent| entered.pointer_enter(&event)),
        events::onpointerleave(move |_: PointerEvent| leave()),
        events::onpointermove(move |event: PointerEvent| moved.pointer_move(&event)),
    ]
}

const DESCRIPTION: &str = "aria-description";

/// An empty one is left out.
fn described(description: &str) -> AttributeValue {
    if description.is_empty() {
        AttributeValue::None
    } else {
        AttributeValue::Text(description.to_owned())
    }
}

/// The trigger's `aria-label`, or its text when text is all it has.
fn name_of(trigger: &VNode) -> Option<String> {
    let [
        TemplateNode::Element {
            attrs, children, ..
        },
    ] = trigger.template.roots
    else {
        return None;
    };
    let mut name = None;
    for attribute in *attrs {
        match attribute {
            TemplateAttribute::Static {
                name: "aria-label",
                value,
                ..
            } => name = Some((*value).to_owned()),
            TemplateAttribute::Static { .. } => {}
            TemplateAttribute::Dynamic { id } => {
                let label = trigger.dynamic_attrs[*id]
                    .iter()
                    .find(|given| given.name == "aria-label");
                if let Some(AttributeValue::Text(label)) = label.map(|label| &label.value) {
                    name = Some(label.clone());
                }
            }
        }
    }
    name.or_else(|| match children {
        [TemplateNode::Text { text }] => Some((*text).to_owned()),
        [TemplateNode::Dynamic { id }] => match &trigger.dynamic_nodes[*id] {
            DynamicNode::Text(text) => Some(text.value.clone()),
            _ => None,
        },
        _ => None,
    })
}

fn with_description(trigger: &VNode, description: &str) -> VNode {
    let mut attributes = trigger.dynamic_attrs.clone();
    for attribute in attributes.iter_mut().flat_map(|given| given.iter_mut()) {
        if attribute.name == DESCRIPTION {
            attribute.value = described(description);
        }
    }
    VNode::new(
        trigger.key.clone(),
        trigger.template,
        trigger.dynamic_nodes.clone(),
        attributes,
    )
}

fn warn_about_trigger(element: &WebElement) {
    let html: String = element.outer_html().chars().take(120).collect();
    if element.has_attribute("title") {
        tracing::error!(
            "Tooltip: the trigger still carries a native title, so two tooltips show: {html}"
        );
    }
    let is_interactive = element
        .matches("button, a[href], [role=\"button\"], [role=\"switch\"], [role=\"tab\"]")
        .unwrap_or(false);
    let is_named = element.has_attribute("aria-label")
        || element.has_attribute("aria-labelledby")
        || !element.text_content().unwrap_or_default().trim().is_empty();
    if is_interactive && !is_named {
        tracing::error!(
            "Tooltip: the trigger has no accessible name. A tip never names its trigger; give it an aria-label: {html}"
        );
    }
}

/// The tip's state as a property. It is the same for as long as the tooltip is there.
#[derive(Clone)]
struct Held(Rc<Tip>);

impl PartialEq for Held {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The tip itself. A component of its own, so only the first opening draws the trigger again.
#[component]
fn TipLayer(
    shown: Signal<Option<Shown>>,
    tip: Held,
    rich: bool,
    label: String,
    detail: Option<String>,
    rows: Vec<TooltipRow>,
    destination: Option<String>,
    combo: Vec<String>,
    icon: Option<Element>,
    head_icon: Option<Element>,
    note: Option<String>,
    content: Option<Element>,
    header: Option<TooltipHeader>,
    footer: Option<Element>,
    list: Option<Element>,
    prefers_right: bool,
    test_id: Option<String>,
) -> Element {
    let Some(how) = shown() else {
        return VNode::empty();
    };
    let detail = detail.filter(|detail| !detail.is_empty());
    let head: Vec<&str> = [label.as_str(), detail.as_deref().unwrap_or_default()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    let head = head.join(". ");
    let is_listed = !rich && list.is_some();
    let facts = rows.iter().any(|row| row.icon.is_some());
    let is_stacked =
        !rich && !is_listed && !rows.is_empty() && (rows.len() > 1 || !head.is_empty() || facts);
    let (shape, shape_class) = if rich {
        ("rich", RICH_TIP_CLASS)
    } else if is_stacked || is_listed {
        ("stack", STACK_TIP_CLASS)
    } else {
        ("label", LABEL_TIP_CLASS)
    };
    let entrance = if how == Shown::Cold {
        " overlay-popover-in"
    } else {
        ""
    };
    let inside = if is_listed {
        rsx! {
            div { "data-tooltip-part": "list", {list} }
        }
    } else if is_stacked {
        rsx! {
            StackedTip { head, facts, combo, destination, head_icon, note, rows }
        }
    } else if let Some(row) = rows.first().filter(|_| !rich) {
        rsx! {
            span { class: LABEL_TIP_ROW_CLASS,
                span { class: LABEL_TIP_TEXT_CLASS, "data-tooltip-row": row.id.clone(), {row.label.clone()} }
                if !row.keys.is_empty() {
                    TipChips { segments: row.keys.clone(), class: TIP_KEYS_CLASS }
                }
            }
        }
    } else if rich {
        rsx! {
            if let Some(header) = header {
                div {
                    "data-tooltip-part": "header",
                    class: "flex items-center gap-2 border-b border-edge bg-surface-hover/40 px-3 py-2",
                    if let Some(icon) = header.icon {
                        span {
                            "aria-hidden": "true",
                            class: "flex shrink-0 text-tooltip-rich-muted [&>svg]:size-[13px]",
                            {icon}
                        }
                    }
                    span { class: "font-semibold", {header.title} }
                }
            }
            if let Some(content) = content {
                div { "data-tooltip-part": "body", class: "px-3 py-2.5", {content} }
            }
            if let Some(footer) = footer {
                div {
                    "data-tooltip-part": "footer",
                    class: "border-t border-edge px-3 py-1.5 text-tooltip-rich-muted",
                    {footer}
                }
            }
        }
    } else {
        rsx! {
            span { class: LABEL_TIP_ROW_CLASS,
                if let Some(icon) = icon {
                    span {
                        "aria-hidden": "true",
                        class: "mt-0.5 flex size-3 shrink-0 items-center justify-center [&>svg]:size-3",
                        {icon}
                    }
                }
                span { class: LABEL_TIP_TEXT_CLASS,
                    {label}
                    if let Some(detail) = detail {
                        span { class: "block text-tooltip-muted", {detail} }
                    }
                }
                if !combo.is_empty() {
                    TipChips { segments: combo, class: TIP_KEYS_CLASS }
                }
            }
        }
    };
    rsx! {
        Portal {
            onplaced: move |element: WebElement| tip.0.opened(&element, prefers_right),
            draw: move |portal: Vec<Attribute>| rsx! {
                div {
                    role: "tooltip",
                    "data-tooltip": "",
                    "data-shape": shape,
                    "data-testid": test_id.clone(),
                    class: "{TIP_BASE_CLASS} {shape_class}{entrance}",
                    ..portal,
                    {inside.clone()}
                }
            },
        }
    }
}

/// A head line, a rule, and one row for each action or fact.
#[component]
fn StackedTip(
    head: String,
    facts: bool,
    combo: Vec<String>,
    destination: Option<String>,
    head_icon: Option<Element>,
    note: Option<String>,
    rows: Vec<TooltipRow>,
) -> Element {
    let destination = destination.filter(|destination| !destination.is_empty());
    let note = note.filter(|note| !note.is_empty());
    rsx! {
        if !head.is_empty() {
            if facts {
                div { "data-tooltip-part": "head", class: STACK_TIP_FACTS_HEAD_CLASS,
                    span { {head} }
                    if !combo.is_empty() {
                        TipChips { segments: combo, class: TIP_KEYS_CLASS }
                    }
                }
            } else if let Some(destination) = destination {
                div { "data-tooltip-part": "head", class: STACK_TIP_TITLE_CLASS, {head} }
                div { "data-tooltip-part": "destination", class: STACK_TIP_DESTINATION_CLASS, {destination} }
            } else if let Some(icon) = head_icon {
                div { "data-tooltip-part": "head", class: STACK_TIP_HEAD_WITH_ICON_CLASS,
                    span {
                        "aria-hidden": "true",
                        "data-tooltip-part": "head-icon",
                        class: "flex shrink-0",
                        {icon}
                    }
                    span { class: "truncate", {head} }
                }
            } else {
                div { "data-tooltip-part": "head", class: STACK_TIP_HEAD_CLASS, {head} }
            }
            if let Some(note) = note {
                div { "data-tooltip-part": "note", class: STACK_TIP_HEAD_CLASS, {note} }
            }
            div { "aria-hidden": "true", class: STACK_TIP_RULE_CLASS }
        }
        div { class: if facts { STACK_TIP_FACTS_CLASS } else { STACK_TIP_ROWS_CLASS },
            for row in rows {
                Fragment {
                    if facts {
                        span { "aria-hidden": "true", class: "flex", {row.icon} }
                    }
                    span { "data-tooltip-row": row.id.clone(), {row.label.clone()} }
                    if !facts {
                        TipChips { segments: row.keys.clone(), class: STACK_TIP_ROW_KEYS_CLASS }
                    }
                }
            }
        }
    }
}

#[component]
fn TipChips(segments: Vec<String>, class: &'static str) -> Element {
    rsx! {
        span { class, "data-tooltip-part": "keys",
            for segment in segments {
                kbd { class: KEY_CHIP_CLASS, {segment} }
            }
        }
    }
}
