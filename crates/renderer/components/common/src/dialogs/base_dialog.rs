use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use super::maximize_on_double_click::MaximizeOnDoubleClick;
use crate::Tooltip;
use crate::outside::{KeybindingOptions, use_outside};
use crate::overlays::overlay_entry::use_register_open_overlay;
use crate::overlays::overlay_phase::{OverlayVariant, use_overlay_phase};
use crate::page::{self, Timeout, WebEvent, use_element_ref};

const FOCUSABLE_SELECTOR: &str = "a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex=\"-1\"])";

/// What the save key of a dialog does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialogSaveAction {
    pub onsave: Callback<()>,
    pub disabled: bool,
}

/// Closes a dialog from outside it, the way its own X does: `closeRef`. It does nothing while the dialog is
/// not in the page.
#[derive(Clone, Default)]
pub struct CloseRef(Rc<Cell<Option<Callback<()>>>>);

impl PartialEq for CloseRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl CloseRef {
    pub fn close(&self) {
        if let Some(close) = self.0.get() {
            close.call(());
        }
    }
}

/// [`CloseRef`] for one component.
pub fn use_close_ref() -> CloseRef {
    use_hook(CloseRef::default)
}

/// What Tab can reach in the element, in the order of the page.
fn focusable_in(container: &WebElement) -> Vec<WebElement> {
    let focused = page::focused();
    let mut found = page::all_in(container, FOCUSABLE_SELECTOR);
    found.retain(|element| {
        let html = element.dyn_ref::<HtmlElement>();
        html.is_some_and(|html| html.offset_parent().is_some()) || Some(element) == focused.as_ref()
    });
    found
}

/// The next element for Tab when the browser's own choice would leave the dialog. The inner `None` is for a
/// dialog with nothing to go to, where Tab does nothing.
fn trapped_tab(content: &WebElement, is_backward: bool) -> Option<Option<WebElement>> {
    let focusables = focusable_in(content);
    let (Some(first), Some(last)) = (focusables.first(), focusables.last()) else {
        return Some(None);
    };
    let focused = page::focused();
    let is_outside = !content.contains(focused.as_ref().map(AsRef::as_ref));
    let (edge, next) = if is_backward {
        (first, last)
    } else {
        (last, first)
    };
    (is_outside || focused.as_ref() == Some(edge)).then(|| Some(next.clone()))
}

/// The dialog every other one is made of: a dimmed page, and a box with a header, a body and a footer.
#[component]
pub fn BaseDialog(
    onclose: EventHandler<()>,
    children: Element,
    /// With it the dialog has the usual header with an X.
    title: Option<Element>,
    subtitle: Option<Element>,
    icon: Option<Element>,
    header_right: Option<Element>,
    /// In place of the usual header.
    header: Option<Element>,
    footer: Option<Element>,
    /// Draws the children without the padding around them.
    #[props(default)]
    raw_body: bool,
    #[props(into, default)] body_class: String,
    /// The shortcut the X's tooltip shows. The caller binds it.
    close_hotkey_action_id: Option<String>,
    #[props(default)] prevent_backdrop_close: bool,
    /// Decides about a click beside the dialog, which then closes nothing by itself.
    onbackdropclick: Option<EventHandler<()>>,
    /// Asked before the X, Escape or a click beside the dialog closes it.
    oncloserequest: Option<Callback<(), bool>>,
    /// Keeps Tab in the dialog, and gives the keyboard back when it closes.
    #[props(default)]
    trap_focus: bool,
    #[props(default)] suppress_escape: bool,
    #[props(default)] escape_only_when_on_top: bool,
    oncontentmouseenter: Option<EventHandler<MouseEvent>>,
    oncontentmouseleave: Option<EventHandler<MouseEvent>>,
    #[props(into, default = "w-[400px]".to_owned())] class: String,
    #[props(into, default = "z-50".to_owned())] z_index: String,
    #[props(into, default)] backdrop_class: String,
    #[props(into, default = "inset-0".to_owned())] backdrop_position_class: String,
    #[props(into, default = "rounded-lg".to_owned())] content_radius_class: String,
    test_id: Option<String>,
    close_ref: Option<CloseRef>,
    save: Option<DialogSaveAction>,
    onheaderdoubleclick: Option<EventHandler<()>>,
) -> Element {
    let overlay = use_overlay_phase(OverlayVariant::Dialog, false, move || onclose.call(()));
    let entry = use_register_open_overlay(true);
    let backdrop = use_element_ref();
    let content = use_element_ref();

    use_save_key(save, {
        let entry = Rc::clone(&entry);
        move || (entry.is_top(), overlay.is_exiting())
    });

    let request_close = use_callback(move |()| {
        if oncloserequest.is_none_or(|ask| ask.call(())) {
            overlay.request_close();
        }
    });
    use_hook(|| {
        if let Some(close_ref) = &close_ref {
            close_ref.0.set(Some(request_close));
        }
    });
    use_drop(move || {
        // The dialog that takes this one's place may have it already.
        if let Some(close_ref) =
            close_ref.filter(|close_ref| close_ref.0.get() == Some(request_close))
        {
            close_ref.0.set(None);
        }
    });

    use_focus_trap(trap_focus, &content);
    let trap = content.clone();
    let keydown = move |event: KeyboardEvent| {
        if !trap_focus || event.key() != Key::Tab {
            return;
        }
        let next = trap
            .get()
            .and_then(|content| trapped_tab(&content, event.modifiers().shift()));
        if let Some(next) = next {
            event.prevent_default();
            if let Some(next) = next {
                page::focus(&next);
            }
        }
    };

    page::use_document_bubble(!suppress_escape, "keydown", move |event| {
        if !page::is_key(&event, "Escape") || (escape_only_when_on_top && !entry.is_top()) {
            return;
        }
        if oncloserequest.is_some() {
            request_close.call(());
        } else if !prevent_backdrop_close {
            overlay.request_close();
        }
    });

    let is_press_beside = use_hook(|| Rc::new(Cell::new(false)));
    let is_beside = {
        let backdrop = backdrop.clone();
        move |event: &MouseEvent| {
            let target = event.web().and_then(|event| page::target_node(&event));
            target.is_some() && target == backdrop.get().map(Into::into)
        }
    };
    let press = {
        let is_press_beside = Rc::clone(&is_press_beside);
        let is_beside = is_beside.clone();
        move |event: MouseEvent| is_press_beside.set(is_beside(&event))
    };
    let release = move |event: MouseEvent| {
        if is_press_beside.replace(false) && is_beside(&event) {
            if oncloserequest.is_some() {
                request_close.call(());
            } else if let Some(onbackdropclick) = onbackdropclick {
                onbackdropclick.call(());
            } else if !prevent_backdrop_close {
                overlay.request_close();
            }
        }
    };

    let close_label = t!("Close dialog");
    let backdrop_animation = overlay.backdrop_class();
    let content_animation = overlay.content_class();
    let animated = content.clone();
    rsx! {
        div {
            onmounted: move |event| backdrop.keep(&event),
            class: "fixed {backdrop_position_class} bg-black/60 flex items-center justify-center {z_index} {backdrop_animation} {backdrop_class}",
            "data-dismissable-layer": "true",
            "data-base-dialog": "true",
            onmousedown: press,
            onmouseup: release,
            div {
                onmounted: move |event| content.keep(&event),
                onmousedown: move |event| page::stop(&event),
                onmouseenter: move |event| {
                    if let Some(enter) = oncontentmouseenter {
                        enter.call(event);
                    }
                },
                onmouseleave: move |event| {
                    if let Some(leave) = oncontentmouseleave {
                        leave.call(event);
                    }
                },
                onkeydown: keydown,
                tabindex: if trap_focus { "-1" },
                onanimationend: move |event| overlay.animation_ended(&event, &animated),
                class: "bg-surface-raised border border-edge {content_radius_class} shadow-2xl flex flex-col overflow-visible {content_animation} {class}",
                "data-testid": test_id,
                if let Some(header) = header {
                    MaximizeOnDoubleClick { ontoggle: onheaderdoubleclick, class: "border-b border-edge flex-shrink-0", {header} }
                } else if let Some(title) = title {
                    MaximizeOnDoubleClick {
                        ontoggle: onheaderdoubleclick,
                        class: "flex items-center gap-3 px-4 py-3 border-b border-edge flex-shrink-0",
                        if let Some(icon) = icon {
                            div { class: "flex-shrink-0", {icon} }
                        }
                        if let Some(subtitle) = subtitle {
                            div { class: "flex-1 min-w-0",
                                h3 { class: "text-sm font-semibold text-fg", {title} }
                                div { class: "mt-0.5 text-xs text-fg-muted", {subtitle} }
                            }
                        } else {
                            h3 { class: "text-sm font-semibold text-fg flex-1 min-w-0", {title} }
                        }
                        {header_right}
                        Tooltip {
                            label: close_label.clone(),
                            keys: close_hotkey_action_id,
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| request_close.call(()),
                                    "aria-label": close_label.clone(),
                                    class: "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0",
                                    ..tip,
                                    Icon { icon: X, size: 16.0 }
                                }
                            },
                        }
                    }
                }
                if raw_body {
                    div { class: "flex-1 min-h-0 flex flex-col overflow-hidden", {children} }
                } else {
                    div { class: "px-4 py-4 {body_class}", {children} }
                }
                if let Some(footer) = footer {
                    div { class: "px-4 py-3 border-t border-edge", {footer} }
                }
            }
        }
    }
}

/// The save key, for the dialog on top. `state` says whether this one is, and whether it is closing.
fn use_save_key(save: Option<DialogSaveAction>, state: impl Fn() -> (bool, bool) + 'static) {
    let outside = use_outside();
    let pending = use_hook(|| Rc::new(RefCell::new(None::<Timeout>)));
    // Reads what was drawn last, so the handler below sees what the blur changed.
    let save_now = use_callback(move |()| {
        if let Some(save) = save {
            save.onsave.call(());
        }
    });
    let handle = use_callback(move |event: web_sys::Event| {
        let (is_top, is_exiting) = state();
        if !is_top {
            return;
        }
        event.stop_immediate_propagation();
        let key = event.dyn_ref::<web_sys::KeyboardEvent>();
        let is_repeat = key.is_some_and(web_sys::KeyboardEvent::repeat);
        if is_repeat || is_exiting || save.is_none_or(|save| save.disabled) {
            return;
        }
        // A field that keeps what was typed when it loses the keyboard has to do so before the save. Its
        // change is drawn when this event is over.
        let focused = page::focused().and_then(|element| element.dyn_into::<HtmlElement>().ok());
        if let Some(focused) = focused {
            // Fails only for an element that is not in a page.
            let _ = focused.blur();
            *pending.borrow_mut() = Timeout::new(0, move || save_now.call(()));
        } else {
            save_now.call(());
        }
    });
    let options = KeybindingOptions {
        enabled: save.is_some(),
        capture: true,
        on_document: true,
    };
    outside.use_keybinding("taskDetail.save", options, handle);
}

/// Gives the keyboard to the dialog when it opens, and back when it closes.
fn use_focus_trap(trap_focus: bool, content: &page::ElementRef) {
    let previous = page::use_element_ref();
    let content = content.clone();
    let give_back = previous.clone();
    use_effect(use_reactive!(|trap_focus| {
        let Some(content) = content.get().filter(|_| trap_focus) else {
            return;
        };
        let focused = page::focused();
        previous.set(focused.clone());
        if content.contains(focused.as_ref().map(AsRef::as_ref)) {
            return;
        }
        let preferred = content
            .query_selector("[data-initial-focus]")
            .ok()
            .flatten();
        let first = preferred.or_else(|| focusable_in(&content).into_iter().next());
        page::focus(&first.unwrap_or(content));
    }));
    use_drop(move || {
        // Once the dialog is out of the page. Its own fields then hear no blur, as in the original.
        page::after_this(move || {
            let previous = give_back.get();
            if let Some(previous) = previous.filter(|element| element.is_connected()) {
                page::focus(&previous);
            }
        });
    });
}

/// The two buttons at the end of a dialog. The one in `dialog_footer_actions` is another component of the same name:
/// it is smaller, and its button can say why it is off.
#[component]
pub fn DialogFooterActions(
    oncancel: EventHandler<()>,
    onconfirm: EventHandler<()>,
    #[props(into)] confirm_label: String,
    cancel_label: Option<String>,
    #[props(default)] confirm_disabled: bool,
    cancel_test_id: Option<String>,
    confirm_test_id: Option<String>,
    leading: Option<Element>,
) -> Element {
    let cancel_text = cancel_label.unwrap_or_else(|| t!("Cancel"));
    let justify = if leading.is_some() {
        "justify-between"
    } else {
        "justify-end"
    };
    rsx! {
        div { class: "flex items-center {justify}",
            {leading}
            div { class: "flex items-center gap-3",
                button {
                    r#type: "button",
                    onclick: move |_| oncancel.call(()),
                    "data-testid": cancel_test_id,
                    class: "px-6 py-1.5 min-w-[96px] text-xs text-fg-muted hover:text-fg-secondary border border-edge-input hover:border-fg-faint rounded transition-colors",
                    {cancel_text}
                }
                button {
                    r#type: "button",
                    onclick: move |_| onconfirm.call(()),
                    disabled: confirm_disabled,
                    "data-testid": confirm_test_id,
                    class: "px-6 py-1.5 min-w-[96px] text-xs font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50",
                    {confirm_label}
                }
            }
        }
    }
}
