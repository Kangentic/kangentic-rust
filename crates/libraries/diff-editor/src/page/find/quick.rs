//! The box over a text, in the page: its field, its list, and what the text shows meanwhile. Parts of
//! `quickInputController.js`, `quickInputList.js` and `editorNavigationQuickAccess.js`.
//!
//! Left out: dragging the box, which moves nothing in the original, and the bar of a list that scrolls.

use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use web_sys::{
    Element, FocusEvent, HtmlElement, HtmlInputElement, KeyboardEvent, MouseEvent, WheelEvent,
};

use super::key_of;
use crate::page::app::SavedSide;
use crate::page::diff::{Side, State, act, at, wheel_of};
use crate::page::dom::listen::{Listener, Order};
use crate::page::dom::node::Node;
use crate::page::dom::timer::Timer;
use crate::page::input::mouse::{stop, target_of};
use crate::page::widgets::aria::{Urgency, tell};
use crate::page::{Error, document};
use crate::ranges::{Position, Range};
use crate::view::cursor::Selection;
use crate::view::cursor::keys::{Command, Place, QuickKey, command_of};
use crate::view::draw::overlays::{Decoration, Look, RulerColor};
use crate::view::find::quick::{BELOW_ROWS, Closing, Frame, QuickBox, Task, Topic};
use crate::view::notices::unusual::{Character, SETTINGS};
use crate::view::pane::Owner;
use crate::view::scroll::{Reveal, Room};
use crate::view::text::font::Platform;
use crate::view::text::wrap::Side as BreakSide;

/// How many views are kept. Only the last one of each of two topics is gone back to.
const KEPT: usize = 4;
const ROW: &str = ".monaco-list-row";
const TOGGLE: &str = ".monaco-custom-toggle";

/// The box in the page.
struct QuickView {
    /// What the box is in, as every part that lies over a text.
    holder: Node,
    root: Node,
    field: HtmlInputElement,
    list: HtmlElement,
    rows: HtmlElement,
    buttons: HtmlElement,
    count: HtmlElement,
    title: Option<&'static str>,
    /// What the buttons and the rows were last made of.
    drawn_buttons: String,
    drawn_rows: String,
    /// What was typed and gone to when the field last heard of a row.
    followed: Option<(String, Option<usize>)>,
    _listeners: Vec<Listener>,
}

/// The box of one text.
#[derive(Default)]
pub(in crate::page) struct Quick {
    quick: QuickBox,
    view: Option<QuickView>,
    /// Where the text was, by the numbers the box gave.
    kept: Vec<(u32, SavedSide)>,
    /// What had the focus before.
    came_from: Option<HtmlElement>,
    leaving: Option<Timer>,
}

/// What is heard in the box comes from an element of it, and is not heard any more once it is gone.
const NO_BOX: Error = Error::Missing("box over a text");

fn part<T: JsCast>(root: &HtmlElement, selector: &str) -> Result<T, Error> {
    let found = root.query_selector(selector)?;
    found
        .and_then(|found| found.dyn_into().ok())
        .ok_or(Error::Missing("part of the box over a text"))
}

fn active_element() -> Result<Option<Element>, Error> {
    Ok(document()?.active_element())
}

fn set(element: &Element, name: &str, value: Option<&str>) -> Result<(), Error> {
    match value {
        Some(value) => element.set_attribute(name, value)?,
        None => element.remove_attribute(name)?,
    }
    Ok(())
}

impl QuickView {
    fn has_focus(&self) -> Result<bool, Error> {
        let active = active_element()?;
        Ok(active.is_some_and(|active| self.root.element.contains(Some(&active))))
    }

    /// Where a key was pressed, or nothing on a button.
    fn place_of(&self, target: &Element) -> Result<Place, Error> {
        if **self.field == *target {
            let end = u32::try_from(self.field.value().encode_utf16().count()).unwrap_or(u32::MAX);
            let selected = (self.field.selection_start()?, self.field.selection_end()?);
            return Ok(if selected == (Some(end), Some(end)) {
                Place::BoxAtEnd
            } else {
                Place::Box
            });
        }
        Ok(if self.list.contains(Some(target)) {
            Place::BoxList
        } else {
            Place::Box
        })
    }

    /// Says which row is gone to while the field has the focus, or lets a screen reader read the field.
    fn tell_row(&self, row: Option<usize>) -> Result<(), Error> {
        let id = row.map(|row| format!("list_id_{row}"));
        let has_row = id.is_some();
        set(&self.field, "aria-activedescendant", id.as_deref())?;
        set(&self.field, "aria-haspopup", has_row.then_some("listbox"))?;
        set(&self.field, "aria-autocomplete", has_row.then_some("list"))
    }

    fn place(&mut self, frame: Frame) {
        self.root.pixels("width", frame.width);
        self.root.pixels("left", frame.left);
    }

    /// Shows what the box says now.
    fn draw(
        &mut self,
        quick: &mut QuickBox,
        platform: Platform,
        frame: Frame,
    ) -> Result<(), Error> {
        self.place(frame);
        // The highest it can be has the free room below the rows in it.
        let highest = frame.list_height - BELOW_ROWS;
        quick.set_room(quick.rows_height().min(highest).max(0));
        if self.field.value() != quick.value() {
            self.field.set_value(quick.value());
        }
        let is_empty = quick.value().is_empty();
        self.field
            .class_list()
            .toggle_with_force("empty", is_empty)?;
        for element in [&**self.field, &*self.list] {
            element.set_attribute("aria-label", quick.label())?;
        }
        let list = self.list.class_list();
        list.toggle_with_force("element-focused", quick.focused().is_some())?;
        let style = self.list.style();
        style.set_property("max-height", &format!("{}px", frame.list_height))?;
        self.draw_rows(quick, platform)?;
        let buttons = quick.buttons_markup();
        if quick.topic() != Topic::Choice && self.drawn_buttons != buttons {
            self.draw_buttons(&buttons)?;
            self.drawn_buttons = buttons;
        }
        let count = quick.count_text();
        if self.count.text_content().as_deref() != Some(&count) {
            self.count.set_text_content(Some(&count));
        }
        if let Some((start, end)) = quick.take_selection() {
            self.field.focus()?;
            let units = |place: usize| u32::try_from(place).unwrap_or(u32::MAX);
            self.field.set_selection_range(units(start), units(end))?;
        }
        self.follow_row(quick)?;
        Ok(())
    }

    fn has_field_focus(&self) -> bool {
        let active = document().ok().and_then(|page| page.active_element());
        active.is_some_and(|active| self.field.is_same_node(Some(&active)))
    }

    /// Tells the field which row is gone to when the list has another one: what is typed or gone to
    /// changed, and the field has the focus. A key that changes neither leaves the field untold.
    fn follow_row(&mut self, quick: &QuickBox) -> Result<(), Error> {
        let now = (quick.value().to_owned(), quick.named());
        if self.followed.as_ref() == Some(&now) {
            return Ok(());
        }
        if self.has_field_focus() {
            self.tell_row(now.1)?;
        }
        self.followed = Some(now);
        Ok(())
    }

    fn draw_rows(&mut self, quick: &QuickBox, platform: Platform) -> Result<(), Error> {
        let rows = quick.rows_markup(platform.system());
        if self.drawn_rows != rows {
            self.rows.set_inner_html(&rows);
            self.drawn_rows = rows;
        }
        let style = self.rows.style();
        style.set_property("height", &format!("{}px", quick.rows_height()))?;
        style.set_property("top", &format!("-{}px", quick.top()))?;
        // The list names a row only while that row is drawn.
        let drawn = match quick.named() {
            Some(row) => {
                let selector = format!("[data-index=\"{row}\"]");
                self.rows.query_selector(&selector)?.map(|_| row)
            }
            None => None,
        };
        let id = drawn.map(|row| format!("list_id_{row}"));
        set(&self.list, "aria-activedescendant", id.as_deref())
    }

    /// Changes a button that is there in place, so that it keeps the focus.
    fn draw_buttons(&self, markup: &str) -> Result<(), Error> {
        let fresh = document()?.create_element("div")?;
        fresh.set_inner_html(markup);
        let old = self.buttons.query_selector(TOGGLE)?;
        let (Some(old), Some(new)) = (old, fresh.query_selector(TOGGLE)?) else {
            self.buttons.set_inner_html(markup);
            return Ok(());
        };
        for name in ["aria-checked", "class", "style"] {
            set(&old, name, new.get_attribute(name).as_deref())?;
        }
        Ok(())
    }
}

impl State {
    /// Opens the box, or does what a key means in it. Returns whether it is such a key.
    pub(in crate::page) fn run_quick(
        &mut self,
        side: Side,
        command: Command,
    ) -> Result<bool, Error> {
        let quick = &mut self.quick[at(side)].quick;
        let text = self.sides[at(side)].pane.text();
        match command {
            Command::GoToLine => {
                quick.count_from_zero(self.memory.counts_from_zero());
                quick.ask_for_line(text);
            }
            Command::Quick(QuickKey::Accept { stays }) => quick.accept(stays, text),
            Command::Quick(QuickKey::Close) => quick.close(Closing::ByKey),
            Command::Quick(QuickKey::Go(step)) => quick.go(step),
            _ => return Ok(false),
        }
        self.follow_quick(side)?;
        Ok(true)
    }

    /// Asks what is to be done about a character with a box around it.
    pub(in crate::page) fn ask_about(
        &mut self,
        side: Side,
        character: &Character,
    ) -> Result<(), Error> {
        let quick = &mut self.quick[at(side)].quick;
        quick.ask_for_choice(SETTINGS, character.choices());
        self.follow_quick(side)
    }

    /// Does what the box asks of the text, and shows it.
    fn follow_quick(&mut self, side: Side) -> Result<(), Error> {
        let tasks = self.quick[at(side)].quick.take_tasks();
        if self.quick[at(side)].view.is_none() {
            let active = active_element()?.and_then(|active| active.dyn_into().ok());
            self.quick[at(side)].came_from = active;
        }
        for task in tasks {
            self.do_for_quick(side, task)?;
        }
        self.wants_frame = true;
        self.draw_quick(side)
    }

    /// Hears that the cursor of a text is elsewhere. The place to go back to is that one from then on.
    pub(in crate::page) fn quick_sees_cursor(&mut self, side: Side) -> Result<(), Error> {
        let quick = &mut self.quick[at(side)].quick;
        quick.see_cursor();
        for task in quick.take_tasks() {
            self.do_for_quick(side, task)?;
        }
        Ok(())
    }

    fn do_for_quick(&mut self, side: Side, task: Task) -> Result<(), Error> {
        let owner = |topic| match topic {
            Topic::Offset => Owner::PreviewedOffset,
            _ => Owner::PreviewedLine,
        };
        match task {
            Task::Keep(number) => {
                let saved = SavedSide::of(self.pane(side), false);
                let kept = &mut self.quick[at(side)].kept;
                kept.push((number, saved));
                if kept.len() > KEPT {
                    kept.remove(0);
                }
            }
            Task::GoBack(number) => {
                let kept = &self.quick[at(side)].kept;
                let saved = kept.iter().find(|(own, _)| *own == number);
                // What was kept last is what it goes back to, so it is still there.
                let saved = saved.map(|(_, saved)| saved.clone());
                saved.map_or(Ok(()), |saved| self.restore_side(side, &saved))?;
            }
            Task::Show(place) => self.show_place(side, place),
            Task::Mark(topic, place) => {
                let mark = |look: Look| Decoration {
                    range: Range::new(place, place),
                    look: Rc::new(look),
                };
                let marks = vec![
                    mark(Look {
                        class: Some("rangeHighlight".into()),
                        is_whole_line: true,
                        ..Look::default()
                    }),
                    mark(Look {
                        ruler: Some(RulerColor::Previewed),
                        ..Look::default()
                    }),
                ];
                self.side(side).pane.mark(owner(topic), marks);
            }
            Task::Unmark(topic) => self.side(side).pane.mark(owner(topic), Vec::new()),
            Task::Select(place) => {
                self.side(side).pane.select(Selection::at(place));
                self.follow_cursors()?;
            }
            Task::FocusText => self.focus(side)?,
            Task::ReturnFocus => self.return_focus(side)?,
            Task::Tell(text) => tell(Urgency::Status, &text)?,
        }
        Ok(())
    }

    fn show_place(&mut self, side: Side, place: Position) {
        let view = self.side(side);
        let pane = &view.pane;
        let row = pane.rows().to_rows(pane.text(), place, BreakSide::Either);
        view.reveal(Range::new(row, row), Reveal::Center, Room::Usual, true);
    }

    /// Gives the focus back to what had it, or to what that is in when it is gone, or to the text.
    fn return_focus(&mut self, side: Side) -> Result<(), Error> {
        let mut next = self.quick[at(side)].came_from.take();
        while let Some(element) = next {
            if element.offset_parent().is_some() {
                element.focus()?;
                return Ok(());
            }
            next = element
                .parent_element()
                .and_then(|parent| parent.dyn_into().ok());
        }
        self.focus(side)
    }

    fn draw_quick(&mut self, side: Side) -> Result<(), Error> {
        let Quick { quick, view, .. } = &self.quick[at(side)];
        if !quick.is_open() {
            self.remove_quick(side);
            return Ok(());
        }
        let sizes = self.pane(side).sizes();
        let frame = Frame::over(sizes.width, sizes.height);
        let is_same = view
            .as_ref()
            .is_some_and(|view| view.title == quick.title());
        if !is_same {
            let new = self.make_quick(side, frame)?;
            let old = self.quick[at(side)].view.replace(new);
            if let Some(old) = old {
                old.holder.element.remove();
            }
            self.quick[at(side)].leaving = None;
        }
        let Quick { quick, view, .. } = &mut self.quick[at(side)];
        view.as_mut()
            .map_or(Ok(()), |view| view.draw(quick, self.platform, frame))
    }

    fn make_quick(&self, side: Side, frame: Frame) -> Result<QuickView, Error> {
        let quick = &self.quick[at(side)].quick;
        let mut holder = Node::new("div", "")?;
        holder.attribute("widgetid", "editor.contrib.quickInputWidget")?;
        holder.styles(&[("position", "absolute"), ("top", "0px"), ("left", "0px")]);
        let mut root = Node::new("div", "quick-input-widget show-file-icons")?;
        root.attribute("tabindex", "-1")?;
        root.styles(&[
            ("background-color", "var(--vscode-quickInput-background)"),
            ("color", "var(--vscode-quickInput-foreground)"),
            ("border", "1px solid var(--vscode-widget-border)"),
            ("top", "0px"),
        ]);
        let system = self.platform.system();
        root.element.set_inner_html(&quick.markup(frame, system));
        holder.add(&root)?;
        self.sides[at(side)].overlay.add(&holder)?;
        let own = &root.element;
        let buttons = if quick.topic() == Topic::Choice {
            // It has no buttons, so nothing is ever put into this.
            Node::new("div", "")?.element
        } else {
            part(own, ".monaco-action-bar")?
        };
        Ok(QuickView {
            field: part(own, "input")?,
            list: part(own, ".monaco-list")?,
            rows: part(own, ".monaco-list-rows")?,
            count: part(own, ".monaco-count-badge")?,
            buttons,
            title: quick.title(),
            drawn_buttons: String::new(),
            drawn_rows: quick.rows_markup(system),
            followed: None,
            _listeners: self.quick_listeners(side, own)?,
            holder,
            root,
        })
    }

    fn quick_listeners(&self, side: Side, root: &HtmlElement) -> Result<Vec<Listener>, Error> {
        let itself = || Weak::clone(&self.itself);
        let (typed, keyed, entered, left) = (itself(), itself(), itself(), itself());
        let mut listeners = vec![
            Listener::on(root, "input", Order::Usual, move |_: &web_sys::Event| {
                act(&typed, move |state| state.see_quick_typed(side));
            }),
            Listener::on(
                root,
                "keydown",
                Order::Usual,
                move |event: &KeyboardEvent| {
                    let event = event.clone();
                    act(&keyed, move |state| state.quick_key_down(side, &event));
                },
            ),
            Listener::on(root, "focusin", Order::Usual, move |event: &FocusEvent| {
                let target = target_of(event);
                act(&entered, move |state| {
                    state.enter_quick(side, target.as_ref())
                });
            }),
            Listener::on(root, "focusout", Order::Usual, move |_: &FocusEvent| {
                act(&left, move |state| state.leave_quick(side));
            }),
        ];
        for name in ["click", "auxclick", "contextmenu"] {
            let pressed = itself();
            listeners.push(Listener::on(
                root,
                name,
                Order::Usual,
                move |event: &MouseEvent| {
                    let event = event.clone();
                    act(&pressed, move |state| state.press_quick(side, name, &event));
                },
            ));
        }
        let turned = itself();
        listeners.push(Listener::on(
            root,
            "wheel",
            Order::Holding,
            move |event: &WheelEvent| {
                let event = event.clone();
                act(&turned, move |state| state.wheel_quick(side, &event));
            },
        ));
        Ok(listeners)
    }

    fn remove_quick(&mut self, side: Side) {
        let own = &mut self.quick[at(side)];
        if let Some(view) = own.view.take() {
            view.holder.element.remove();
        }
        own.leaving = None;
        own.came_from = None;
        own.kept.clear();
    }

    /// Takes the box away with the text it is for.
    pub(in crate::page) fn forget_quick(&mut self, side: Side) {
        self.quick[at(side)].quick.forget();
        for owner in [Owner::PreviewedLine, Owner::PreviewedOffset] {
            self.side(side).pane.mark(owner, Vec::new());
        }
        self.remove_quick(side);
    }

    /// Puts it in the middle again when its text has another size.
    pub(in crate::page) fn fit_quick(&mut self, side: Side) -> Result<(), Error> {
        if self.quick[at(side)].view.is_some() {
            self.draw_quick(side)?;
        }
        Ok(())
    }

    fn see_quick_typed(&mut self, side: Side) -> Result<(), Error> {
        let Quick { quick, view, .. } = &mut self.quick[at(side)];
        let view = view.as_ref().ok_or(NO_BOX)?;
        quick.see_typed(&view.field.value(), self.sides[at(side)].pane.text());
        self.follow_quick(side)
    }

    fn quick_key_down(&mut self, side: Side, event: &KeyboardEvent) -> Result<(), Error> {
        let view = self.quick[at(side)].view.as_ref().ok_or(NO_BOX)?;
        let target = target_of(event).ok_or(NO_BOX)?;
        let is_press = matches!(event.key().as_str(), "Enter" | " ");
        if is_press && target.closest(TOGGLE)?.is_some() {
            stop(event);
            return self.switch_quick_start(side);
        }
        let is_held = matches!(event.key().as_str(), "Control" | "Shift" | "Alt" | "Meta");
        let place = view.place_of(&target)?;
        // Only the field's own keys take the row from it.
        if place != Place::BoxList && view.field.contains(Some(&target)) && !is_held {
            view.tell_row(None)?;
        }
        let Some(command) = command_of(key_of(event), self.platform.system(), place) else {
            return Ok(());
        };
        if command == Command::OfField {
            event.stop_propagation();
            return Ok(());
        }
        stop(event);
        self.run(side, command)
    }

    fn enter_quick(&mut self, side: Side, target: Option<&Element>) -> Result<(), Error> {
        let own = &mut self.quick[at(side)];
        own.leaving = None;
        if let Some(view) = &own.view
            && target.is_some_and(|target| **view.root.element == **target)
        {
            view.field.focus()?;
        }
        Ok(())
    }

    /// Hears that the focus left a part of the box. It can have gone to another part of it.
    fn leave_quick(&mut self, side: Side) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        let leaving = Timer::after(0, move || {
            act(&itself, move |state| state.close_left_quick(side))
        })?;
        self.quick[at(side)].leaving = Some(leaving);
        Ok(())
    }

    fn close_left_quick(&mut self, side: Side) -> Result<(), Error> {
        self.quick[at(side)].leaving = None;
        let Some(view) = &self.quick[at(side)].view else {
            return Ok(());
        };
        // It still is in the box when the whole window lost it. Then no text has it, as the original sees it.
        let (is_here, in_box) = (document()?.has_focus()?, view.has_focus()?);
        if is_here && in_box {
            return Ok(());
        }
        let outer = &self.sides[at(side)].outer.element;
        let in_text = is_here && outer.contains(active_element()?.as_deref());
        if in_box {
            self.return_focus(side)?;
        }
        self.quick[at(side)]
            .quick
            .close(Closing::ByFocus { in_text });
        self.follow_quick(side)
    }

    fn press_quick(&mut self, side: Side, name: &str, event: &MouseEvent) -> Result<(), Error> {
        let target = target_of(event).ok_or(NO_BOX)?;
        if name == "click" && target.closest(TOGGLE)?.is_some() {
            stop(event);
            return self.switch_quick_start(side);
        }
        let is_middle = name == "auxclick";
        if is_middle && event.button() != 1 {
            return Ok(());
        }
        // A right click on its button leaves the box open. On a row it goes on to the text, which takes the focus.
        if name == "contextmenu" && target.closest(TOGGLE)?.is_some() {
            stop(event);
            return Ok(());
        }
        let row = target.closest(ROW)?;
        let row = row.and_then(|row| row.get_attribute("data-index")?.parse().ok());
        if let Some(row) = row {
            if name == "contextmenu" {
                event.prevent_default();
            }
            let quick = &mut self.quick[at(side)].quick;
            quick.press(row, is_middle, self.sides[at(side)].pane.text());
            self.follow_quick(side)?;
        }
        if name != "contextmenu"
            && let Some(view) = &self.quick[at(side)].view
            && view.list.contains(Some(&target))
        {
            view.field.focus()?;
        }
        Ok(())
    }

    fn switch_quick_start(&mut self, side: Side) -> Result<(), Error> {
        let quick = &mut self.quick[at(side)].quick;
        quick.switch_start(self.sides[at(side)].pane.text());
        self.memory.count_from_zero(quick.counts_from_zero());
        self.follow_quick(side)
    }

    /// Scrolls the list. Beside it the wheel scrolls the text.
    fn wheel_quick(&mut self, side: Side, event: &WheelEvent) -> Result<(), Error> {
        let Quick { quick, view, .. } = &mut self.quick[at(side)];
        let view = view.as_mut().ok_or(NO_BOX)?;
        let target = target_of(event).ok_or(NO_BOX)?;
        if !view.list.contains(Some(&target)) {
            return Ok(());
        }
        stop(event);
        let (_, down) = wheel_of(event).distances(self.platform == Platform::Mac);
        quick.scroll_to(quick.top() + down);
        view.draw_rows(quick, self.platform)
    }
}
