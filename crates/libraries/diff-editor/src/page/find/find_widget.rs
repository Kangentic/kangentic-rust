//! The elements of the find widget, and of the small one that shows how is searched while that is closed. A port of what
//! `findWidget.js`, `findInput.js`, `inputBox.js`, `toggle.js` and `findOptionsWidget.js` draw.
//!
//! The parts for replacing are left out. The original has them in the page, and never shows them in a text that cannot
//! be changed. The field has no scrollbar of its own past its highest, only the wheel and the keys of the browser.

use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlTextAreaElement};

use super::pattern::problem;
use super::tip::{context_view, on_pixels};
use crate::page::widgets::aria::{Urgency, tell};
use crate::page::{Error, document};
use crate::view::cursor::copied::System;
use crate::view::cursor::keys::{Labeled, key_label};
use crate::view::cursor::occurrences::Matching;
use crate::view::find::{Counted, Find, Flags};
use crate::view::text::Text;

/// `FIND_WIDGET_INITIAL_WIDTH`
pub(in crate::page) const WIDTH: i64 = 419;
/// What is free to its right.
pub(in crate::page) const RIGHT: i64 = 28;
/// What is free at least to its left.
pub(in crate::page) const LEFT: i64 = 15;
/// Up to this height the field grows with its lines.
const HIGHEST_FIELD: i32 = 118;
/// The room the three toggles take in the field.
const TOGGLES_WIDTH: i64 = 66;
const PLACEHOLDER: &str = "Find";
const PLACEHOLDER_WITH_HISTORY: &str = "Find (\u{21C5} for history)";

const TOGGLES: [(Labeled, &str, &str); 3] = [
    (Labeled::Case, "case-sensitive", "Match Case"),
    (Labeled::WholeWords, "whole-word", "Match Whole Word"),
    (Labeled::Pattern, "regex", "Use Regular Expression"),
];

const ON: [(&str, &str); 3] = [
    ("color", "var(--vscode-inputOption-activeForeground)"),
    (
        "--monaco-custom-toggle-border-color",
        "var(--vscode-inputOption-activeBorder)",
    ),
    (
        "background-color",
        "var(--vscode-inputOption-activeBackground)",
    ),
];

/// Something that is on or off, as a button.
pub(in crate::page) struct ToggleView {
    pub element: HtmlElement,
    pub is_on: bool,
}

/// What stands in a widget, by a selector.
fn part<T: JsCast>(root: &HtmlElement, selector: &str) -> Result<T, Error> {
    let found = root.query_selector(selector)?;
    found
        .and_then(|found| found.dyn_into().ok())
        .ok_or(Error::Missing("part of the find widget"))
}

fn enable(element: &HtmlElement, is_enabled: bool) -> Result<(), Error> {
    element
        .class_list()
        .toggle_with_force("disabled", !is_enabled)?;
    element.set_attribute("aria-disabled", &(!is_enabled).to_string())?;
    element.set_tab_index(if is_enabled { 0 } else { -1 });
    Ok(())
}

impl ToggleView {
    fn html(icon: &str, label: &str) -> String {
        format!(
            "<div class=\"monaco-custom-toggle codicon codicon-{icon}\" tabindex=\"0\" role=\"checkbox\" \
             aria-checked=\"false\" aria-label=\"{label}\" style=\"color: inherit;\"></div>"
        )
    }

    fn new(root: &HtmlElement, icon: &str) -> Result<Self, Error> {
        Ok(Self {
            element: part(root, &format!(".codicon-{icon}"))?,
            is_on: false,
        })
    }

    pub(in crate::page) fn turn(&mut self, is_on: bool) -> Result<(), Error> {
        if self.is_on == is_on {
            return Ok(());
        }
        self.is_on = is_on;
        self.element
            .class_list()
            .toggle_with_force("checked", is_on)?;
        self.element
            .set_attribute("aria-checked", &is_on.to_string())?;
        let style = self.element.style();
        for (name, value) in ON {
            if is_on {
                style.set_property(name, value)?;
            } else {
                style.remove_property(name)?;
            }
        }
        if !is_on {
            style.set_property("color", "inherit")?;
        }
        Ok(())
    }
}

/// How is searched, by which of the toggles are on.
pub(in crate::page) fn flags_of(toggles: &[ToggleView; 3]) -> Flags {
    let [case, whole_words, is_pattern] = [0, 1, 2].map(|index: usize| toggles[index].is_on);
    Flags {
        matching: Matching { case, whole_words },
        is_pattern,
    }
}

fn turn_all(toggles: &mut [ToggleView; 3], flags: Flags) -> Result<(), Error> {
    let Matching { case, whole_words } = flags.matching;
    for (toggle, is_on) in toggles
        .iter_mut()
        .zip([case, whole_words, flags.is_pattern])
    {
        toggle.turn(is_on)?;
    }
    Ok(())
}

fn toggles_in(root: &HtmlElement) -> Result<[ToggleView; 3], Error> {
    let toggle = |index: usize| ToggleView::new(root, TOGGLES[index].1);
    Ok([toggle(0)?, toggle(1)?, toggle(2)?])
}

/// The box that says what is wrong with a pattern.
struct Message {
    view: HtmlElement,
    frame: HtmlElement,
    words: HtmlElement,
}

pub(in crate::page) struct FindView {
    pub root: HtmlElement,
    /// Where is typed what to look for.
    pub field: HtmlTextAreaElement,
    input: HtmlElement,
    /// The frame around the field.
    frame: HtmlElement,
    /// As high as the lines of the field are.
    mirror: HtmlElement,
    count: HtmlElement,
    pub toggles: [ToggleView; 3],
    pub previous: HtmlElement,
    pub next: HtmlElement,
    pub scope: ToggleView,
    pub close: HtmlElement,
    pub sash: HtmlElement,
    /// The small widget.
    pub options: HtmlElement,
    pub option_toggles: [ToggleView; 3],
    pub is_visible: bool,
    /// Which of two names the toggles were lit up by last. The browser starts over only for another name.
    is_second_light: bool,
    /// It was made wider or narrower by hand.
    pub is_resized: bool,
    pub height: i64,
    field_height: i32,
    problem: Option<String>,
    message: Option<Message>,
    /// The tab stops it had when it was closed.
    tab_stops: Vec<(HtmlElement, Option<String>)>,
}

impl FindView {
    /// Makes both widgets, and adds them to the parts over a text.
    pub(in crate::page) fn new(
        overlay: &HtmlElement,
        system: System,
        flags: Flags,
    ) -> Result<Self, Error> {
        let make = |class: &str| -> Result<HtmlElement, Error> {
            let element = document()?.create_element("div")?;
            element.set_class_name(class);
            element.dyn_into().map_err(|_| Error::Missing("element"))
        };
        let toggles: String = TOGGLES
            .map(|(button, icon, name)| {
                ToggleView::html(icon, &format!("{name}{}", key_label(button, system)))
            })
            .concat();
        let button = |button: Labeled, icon: &str, name: &str| {
            format!(
                "<div tabindex=\"0\" class=\"button codicon codicon-{icon}\" role=\"button\" aria-label=\"{name}{}\"></div>",
                key_label(button, system)
            )
        };
        let previous = button(Labeled::Previous, "find-previous-match", "Previous Match");
        let next = button(Labeled::Next, "find-next-match", "Next Match");
        let close = button(Labeled::Close, "widget-close", "Close");
        let label = format!("Find in Selection{}", key_label(Labeled::Scope, system));
        let scope = ToggleView::html("find-selection", &label);
        let mac = if system == System::Mac { " mac" } else { "" };

        let root = make("editor-widget find-widget")?;
        for (name, value) in [
            ("aria-hidden", "true"),
            ("aria-label", "Find / Replace"),
            ("role", "dialog"),
            ("widgetid", "editor.contrib.findWidget"),
        ] {
            root.set_attribute(name, value)?;
        }
        root.style()
            .set_css_text(&format!("width: {WIDTH}px; position: absolute;"));
        root.set_inner_html(&format!(
            "<div class=\"find-part\"><div class=\"monaco-findInput\">\
             <div class=\"monaco-scrollable-element \" role=\"presentation\" style=\"position: relative; overflow: hidden;\">\
             <div class=\"monaco-inputbox idle\" style=\"overflow: hidden; background-color: \
             var(--vscode-input-background); color: var(--vscode-input-foreground); border: 1px solid \
             var(--vscode-input-border, transparent);\"><div class=\"ibwrapper\">\
             <textarea class=\"input empty\" autocorrect=\"off\" autocapitalize=\"off\" spellcheck=\"false\" \
             wrap=\"off\" aria-label=\"Find\" placeholder=\"{PLACEHOLDER}\" style=\"background-color: inherit; \
             color: var(--vscode-input-foreground); width: calc(100% - {TOGGLES_WIDTH}px);\"></textarea>\
             <div class=\"mirror\" style=\"white-space: pre; overflow-wrap: initial; padding-right: \
             {TOGGLES_WIDTH}px;\">&nbsp;</div></div></div></div>\
             <div class=\"controls\">{toggles}</div></div>\
             <div class=\"find-actions\"><div class=\"matchesCount\"></div>{previous}{next}{scope}</div></div>{close}\
             <div class=\"monaco-sash{mac} vertical\" style=\"width: 2px; left: -1px;\"></div>"
        ));
        let options = make("findOptionsWidget")?;
        for (name, value) in [
            ("role", "presentation"),
            ("aria-hidden", "true"),
            ("widgetid", "editor.contrib.findOptionsWidget"),
        ] {
            options.set_attribute(name, value)?;
        }
        options.style().set_css_text(&format!(
            "display: none; top: 0px; z-index: 12; position: absolute; right: {RIGHT}px;"
        ));
        options.set_inner_html(&toggles);
        overlay.append_child(&root)?;
        overlay.append_child(&options)?;
        let mut view = Self {
            field: part(&root, "textarea")?,
            input: part(&root, ".monaco-findInput")?,
            frame: part(&root, ".monaco-inputbox")?,
            mirror: part(&root, ".mirror")?,
            count: part(&root, ".matchesCount")?,
            toggles: toggles_in(&root)?,
            previous: part(&root, ".codicon-find-previous-match")?,
            next: part(&root, ".codicon-find-next-match")?,
            scope: ToggleView::new(&root, "find-selection")?,
            close: part(&root, ".codicon-widget-close")?,
            sash: part(&root, ".monaco-sash")?,
            option_toggles: toggles_in(&options)?,
            root,
            options,
            is_visible: false,
            is_second_light: false,
            is_resized: false,
            height: 0,
            field_height: -1,
            problem: None,
            message: None,
            tab_stops: Vec::new(),
        };
        view.turn_toggles(flags)?;
        view.lay_out_field()?;
        Ok(view)
    }

    pub(in crate::page) fn turn_toggles(&mut self, flags: Flags) -> Result<(), Error> {
        turn_all(&mut self.toggles, flags)?;
        turn_all(&mut self.option_toggles, flags)
    }

    /// Lights up the three toggles for a moment: `highlightFindOptions`.
    pub(in crate::page) fn light_toggles(&mut self) -> Result<(), Error> {
        let classes = self.input.class_list();
        let (old, new) = if self.is_second_light {
            ("highlight-1", "highlight-0")
        } else {
            ("highlight-0", "highlight-1")
        };
        self.is_second_light = !self.is_second_light;
        classes.remove_1(old)?;
        Ok(classes.add_1(new)?)
    }

    pub(in crate::page) fn has_field_focus(&self) -> bool {
        let active = document().ok().and_then(|page| page.active_element());
        active.is_some_and(|active| active == **self.field)
    }

    /// `_updateButtons`
    pub(in crate::page) fn enable(&self, find: &Find, has_selection: bool) -> Result<(), Error> {
        let is_visible = self.is_visible;
        self.input
            .class_list()
            .toggle_with_force("disabled", !is_visible)?;
        self.field.set_disabled(!is_visible);
        for toggle in &self.toggles {
            enable(&toggle.element, is_visible)?;
        }
        self.enable_scope(has_selection)?;
        enable(&self.close, is_visible)?;
        let has_matches = is_visible && !find.text().is_empty() && find.place().1 > 0;
        enable(&self.previous, has_matches)?;
        enable(&self.next, has_matches)
    }

    pub(in crate::page) fn enable_scope(&self, has_selection: bool) -> Result<(), Error> {
        let is_enabled = self.is_visible && (self.scope.is_on || has_selection);
        enable(&self.scope.element, is_enabled)
    }

    // The field

    /// Shows a text in the field. Returns whether the widget is as high as before.
    pub(in crate::page) fn show_text(&mut self, text: &str) -> Result<bool, Error> {
        if self.field.value() == text {
            return Ok(true);
        }
        self.field.set_value(text);
        self.see_text()
    }

    /// Follows what the field has now: `onValueChange`. Returns whether the widget is as high as before.
    pub(in crate::page) fn see_text(&mut self) -> Result<bool, Error> {
        self.validate()?;
        let text = self.field.value();
        let shown = if text.ends_with('\n') {
            format!("{text} ")
        } else {
            text.clone()
        };
        // A form feed has no height of its own.
        let is_blank = shown.chars().all(|character| character == '\u{C}');
        self.mirror
            .set_text_content(Some(if is_blank { "\u{A0}" } else { &shown }));
        let is_same = self.lay_out_field()?;
        self.field
            .class_list()
            .toggle_with_force("empty", text.is_empty())?;
        Ok(is_same)
    }

    /// Makes the field as high as its lines, and the widget with it. Returns whether that is as high as before.
    pub(in crate::page) fn lay_out_field(&mut self) -> Result<bool, Error> {
        let height = self.mirror.offset_height();
        if self.field_height != height {
            self.field_height = height;
            let height = height.min(HIGHEST_FIELD);
            self.field
                .style()
                .set_property("height", &format!("{height}px"))?;
        }
        self.lay_out_message()?;
        // With the frame of the field, and what is above and below that.
        let height = i64::from(self.field_height.min(HIGHEST_FIELD)) + 10;
        if self.height == height {
            return Ok(true);
        }
        self.height = height;
        self.root
            .style()
            .set_property("height", &format!("{height}px"))?;
        Ok(false)
    }

    /// Writes a line feed at the cursor.
    pub(in crate::page) fn break_line(&mut self) -> Result<(), Error> {
        // A textarea always has both.
        let start = self.field.selection_start()?.unwrap_or(0);
        let end = self.field.selection_end()?.unwrap_or(start);
        let place = |offset: u32| usize::try_from(offset).unwrap_or(0);
        let units: Vec<u16> = self.field.value().encode_utf16().collect();
        let text = [&units[..place(start)], &[0x0A], &units[place(end)..]].concat();
        self.field.set_value(&String::from_utf16_lossy(&text));
        Ok(self.field.set_selection_range(start + 1, start + 1)?)
    }

    /// Whether the cursor of the field has another line above it, or below.
    pub(in crate::page) fn has_line(&self, is_down: bool) -> Result<bool, Error> {
        let text = self.field.value();
        let length = u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX);
        let is_inside = if is_down {
            let end = self.field.selection_end()?.unwrap_or(0);
            end < length
        } else {
            self.field.selection_start()?.unwrap_or(0) > 0
        };
        Ok(text.contains('\n') && is_inside)
    }

    /// Hears that the field got the focus or lost it.
    pub(in crate::page) fn see_focus(&mut self, has_history: bool) -> Result<(), Error> {
        let has_focus = self.has_field_focus();
        self.frame
            .class_list()
            .toggle_with_force("synthetic-focus", has_focus)?;
        self.show_message(has_focus)?;
        if has_focus {
            self.name_history(has_history);
        } else {
            self.field.set_placeholder(PLACEHOLDER);
        }
        Ok(())
    }

    /// Says in the empty field that there are earlier searches.
    pub(in crate::page) fn name_history(&self, has_history: bool) {
        if has_history {
            self.field.set_placeholder(PLACEHOLDER_WITH_HISTORY);
        }
    }

    // What is wrong with a pattern

    pub(in crate::page) fn validate(&mut self) -> Result<(), Error> {
        let text = self.field.value();
        let is_pattern = self.toggles[2].is_on && !text.is_empty();
        match is_pattern.then(|| problem(&text)).flatten() {
            Some(problem) => {
                self.field.set_attribute("aria-invalid", "true")?;
                if self.problem.as_ref() == Some(&problem) {
                    return Ok(());
                }
                self.problem = Some(problem);
                let classes = self.frame.class_list();
                classes.remove_1("idle")?;
                classes.add_1("error")?;
                let border = "1px solid var(--vscode-inputValidation-errorBorder, transparent)";
                self.frame.style().set_property("border", border)?;
                self.show_message(self.has_field_focus())
            }
            None if self.field.has_attribute("aria-invalid") => {
                self.field.remove_attribute("aria-invalid")?;
                self.forget_problem()
            }
            None => Ok(()),
        }
    }

    /// `hideMessage`
    pub(in crate::page) fn forget_problem(&mut self) -> Result<(), Error> {
        self.problem = None;
        let classes = self.frame.class_list();
        classes.remove_1("error")?;
        classes.add_1("idle")?;
        let border = "1px solid var(--vscode-input-border, transparent)";
        self.frame.style().set_property("border", border)?;
        self.show_message(false)
    }

    fn show_message(&mut self, is_shown: bool) -> Result<(), Error> {
        let Some(problem) = self.problem.as_ref().filter(|_| is_shown) else {
            if let Some(message) = &self.message {
                message.view.style().set_property("display", "none")?;
                message.view.set_attribute("aria-hidden", "true")?;
            }
            return Ok(());
        };
        let message = match self.message.take() {
            Some(message) => message,
            None => self.new_message()?,
        };
        message.words.set_text_content(Some(problem));
        message.view.style().remove_property("display")?;
        message.view.remove_attribute("aria-hidden")?;
        tell(Urgency::Alert, &format!("Info: {problem}"))?;
        self.message = Some(message);
        self.lay_out_message()
    }

    fn new_message(&self) -> Result<Message, Error> {
        let view = context_view("bottom right", "2575")?;
        view.element.set_inner_html(
            "<div class=\"monaco-inputbox-container\"><span class=\"monaco-inputbox-message error\" \
             style=\"background-color: var(--vscode-inputValidation-errorBackground); color: \
             var(--vscode-inputValidation-errorForeground); border: 1px solid \
             var(--vscode-inputValidation-errorBorder);\"></span></div>",
        );
        let outer = self.root.closest(".editor")?;
        let outer = outer.ok_or(Error::Missing("viewer around the find widget"))?;
        outer.append_child(&view.element)?;
        Ok(Message {
            frame: part(&view.element, ".monaco-inputbox-container")?,
            words: part(&view.element, ".monaco-inputbox-message")?,
            view: view.element,
        })
    }

    /// Puts the message under the field, as wide as that.
    fn lay_out_message(&self) -> Result<(), Error> {
        let (Some(message), Some(_)) = (&self.message, &self.problem) else {
            return Ok(());
        };
        let outer = message.view.parent_element();
        let outer = outer.ok_or(Error::Missing("parent of the message"))?;
        let width = self.frame.offset_width();
        message
            .frame
            .style()
            .set_property("width", &format!("{width}px"))?;
        let (own, field) = (
            outer.get_bounding_client_rect(),
            self.frame.get_bounding_client_rect(),
        );
        let top = on_pixels(field.bottom(), None)? - own.top();
        let left = on_pixels(field.left(), None)? - own.left();
        let style = message.view.style();
        style.set_property("top", &format!("{top}px"))?;
        Ok(style.set_property("left", &format!("{left}px"))?)
    }

    // Its size

    /// Fits the widget into a text of this width: `_tryUpdateWidgetWidth`. The field does not wrap, so its height
    /// stays.
    pub(in crate::page) fn fit(
        &mut self,
        width: i64,
        content: i64,
        count_width: i64,
    ) -> Result<(), Error> {
        if !self.is_visible {
            return Ok(());
        }
        let classes = self.root.class_list();
        classes.toggle_with_force("hiddenEditor", content <= 0)?;
        if content <= 0 {
            return Ok(());
        }
        let widest = format!("{}px", width - RIGHT - LEFT);
        if self.is_resized && i64::from(self.root.offset_width()) > WIDTH {
            self.root.style().set_property("max-width", &widest)?;
            return Ok(());
        }
        let without_count = WIDTH + RIGHT - count_width;
        let is_collapsed = without_count >= width + 50;
        let is_narrow = without_count >= width;
        classes.toggle_with_force("collapsed-find-widget", is_collapsed)?;
        classes.toggle_with_force("narrow-find-widget", is_narrow)?;
        classes.toggle_with_force("reduced-find-widget", WIDTH + RIGHT >= width)?;
        if !is_narrow && !is_collapsed {
            self.root.style().set_property("max-width", &widest)?;
        }
        let padding = if is_collapsed { 0 } else { TOGGLES_WIDTH };
        let field_width = format!("calc(100% - {padding}px)");
        self.field.style().set_property("width", &field_width)?;
        self.mirror
            .style()
            .set_property("padding-right", &format!("{padding}px"))?;
        self.lay_out_field()?;
        Ok(())
    }

    // What was found

    /// Says which match it is, of how many: `_updateMatchesCount`. Returns how wide that is.
    pub(in crate::page) fn count(
        &self,
        find: &Find,
        text: &Text,
        least_width: i64,
    ) -> Result<i64, Error> {
        let has_none = !find.text().is_empty() && find.place().1 == 0;
        self.root
            .class_list()
            .toggle_with_force("no-results", has_none)?;
        self.count
            .style()
            .set_property("min-width", &format!("{least_width}px"))?;
        let counted = Counted::new(find.place(), find.text(), find.current(), text);
        self.count.set_title(&counted.title);
        self.count.set_text_content(Some(&counted.shown));
        tell(Urgency::Alert, &counted.told)?;
        Ok(i64::from(self.count.client_width()).max(least_width))
    }

    // Tab stops

    fn stops(&self) -> Vec<HtmlElement> {
        let field: &HtmlElement = &self.field;
        let toggles = self.toggles.iter().map(|toggle| &toggle.element);
        let buttons = [&self.previous, &self.next, &self.scope.element, &self.close];
        let all = std::iter::once(field).chain(toggles).chain(buttons);
        all.cloned().collect()
    }

    /// Takes every tab stop away while it is closed.
    pub(in crate::page) fn close_tab_stops(&mut self) -> Result<(), Error> {
        for element in self.stops() {
            let old = element.get_attribute("tabindex");
            element.set_attribute("tabindex", "-1")?;
            self.tab_stops.push((element, old));
        }
        Ok(())
    }

    /// Gives them back as they were. The buttons were turned off by then, so Tab passes them until their next change.
    /// Kept.
    pub(in crate::page) fn open_tab_stops(&mut self) -> Result<(), Error> {
        for (element, old) in self.tab_stops.drain(..) {
            match old {
                Some(old) => element.set_attribute("tabindex", &old)?,
                None => element.remove_attribute("tabindex")?,
            }
        }
        Ok(())
    }
}
