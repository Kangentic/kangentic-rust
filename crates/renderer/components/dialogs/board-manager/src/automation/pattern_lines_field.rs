//! The patterns of a Text match, each on a line of its own. The keys move between the lines, split them and join
//! them, as in a text area.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::automations::final_line_match::split_pattern_lines;
use kangentic_shared_domain::js;
use kangentic_ui_common::fields::template_text_field::TemplateTextFieldInsert;
use kangentic_ui_common::page::{self, WebEvent};
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::{ClipboardEvent as WebClipboardEvent, HtmlInputElement};

/// A place in the text: a line, and a count of UTF-16 units in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Caret {
    line: usize,
    offset: usize,
}

/// The inputs, and where the keyboard goes next.
#[derive(Default)]
struct Lines {
    inputs: RefCell<Vec<Option<HtmlInputElement>>>,
    /// Where the caret goes once the lines are drawn again.
    pending: Cell<Option<Caret>>,
    /// Where an inserted text goes. The original sees the caret move only on a key, a mouse button or the keyboard's
    /// arrival. So after an edit has put the caret in the middle of a line, a second insert goes to the line's end.
    last: Cell<Caret>,
    /// What was selected at the last look. `None` since the keyboard came or went.
    seen: Cell<Option<(usize, usize)>>,
}

impl Lines {
    fn keep(&self, line: usize, event: &MountedEvent) {
        let mut inputs = self.inputs.borrow_mut();
        if inputs.len() <= line {
            inputs.resize(line + 1, None);
        }
        inputs[line] = page::mounted(event).and_then(|element| element.dyn_into().ok());
    }

    fn input(&self, line: usize) -> Option<HtmlInputElement> {
        self.inputs.borrow().get(line).cloned().flatten()
    }

    fn focus(&self, caret: Caret) {
        if let Some(input) = self.input(caret.line) {
            page::focus(&input);
            let offset = u32::try_from(caret.offset).unwrap_or(u32::MAX);
            // Fails only for an input with no text in it.
            let _ = input.set_selection_range(offset, offset);
        }
    }

    fn remember(&self, line: usize) {
        let offset = self.selection(line).0;
        self.last.set(Caret { line, offset });
    }

    /// True when the selection of the line is another than at the last look.
    fn is_new_selection(&self, line: usize) -> bool {
        let selection = self.selection(line);
        self.seen.replace(Some(selection)) != Some(selection)
    }

    /// The line that has the keyboard.
    fn focused(&self) -> Option<usize> {
        let focused = page::focused()?;
        let inputs = self.inputs.borrow();
        let is_focused = |input: &Option<HtmlInputElement>| {
            input
                .as_ref()
                .is_some_and(|input| input.is_same_node(Some(&focused)))
        };
        inputs.iter().position(is_focused)
    }

    /// The ends of what is selected in a line.
    fn selection(&self, line: usize) -> (usize, usize) {
        let place = |end: Result<Option<u32>, _>| end.ok().flatten().map(|end| end as usize);
        let input = self.input(line);
        let start = input
            .as_ref()
            .and_then(|input| place(input.selection_start()));
        let end = input
            .as_ref()
            .and_then(|input| place(input.selection_end()));
        let start = start.unwrap_or_default();
        (start, end.unwrap_or(start))
    }
}

/// What stands before and after a selection.
fn around(text: &str, (start, end): (usize, usize)) -> (&str, &str) {
    let length = js::length(text);
    (
        js::first_units(text, start),
        js::last_units(text, length.saturating_sub(end)),
    )
}

/// What a key makes of the lines.
#[derive(Debug, PartialEq)]
enum Edit {
    Change(Vec<String>, Caret),
    Move(Caret),
}

/// `None` leaves the key to the input.
fn edit_of_key(
    event: &KeyboardEvent,
    lines: &[String],
    line: usize,
    selection: (usize, usize),
) -> Option<Edit> {
    let (start, end) = selection;
    let text = lines.get(line)?;
    let held = event.modifiers();
    let has_shortcut = held.ctrl() || held.meta() || held.alt();
    let above = line.checked_sub(1).and_then(|above| lines.get(above));
    let below = lines.get(line + 1);
    let is_plain_arrow = !has_shortcut && !held.shift();
    let mut next = lines.to_vec();
    match event.key() {
        Key::Enter if !has_shortcut => {
            let (before, after) = around(text, selection);
            next.splice(line..=line, [before.to_owned(), after.to_owned()]);
            let caret = Caret {
                line: line + 1,
                offset: 0,
            };
            Some(Edit::Change(next, caret))
        }
        Key::Backspace if start == end && start == 0 => {
            let above = above?;
            let caret = Caret {
                line: line - 1,
                offset: js::length(above),
            };
            next.splice(line - 1..=line, [format!("{above}{text}")]);
            Some(Edit::Change(next, caret))
        }
        Key::Delete if start == end && start == js::length(text) => {
            next.splice(line..=line + 1, [format!("{text}{}", below?)]);
            Some(Edit::Change(
                next,
                Caret {
                    line,
                    offset: start,
                },
            ))
        }
        Key::ArrowUp if is_plain_arrow => Some(Edit::Move(Caret {
            offset: start.min(js::length(above?)),
            line: line - 1,
        })),
        Key::ArrowDown if is_plain_arrow => Some(Edit::Move(Caret {
            offset: start.min(js::length(below?)),
            line: line + 1,
        })),
        _ => None,
    }
}

/// The lines with a text of more than one line pasted into one of them.
fn pasted(
    lines: &[String],
    line: usize,
    selection: (usize, usize),
    text: &str,
) -> Option<(Vec<String>, Caret)> {
    let mut pasted: Vec<String> = split_pattern_lines(text)
        .into_iter()
        .map(str::to_owned)
        .collect();
    if pasted.len() < 2 {
        return None;
    }
    let (before, after) = around(lines.get(line)?, selection);
    pasted.first_mut()?.insert_str(0, before);
    let last = pasted.last_mut()?;
    let offset = js::length(last);
    last.push_str(after);
    let caret = Caret {
        line: line + pasted.len() - 1,
        offset,
    };
    let mut next = lines.to_vec();
    next.splice(line..=line, pasted);
    Some((next, caret))
}

/// `value` is the lines with a line break between them, as the database has it.
#[component]
pub fn PatternLinesField(
    value: String,
    onchange: EventHandler<String>,
    placeholder: String,
    disabled: bool,
    #[props(into)] test_id: String,
    /// A control is joined to its right end.
    #[props(default)]
    joined_right: bool,
    /// Stands in the field, at the right end of the first line.
    end_adornment: Option<Element>,
    /// Puts a text where the caret of the line is that had the keyboard last.
    insert: Option<TemplateTextFieldInsert>,
    aria_label: Option<String>,
) -> Element {
    let inputs = use_hook(|| Rc::new(Lines::default()));
    let lines: Rc<Vec<String>> = Rc::new(value.split('\n').map(str::to_owned).collect());

    let commit = use_callback({
        let inputs = Rc::clone(&inputs);
        move |(next, caret): (Vec<String>, Option<Caret>)| {
            inputs.pending.set(caret);
            onchange.call(next.join("\n"));
        }
    });
    let insert_at_caret = use_callback({
        let (inputs, lines) = (Rc::clone(&inputs), Rc::clone(&lines));
        move |text: String| {
            let last = inputs.last.get();
            let line = last.line.min(lines.len() - 1);
            let offset = last.offset.min(js::length(&lines[line]));
            let mut next = lines.to_vec();
            let (before, after) = around(&lines[line], (offset, offset));
            next[line] = format!("{before}{text}{after}");
            let offset = offset + js::length(&text);
            inputs.last.set(Caret { line, offset });
            commit.call((next, Some(Caret { line, offset })));
        }
    });
    if let Some(mut insert) = insert {
        insert.set(Some(insert_at_caret));
    }
    use_drop(move || {
        // The one who made it can be gone by now.
        if let Some(mut insert) = insert
            && let Ok(mut place) = insert.try_write()
        {
            *place = None;
        }
    });
    use_effect_on(value, {
        let inputs = Rc::clone(&inputs);
        move |_| {
            if let Some(caret) = inputs.pending.take() {
                inputs.focus(caret);
            }
        }
    });

    let handle_key = use_callback({
        let (inputs, lines) = (Rc::clone(&inputs), Rc::clone(&lines));
        move |(event, line): (KeyboardEvent, usize)| {
            let is_new = inputs.is_new_selection(line);
            // A character that is being composed owns its keys.
            let edit = (!event.is_composing())
                .then(|| edit_of_key(&event, &lines, line, inputs.selection(line)))
                .flatten();
            if edit.is_some() {
                event.prevent_default();
            }
            match edit {
                Some(Edit::Change(next, caret)) => commit.call((next, Some(caret))),
                Some(Edit::Move(caret)) => inputs.focus(caret),
                None => {}
            }
            if is_new {
                inputs.remember(line);
            }
        }
    });
    let handle_paste = use_callback({
        let (inputs, lines) = (Rc::clone(&inputs), Rc::clone(&lines));
        move |(event, line): (ClipboardEvent, usize)| {
            let clipboard = event
                .web()
                .and_then(|event| event.dyn_into::<WebClipboardEvent>().ok())
                .and_then(|event| event.clipboard_data());
            // A kind it does not have reads as nothing.
            let text = clipboard.and_then(|clipboard| clipboard.get_data("text/plain").ok());
            let text = text.unwrap_or_default();
            if let Some((next, caret)) = pasted(&lines, line, inputs.selection(line), &text) {
                event.prevent_default();
                commit.call((next, Some(caret)));
            }
        }
    });
    let handle_input = use_callback({
        let lines = Rc::clone(&lines);
        move |(line, typed): (usize, String)| {
            let mut next = lines.to_vec();
            next[line] = typed;
            commit.call((next, None));
        }
    });

    // The mouse can let go outside the field.
    for name in ["mouseup", "contextmenu", "dragend"] {
        let inputs = Rc::clone(&inputs);
        page::use_document_bubble(true, name, move |_| {
            if let Some(line) = inputs.focused()
                && inputs.is_new_selection(line)
            {
                inputs.remember(line);
            }
        });
    }

    let has_adornment = end_adornment.is_some();
    let placeholder = (lines.len() == 1).then_some(placeholder);
    rsx! {
        div {
            role: "group",
            "aria-label": aria_label.unwrap_or_else(|| t!("Text match")),
            "data-testid": test_id.clone(),
            class: "relative flex w-full flex-col overflow-hidden rounded border border-edge-input bg-surface-control focus-within:border-accent",
            class: if joined_right { "rounded-r-none" },
            class: if disabled { "opacity-50" },
            if let Some(end_adornment) = end_adornment {
                span { class: "absolute right-2 top-[8px] z-[1] flex", {end_adornment} }
            }
            for (index , line) in lines.iter().enumerate() {
                input {
                    key: "{index}",
                    onmounted: {
                        let inputs = Rc::clone(&inputs);
                        move |event| inputs.keep(index, &event)
                    },
                    "data-testid": "{test_id}-line",
                    "aria-label": t!("Text match, line {lineNumber}", lineNumber = index + 1),
                    value: line.clone(),
                    placeholder: placeholder.clone(),
                    disabled,
                    spellcheck: "false",
                    oninput: move |event| handle_input.call((index, event.value())),
                    onkeydown: move |event| handle_key.call((event, index)),
                    onkeyup: {
                        let inputs = Rc::clone(&inputs);
                        move |_| inputs.remember(index)
                    },
                    onfocusin: {
                        let inputs = Rc::clone(&inputs);
                        move |_| {
                            inputs.seen.set(None);
                            inputs.remember(index);
                        }
                    },
                    onfocusout: {
                        let inputs = Rc::clone(&inputs);
                        move |_| inputs.seen.set(None)
                    },
                    onpaste: move |event| handle_paste.call((event, index)),
                    class: "min-w-0 border-0 border-b border-edge-input bg-transparent px-3 py-1.5 text-sm text-fg-tertiary placeholder-fg-muted outline-none last:border-b-0 disabled:cursor-not-allowed",
                    class: if has_adornment && index == 0 { "pr-8" },
                }
            }
        }
    }
}
