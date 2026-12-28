//! The menu beside deleted lines, in the page, with the sign that opens it. Parts of `inlineDiffDeletedCodeMargin.js`, `contextMenuHandler.js` and `contextview.js`.

use std::rc::Weak;

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    ClipboardEvent, Element, Event as PageEvent, HtmlDocument, HtmlElement, HtmlTextAreaElement,
    KeyboardEvent, MouseEvent, Node as PageNode, ShadowRootInit, ShadowRootMode,
};

use super::diff::{Side, State, act, at};
use super::find::key_of;
use super::hover::window_size;
use super::listen::{Listener, Order};
use super::mouse::{LEFT_BUTTON, stop, target_of};
use super::node::Node;
use super::side::SideView;
use super::target::Target;
use super::timer::Timer;
use super::{Error, document, now, styles, window};
use crate::ranges::Change;
use crate::view::align::Filling;
use crate::view::deleted::PagePlace;
use crate::view::keys::Key;
use crate::view::line::Place;
use crate::view::menu::{
    Menu, Pressed, anchor_below, deleted_copy, deleted_items, highest, place, sign_place,
    sign_style,
};

const LAYER: &str = "2575";
/// Until a menu hears that a button goes up, in milliseconds. The press that opened it does not choose.
const LISTENS_AFTER: f64 = 100.0;
const RIGHT_BUTTON: i16 = 2;
const TAB: u32 = 9;
const ROW: &str = ".action-item";
const DELETED: &str = ".line-delete-selectable";

/// The deleted lines a menu is for. Moving over them says which one of them is meant, also while it is open.
struct Purpose {
    zone: usize,
    change: Change,
    line: usize,
}

/// The sign beside deleted lines.
pub(super) struct Sign {
    zone: usize,
    change: usize,
    /// How many rows each of the lines has.
    rows: Vec<usize>,
    /// Which of the lines the pointer was on last.
    index: usize,
    is_shown: bool,
}

/// An open menu.
pub(super) struct MenuView {
    menu: Menu,
    purpose: Purpose,
    /// What is taken out of the page when it closes.
    outer: HtmlElement,
    view: Node,
    element: HtmlElement,
    list: HtmlElement,
    /// What had the focus before.
    came_from: Option<HtmlElement>,
    opened_at: f64,
    leaving: Option<Timer>,
    choosing: Option<Timer>,
    listeners: Vec<Listener>,
}

/// What has the focus, also when that is in a part of the page that is shut off.
fn active_element() -> Result<Option<Element>, Error> {
    let mut active = document()?.active_element();
    while let Some(inner) = active
        .as_ref()
        .and_then(Element::shadow_root)
        .and_then(|root| root.active_element())
    {
        active = Some(inner);
    }
    Ok(active)
}

/// Copies a text, through a field where the browser does not let the page write it: `writeText`.
fn write_to_clipboard(text: String) -> Result<(), Error> {
    let clipboard = window()?.navigator().clipboard();
    // A page that is not safe has none.
    let written = (!clipboard.is_undefined()).then(|| JsFuture::from(clipboard.write_text(&text)));
    spawn_local(async move {
        let is_written = match written {
            Some(written) => written.await.is_ok(),
            None => false,
        };
        if !is_written {
            // As in the original, nobody hears when this fails too.
            copy_from_field(&text).ok();
        }
    });
    Ok(())
}

/// `fallbackWriteText`. The browser tells of the copy before this is over, so no state may be in use.
fn copy_from_field(text: &str) -> Result<(), Error> {
    let page = document()?;
    let active: Option<HtmlElement> = page
        .active_element()
        .and_then(|active| active.dyn_into().ok());
    let mut node = Node::new("textarea", "")?;
    node.attribute("aria-hidden", "true")?;
    node.styles(&[
        ("height", "1px"),
        ("width", "1px"),
        ("position", "absolute"),
    ]);
    let body = page.body().ok_or(Error::Missing("body"))?;
    body.append_child(&node.element)?;
    let field: &HtmlTextAreaElement = node.element.unchecked_ref();
    field.set_value(text);
    field.focus()?;
    field.select();
    page.unchecked_ref::<HtmlDocument>()
        .exec_command("copy")
        .ok();
    if let Some(active) = active {
        active.focus()?;
    }
    node.element.remove();
    Ok(())
}

fn part(root: &Element, selector: &str) -> Result<HtmlElement, Error> {
    let found = root.query_selector(selector)?;
    found
        .and_then(|found| found.dyn_into().ok())
        .ok_or(Error::Missing("part of a menu"))
}

fn child(element: &Element, index: usize) -> Option<Element> {
    element.children().item(u32::try_from(index).ok()?)
}

impl MenuView {
    fn has_focus(&self) -> Result<bool, Error> {
        let active = active_element()?;
        Ok(active.is_some_and(|active| self.view.element.contains(Some(&active))))
    }

    /// Which line of the menu an element is in.
    fn row_of(&self, target: Option<&Element>) -> Option<usize> {
        let row = target?.closest(ROW).ok()??;
        (0..self.menu.count()).find(|index| child(&self.list, *index).as_ref() == Some(&row))
    }

    /// Shows which line has the focus.
    fn draw(&self) -> Result<(), Error> {
        self.element.set_class_name(self.menu.class());
        for index in 0..self.menu.count() {
            let look = self.menu.look(index);
            let row = child(&self.list, index).ok_or(Error::Missing("line of a menu"))?;
            row.set_class_name(&look.class);
            row.set_attribute("tabindex", look.tab_index)?;
            if let Some(entry) = row.first_element_child() {
                entry.set_attribute("style", &look.style)?;
                if let Some(check) = entry.first_element_child() {
                    check.set_attribute("style", &look.check_style)?;
                }
            }
        }
        Ok(())
    }

    fn focus(&self) -> Result<(), Error> {
        let row = self
            .menu
            .holder()
            .and_then(|index| child(&self.list, index));
        let entry = row.and_then(|row| row.first_element_child());
        match entry.and_then(|entry| entry.dyn_into::<HtmlElement>().ok()) {
            Some(entry) => entry.focus()?,
            None => self.list.focus()?,
        }
        Ok(())
    }

    /// Puts it at an anchor, given as its top, left, width and height.
    fn place(&mut self, anchor: [f64; 4]) -> Result<(), Error> {
        let element = &self.view.element;
        let size = |pixels: i32| f64::from(pixels);
        let size = (size(element.offset_width()), size(element.offset_height()));
        let rect = element.get_bounding_client_rect();
        let ratio = window()?.device_pixel_ratio();
        let drawn = (rect.width(), rect.height());
        let placed = place(window_size()?, size, drawn, anchor, ratio);
        let classes = placed.classes();
        element.class_list().add_2(classes[0], classes[1])?;
        self.view.pixels("top", placed.top - rect.top());
        self.view.pixels("left", placed.left - rect.left());
        self.view.style("width", "initial");
        Ok(())
    }
}

/// An element that no rule of the page reaches, with the menu in it.
fn shut_off(view: &Node) -> Result<Node, Error> {
    let mut host = Node::new("div", "shadow-root-host")?;
    host.styles(&[
        ("position", "fixed"),
        ("top", "0px"),
        ("left", "0px"),
        ("width", "0px"),
        ("height", "0px"),
        ("z-index", LAYER),
    ]);
    let inside = host
        .element
        .attach_shadow(&ShadowRootInit::new(ShadowRootMode::Open))?;
    let style = document()?.create_element("style")?;
    style.set_text_content(Some(&styles::of_menu()));
    inside.append_child(&style)?;
    inside.append_child(&view.element)?;
    inside.append_child(&*document()?.create_element("slot")?)?;
    Ok(host)
}

/// Which number an element has among its siblings.
fn number_of(element: &PageNode) -> usize {
    let mut number = 0;
    let mut before = element.previous_sibling();
    while let Some(node) = before {
        number += 1;
        before = node.previous_sibling();
    }
    number
}

/// Where a place the browser selected is in the deleted lines, or nothing between them.
fn place_in_page(node: &PageNode, offset: u32) -> Result<Option<PagePlace>, Error> {
    let element = if node.node_type() == PageNode::TEXT_NODE {
        node.parent_element()
    } else {
        node.dyn_ref::<Element>().cloned()
    };
    let Some(element) = element else {
        return Ok(None);
    };
    let Some(row) = element.closest(".view-line")? else {
        return Ok(None);
    };
    let text = element.text_content().unwrap_or_default();
    Ok(Some(PagePlace {
        row: number_of(&row),
        place: Place {
            part: number_of(&element),
            character: usize::try_from(offset).unwrap_or(0),
        },
        length: text.encode_utf16().count(),
    }))
}

impl SideView {
    fn sign_of(&self, zone: usize) -> Option<Element> {
        self.margin_of(zone)?.element.last_element_child()
    }
}

impl State {
    fn change(&self, index: usize) -> Option<&Change> {
        self.diff()?.changes.get(index)
    }

    /// Shows the sign beside the deleted lines the pointer is on. It stays when the pointer leaves the viewer, as in the
    /// original.
    pub(super) fn move_sign(
        &mut self,
        side: Side,
        event: &MouseEvent,
        target: &Target,
    ) -> Result<(), Error> {
        if side == Side::Original || self.is_selecting() {
            return Ok(());
        }
        let view = &self.sides[at(side)];
        let over = match target {
            Target::Zone(zone) => view.zone(zone.id).and_then(|own| match own.filling {
                Filling::DeletedLines(change) => Some((zone.id, change)),
                _ => None,
            }),
            _ => None,
        };
        if let Some(sign) = self.sign.as_mut()
            && sign.is_shown
            && over.is_none_or(|(zone, _)| zone != sign.zone)
        {
            sign.is_shown = false;
            if let Some(element) = view
                .sign_of(sign.zone)
                .and_then(|sign| sign.dyn_into().ok())
            {
                let element: HtmlElement = element;
                element.style().set_property("visibility", "hidden")?;
            }
        }
        let Some((zone, change)) = over else {
            return Ok(());
        };
        if self.sign.as_ref().is_none_or(|sign| sign.zone != zone) {
            let Some(lines) = self.change(change) else {
                return Ok(());
            };
            self.sign = Some(Sign {
                zone,
                change,
                rows: self.measure_deleted(lines).rows,
                index: 0,
                is_shown: false,
            });
        }
        let view = &self.sides[at(side)];
        let (Some(sign), Some(margin), Some(element)) =
            (self.sign.as_mut(), view.margin_of(zone), view.sign_of(zone))
        else {
            return Ok(());
        };
        let down = f64::from(event.client_y()) - margin.element.get_bounding_client_rect().top();
        let (top, index) = sign_place(down, &sign.rows);
        (sign.index, sign.is_shown) = (index, true);
        element.set_attribute("style", &sign_style(true, Some(top)))?;
        if let Some(menu) = self.menu.as_mut()
            && menu.purpose.zone == zone
        {
            menu.purpose.line = menu.purpose.change.original.start + index;
        }
        Ok(())
    }

    /// Opens the menu beside deleted lines when a press is on their sign.
    pub(super) fn press_sign(&mut self, side: Side, event: &MouseEvent) -> Result<(), Error> {
        if side == Side::Original || event.button() != LEFT_BUTTON {
            return Ok(());
        }
        let (Some(sign), Some(target)) = (&self.sign, target_of(event)) else {
            return Ok(());
        };
        let view = &self.sides[at(side)];
        if view.sign_of(sign.zone).as_ref() != Some(&target) {
            return Ok(());
        }
        let Some(change) = self.change(sign.change).cloned() else {
            return Ok(());
        };
        event.prevent_default();
        let bottom = target.get_bounding_client_rect().bottom();
        let line = change.original.start + sign.index;
        let items = deleted_items(&change, line);
        let purpose = Purpose {
            zone: sign.zone,
            change,
            line,
        };
        let anchor = anchor_below(bottom, f64::from(event.client_x()));
        let holder = view.editor.element.clone();
        self.open_menu(items, purpose, &holder, anchor)
    }

    fn open_menu(
        &mut self,
        items: Vec<String>,
        purpose: Purpose,
        holder: &HtmlElement,
        anchor: [f64; 4],
    ) -> Result<(), Error> {
        let came_from = active_element()?.and_then(|active| active.dyn_into().ok());
        self.close_menu()?;
        let menu = Menu::new(items);
        let mut view = Node::new(
            "div",
            "context-view monaco-component monaco-menu-container fixed",
        )?;
        view.attribute("role", "presentation")?;
        view.styles(&[
            ("top", "0px"),
            ("left", "0px"),
            ("z-index", LAYER),
            ("position", "fixed"),
        ]);
        let outer = shut_off(&view)?.element;
        holder.append_child(&outer)?;
        let top = view.element.get_bounding_client_rect().top();
        let highest = highest(window_size()?.1, top);
        view.element.set_inner_html(&menu.markup(highest));
        let mut opened = MenuView {
            menu,
            purpose,
            outer,
            element: part(&view.element, ".monaco-menu")?,
            list: part(&view.element, ".actions-container")?,
            view,
            came_from,
            opened_at: now(),
            leaving: None,
            choosing: None,
            listeners: Vec::new(),
        };
        opened.place(anchor)?;
        opened.listeners = self.menu_listeners(&opened)?;
        opened.focus()?;
        self.menu = Some(opened);
        Ok(())
    }

    fn menu_listeners(&self, opened: &MenuView) -> Result<Vec<Listener>, Error> {
        let itself = || Weak::clone(&self.itself);
        let view = &opened.view.element;
        let bar = part(view, ".monaco-action-bar")?;
        let (keyed, entered, left, moved, gone) =
            (itself(), itself(), itself(), itself(), itself());
        let mut listeners = vec![
            Listener::new(
                view,
                "keydown",
                Order::Usual,
                move |event: &KeyboardEvent| {
                    let event = event.clone();
                    act(&keyed, move |state| state.menu_key_down(&event));
                },
            )?,
            Listener::new(view, "focusin", Order::Usual, move |_: &PageEvent| {
                act(&entered, |state| {
                    if let Some(menu) = &mut state.menu {
                        menu.leaving = None;
                    }
                    Ok(())
                });
            })?,
            Listener::new(view, "focusout", Order::Usual, move |_: &PageEvent| {
                act(&left, Self::leave_menu);
            })?,
            Listener::new(
                &opened.list,
                "mousemove",
                Order::Usual,
                move |event: &MouseEvent| {
                    let event = event.clone();
                    act(&moved, move |state| state.move_in_menu(&event));
                },
            )?,
            Listener::new(&bar, "mouseleave", Order::Usual, move |_: &MouseEvent| {
                act(&gone, |state| {
                    let Some(menu) = &mut state.menu else {
                        return Ok(());
                    };
                    menu.menu.release();
                    menu.menu.leave();
                    menu.draw()?;
                    menu.focus()
                });
            })?,
        ];
        for name in [
            "mousedown",
            "mouseup",
            "mouseout",
            "click",
            "dblclick",
            "contextmenu",
        ] {
            let pressed = itself();
            listeners.push(Listener::new(
                view,
                name,
                Order::Usual,
                move |event: &MouseEvent| {
                    let event = event.clone();
                    act(&pressed, move |state| state.press_in_menu(name, &event));
                },
            )?);
        }
        let page = window()?;
        let (blurred, outside) = (itself(), itself());
        listeners.push(Listener::new(
            &page,
            "blur",
            Order::Usual,
            move |_: &PageEvent| {
                act(&blurred, Self::close_menu);
            },
        )?);
        listeners.push(Listener::new(
            &page,
            "mousedown",
            Order::Usual,
            move |event: &MouseEvent| {
                let event = event.clone();
                act(&outside, move |state| state.press_beside_menu(&event));
            },
        )?);
        Ok(listeners)
    }

    /// Closes it. The focus goes back to what had it, when it is still in the menu.
    pub(super) fn close_menu(&mut self) -> Result<(), Error> {
        let Some(menu) = self.menu.take() else {
            return Ok(());
        };
        if menu.has_focus()?
            && let Some(before) = &menu.came_from
        {
            before.focus()?;
        }
        menu.outer.remove();
        Ok(())
    }

    fn menu_key_down(&mut self, event: &KeyboardEvent) -> Result<(), Error> {
        let system = self.platform.system();
        let Some(menu) = &mut self.menu else {
            return Ok(());
        };
        let key = key_of(event);
        let is_plain = key
            == Key {
                code: key.code,
                ..Key::default()
            };
        let pressed = menu.menu.press_key(key.code, is_plain, system);
        menu.draw()?;
        if is_plain && key.code == TAB {
            event.prevent_default();
        } else if pressed != Pressed::Nothing {
            stop(event);
        }
        match pressed {
            Pressed::Nothing => Ok(()),
            Pressed::Handled => menu.focus(),
            Pressed::Chosen(index) => self.choose(index),
            Pressed::Closed => self.close_menu(),
        }
    }

    /// Hears that the focus left a part of the menu. It can have gone to another part of it.
    fn leave_menu(&mut self) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        if let Some(menu) = &mut self.menu {
            menu.leaving = Some(Timer::after(0, move || {
                act(&itself, Self::close_left_menu)
            })?);
        }
        Ok(())
    }

    fn close_left_menu(&mut self) -> Result<(), Error> {
        let Some(menu) = &mut self.menu else {
            return Ok(());
        };
        menu.leaving = None;
        if menu.has_focus()? && document()?.has_focus()? {
            return Ok(());
        }
        self.close_menu()
    }

    fn move_in_menu(&mut self, event: &MouseEvent) -> Result<(), Error> {
        let Some(menu) = &mut self.menu else {
            return Ok(());
        };
        if (event.movement_x(), event.movement_y()) == (0, 0) {
            return Ok(());
        }
        let Some(row) = menu.row_of(target_of(event).as_ref()) else {
            return Ok(());
        };
        let is_new = menu.menu.move_over(row);
        menu.draw()?;
        if is_new { menu.focus() } else { Ok(()) }
    }

    fn press_in_menu(&mut self, name: &str, event: &MouseEvent) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        let Some(menu) = &mut self.menu else {
            return Ok(());
        };
        let Some(row) = menu.row_of(target_of(event).as_ref()) else {
            if name == "mouseup" {
                event.prevent_default();
            }
            return Ok(());
        };
        let listens = now() - menu.opened_at >= LISTENS_AFTER;
        match name {
            "mousedown" => {
                stop(event);
                menu.menu.press(row, event.button() == LEFT_BUTTON);
                menu.draw()?;
            }
            "mouseup" | "mouseout" => {
                event.prevent_default();
                menu.menu.release();
                menu.draw()?;
                if name == "mouseup" && listens {
                    event.stop_propagation();
                    // A right click has to end first, or its own menu would open after all.
                    let choosing = Timer::after(0, move || {
                        act(&itself, move |state| state.choose(row));
                    })?;
                    menu.choosing = Some(choosing);
                }
            }
            _ => stop(event),
        }
        Ok(())
    }

    /// Hears a press anywhere in the window. From a part that is shut off the window only hears which part it was. So a
    /// press beside the lines of the menu closes that one, as in the original.
    fn press_beside_menu(&mut self, event: &MouseEvent) -> Result<(), Error> {
        let Some(menu) = &self.menu else {
            return Ok(());
        };
        let target = target_of(event);
        let is_inside = target.is_some_and(|target| menu.view.element.contains(Some(&target)));
        if event.default_prevented() || event.button() == RIGHT_BUTTON || is_inside {
            return Ok(());
        }
        self.close_menu()
    }

    /// Does what a line of the menu says, after the menu is gone and the focus is back.
    fn choose(&mut self, index: usize) -> Result<(), Error> {
        let Some(menu) = &self.menu else {
            return Ok(());
        };
        let Purpose { change, line, .. } = &menu.purpose;
        let text = deleted_copy(self.pane(Side::Original).text(), change, *line, index);
        self.close_menu()?;
        write_to_clipboard(text)
    }

    /// Copies what the browser selected in deleted lines, as it is in the original text. Returns whether the event was
    /// one of theirs.
    pub(super) fn copy_deleted(&self, event: &ClipboardEvent) -> Result<bool, Error> {
        let Some(lines) = target_of(event).and_then(|target| target.closest(DELETED).ok()?) else {
            return Ok(false);
        };
        let view = &self.sides[at(Side::Modified)];
        if !view.editor.element.contains(Some(&lines)) {
            return Ok(false);
        }
        // Nothing hears a cut there.
        if event.type_() != "copy" {
            return Ok(true);
        }
        event.prevent_default();
        let zone = lines.get_attribute("monaco-view-zone");
        let zone = zone.and_then(|zone| view.zone(zone.parse().ok()?));
        let Some(Filling::DeletedLines(change)) = zone.map(|zone| zone.filling) else {
            return Ok(true);
        };
        let selection = document()?.get_selection()?;
        let Some(selection) = selection.filter(|selection| selection.range_count() > 0) else {
            return Ok(true);
        };
        let range = selection.get_range_at(0)?;
        if range.collapsed() {
            return Ok(true);
        }
        let start = place_in_page(&range.start_container()?, range.start_offset()?)?;
        let end = place_in_page(&range.end_container()?, range.end_offset()?)?;
        if let (Some(change), Some(start), Some(end)) = (self.change(change), start, end) {
            let drawn = self.draw_deleted(change);
            let copied = drawn.copy(self.pane(Side::Original).text(), [start, end]);
            if let Some(text) = copied {
                write_to_clipboard(text)?;
            }
        }
        Ok(true)
    }
}
