//! What is done with the elements of a selector, and what is read from them.
//!
//! Whatever needs one element fails when there are more, and waits when there is none yet.
use std::time::{Duration, Instant};

use _rustwright::{RustwrightAct, RustwrightPointer, RwError, decode_wire_value};
use serde_json::{Value, json};

use crate::page::{Button, sleep_until_next_look, unless_loading};
use crate::{Check, Error, Page, Result, Unmet};

/// Where an element is, from the left upper corner of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn middle(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// How an element is clicked. `Click::default()` is once, with the left button, in its middle.
#[derive(Clone, Copy, Debug)]
pub struct Click {
    pub button: Button,
    pub count: i64,
    /// From the left upper corner of the element.
    pub position: Option<(f64, f64)>,
    /// Does not wait until the element is visible, enabled, still and uncovered.
    pub force: bool,
}

impl Default for Click {
    fn default() -> Self {
        Self {
            button: Button::Left,
            count: 1,
            position: None,
            force: false,
        }
    }
}

/// Stands in a selector between a frame and what is looked for inside of it.
const ENTER_FRAME: &str = " >> internal:control=enter-frame >> ";

/// Before each body below. A body ends with what it did, or with what it still waits for, or with why it will never do it.
const ONE: &str = "
if (matches.length > 1) return ['never', `strict mode violation: ${matches.length} elements`];
if (!el || !el.isConnected) return ['wait', 'there is no such element'];
";

/// The control that is meant, as soon as somebody could use it.
const USABLE: &str = "
if (!visible(el)) return ['wait', 'element is not visible'];
const control = controlOf(el);
if (inertState(control)) return ['wait', 'element is inert'];
if (disabledState(control)) return ['wait', 'element is not enabled'];
";

/// Selects all that stands there, so that the text put in next replaces it. A field whose text has a form of its own, such as a
/// date, takes it at once. This runs beside the page, so a page that watches `value` sees a change that is not its own.
const FILL: &str = "
const readonly = readonlyState(control);
if (readonly === null) return ['never', 'Element is not an <input>, <textarea>, <select> or [contenteditable] and does not have a role allowing [aria-readonly]'];
if (readonly) return ['wait', 'element is not editable'];
const tag = control.localName;
if (tag === 'input') {
  const type = control.type.toLowerCase();
  const isSet = ['color', 'date', 'time', 'datetime-local', 'month', 'range', 'week'].includes(type);
  if (!isSet && !['', 'email', 'number', 'password', 'search', 'tel', 'text', 'url'].includes(type)) return ['never', `Input of type \"${type}\" cannot be filled`];
  if (type === 'number' && isNaN(Number(text.trim()))) return ['never', 'Cannot type text into input[type=number]'];
  if (isSet) {
    control.focus();
    control.value = text.trim();
    control.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
    control.dispatchEvent(new Event('change', { bubbles: true }));
    return ['done', null];
  }
  control.select();
  control.focus();
  return ['done', text];
}
if (tag === 'textarea') {
  control.selectionStart = 0;
  control.selectionEnd = control.value.length;
  control.focus();
  return ['done', text];
}
if (!control.isContentEditable) return ['never', 'Element is not an <input>, <textarea> or [contenteditable] element'];
let outermost = control;
while (outermost.parentElement?.isContentEditable) outermost = outermost.parentElement;
outermost.focus();
const range = control.ownerDocument.createRange();
range.selectNodeContents(control);
const selection = control.ownerDocument.defaultView.getSelection();
selection?.removeAllRanges();
selection?.addRange(range);
return ['done', text];
";

const FOCUS: &str = "
const active = el.getRootNode().activeElement;
const hadFocus = active === el && el.ownerDocument.hasFocus();
if (el.isContentEditable && !hadFocus) active?.blur?.();
el.focus();
// The first call can end in a page that had no focus itself.
el.focus();
if (atStart && !hadFocus && el.localName === 'input') {
  // Some kinds, such as a date, have no selection.
  try { el.setSelectionRange(0, 0); } catch {}
}
return ['done', null];
";

const IS_CHECKED: &str = "
const { valid, checked } = checkedState(controlOf(el));
return valid ? ['done', checked] : ['never', 'Not a checkbox or radio button'];
";

const SELECT: &str = "
if (control.localName !== 'select') return ['never', 'Element is not a <select> element'];
const joined = (words) => words.replace(/[\\u200b\\u00ad]/g, '').trim().replace(/\\s+/g, ' ');
const option = [...control.options].find((one) => one.value === wanted || one.label === wanted || joined(one.label) === joined(wanted));
if (!option) return ['wait', 'did not find some options'];
if (disabledState(option)) return ['wait', 'option being selected is not enabled'];
if (control.multiple) for (const one of control.options) one.selected = one === option;
else control.value = undefined, option.selected = true;
control.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
control.dispatchEvent(new Event('change', { bubbles: true }));
return ['done', null];
";

const DISPATCH: &str = "
const kinds = [
  [/^(auxclick|click|dblclick|mouse\\w+)$/, MouseEvent], [/^(keydown|keyup|keypress|textInput)$/, KeyboardEvent],
  [/^touch(start|move|end|cancel)$/, window.TouchEvent], [/^(pointer\\w+|(got|lost)pointercapture)$/, PointerEvent],
  [/^(focus|blur)$/, FocusEvent], [/^(drag\\w*|drop)$/, DragEvent], [/^wheel$/, WheelEvent],
];
const Kind = kinds.find(([names]) => names.test(kind))?.[1] ?? Event;
el.dispatchEvent(new Kind(kind, { bubbles: true, cancelable: true, composed: true, ...init }));
return ['done', null];
";

impl Page {
    /// Runs a body on the one element, beside the scripts of the page, until it is done. Without `limit` left it says what the element
    /// still lacked.
    fn beside(&self, selector: &str, body: &str, limit: Duration) -> Result<Value> {
        let end = Instant::now() + limit;
        let script = format!("{ONE}{body}");
        let mut lacks = format!("waiting for locator('{selector}')");
        let mut turn = 0;
        while turn == 0 || sleep_until_next_look(turn - 1, end) {
            turn += 1;
            let left = end
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(1));
            let answer = self
                .engine()
                .evaluate_selector(selector, &script, true, left);
            let wire = match answer {
                Ok(wire) => Some(wire),
                Err(RwError::Timeout(_)) => break,
                Err(error) => unless_loading(error, false)?,
            };
            let answer = wire.map(|wire| decode_wire_value(&wire)).transpose()?;
            // No answer at all is `null`, and then the last one still says what was missing.
            let answer: Value =
                serde_json::from_str(answer.as_deref().unwrap_or("null")).map_err(RwError::from)?;
            let words = answer[1].as_str();
            match answer[0].as_str() {
                Some("done") => return Ok(answer[1].clone()),
                Some("never") => return Err(Error::Refused(words.unwrap_or_default().to_owned())),
                _ => {
                    lacks = words.map_or(lacks, |words| {
                        format!("waiting for locator('{selector}'): {words}")
                    });
                }
            }
        }
        Err(Error::Timeout {
            limit: limit.as_millis(),
            reason: lacks,
        })
    }

    /// Clicks on the element as soon as it is ready. When the pointer comes and something else is there by then, that hears nothing of
    /// the click, and it is tried again.
    pub fn click(&self, selector: &str, how: Click, limit: Duration) -> Result<()> {
        let pointer = RustwrightPointer {
            button: Some(how.button.name().to_owned()),
            click_count: how.count,
            position: how.position,
            modifiers: self.hands().modifiers,
            force: how.force,
        };
        let place = self.engine().point_at_selector(selector, &pointer, limit)?;
        self.hands().at = place;
        Ok(())
    }

    /// Moves the pointer to the element, and again when something else was there as it came.
    pub fn hover(&self, selector: &str, limit: Duration) -> Result<()> {
        let come = |x, y| self.mouse_move(x, y, 1);
        self.engine()
            .act_on_selector(selector, RustwrightAct::Move, limit, come)
            .map(drop)
    }

    /// Takes the one element by the mouse and lets it go over the other one.
    pub fn drag_and_drop(&self, source: &str, target: &str, limit: Duration) -> Result<()> {
        let end = Instant::now() + limit;
        let take = |x, y| {
            self.mouse_move(x, y, 1)?;
            self.mouse_down(Button::Left)
        };
        self.engine()
            .act_on_selector(source, RustwrightAct::Press, limit, take)?;
        // What is dragged can lie under the pointer, so nobody looks at what hears of the end.
        let nowhere = RustwrightPointer {
            button: None,
            ..RustwrightPointer::default()
        };
        let left = end.saturating_duration_since(Instant::now());
        let (x, y) = self.engine().point_at_selector(target, &nowhere, left)?;
        self.mouse_move(x, y, 1)?;
        self.mouse_up(Button::Left)
    }

    /// Replaces the text of a field, and says so to the page as if it was typed.
    pub fn fill(&self, selector: &str, text: &str, limit: Duration) -> Result<()> {
        let body = format!("const text = {};{USABLE}{FILL}", json!(text));
        match self.beside(selector, &body, limit)?.as_str() {
            None => Ok(()),
            Some("") => self.keyboard_press("Delete"),
            Some(text) => self.insert_text(text),
        }
    }

    fn focus_at(&self, selector: &str, at_start: bool, limit: Duration) -> Result<()> {
        let body = format!("const atStart = {at_start};{FOCUS}");
        self.beside(selector, &body, limit).map(drop)
    }

    pub fn focus(&self, selector: &str, limit: Duration) -> Result<()> {
        self.focus_at(selector, false, limit)
    }

    pub fn blur(&self, selector: &str, limit: Duration) -> Result<()> {
        self.beside(selector, "el.blur(); return ['done', null];", limit)
            .map(drop)
    }

    /// Gives the element the focus, and presses keys such as `Control+Enter`.
    pub fn press(&self, selector: &str, keys: &str, limit: Duration) -> Result<()> {
        self.focus_at(selector, true, limit)?;
        self.keyboard_press(keys)
    }

    /// Gives the element the focus, and types a text key by key.
    pub fn press_sequentially(&self, selector: &str, text: &str, limit: Duration) -> Result<()> {
        self.focus_at(selector, true, limit)?;
        self.keyboard_type(text)
    }

    pub fn is_checked(&self, selector: &str, limit: Duration) -> Result<bool> {
        Ok(self.beside(selector, IS_CHECKED, limit)? == true)
    }

    /// Clicks a box or a switch, unless it is as wanted already.
    pub fn set_checked(&self, selector: &str, checked: bool, limit: Duration) -> Result<()> {
        let end = Instant::now() + limit;
        if self.is_checked(selector, limit)? == checked {
            return Ok(());
        }
        let is_radio = "return ['done', controlOf(el).localName === 'input' && controlOf(el).type === 'radio'];";
        if !checked && self.beside(selector, is_radio, limit)? == true {
            let why = "Cannot uncheck radio button. Radio buttons can only be unchecked by selecting another radio button in the same group.";
            return Err(Error::Refused(why.to_owned()));
        }
        let left = || end.saturating_duration_since(Instant::now());
        self.click(selector, Click::default(), left())?;
        if self.is_checked(selector, left().max(Duration::from_millis(1)))? == checked {
            Ok(())
        } else {
            let why = "Clicking the checkbox did not change its state";
            Err(Error::Refused(why.to_owned()))
        }
    }

    /// Chooses the option with this value or this label.
    pub fn select_option(&self, selector: &str, option: &str, limit: Duration) -> Result<()> {
        let body = format!("const wanted = {};{USABLE}{SELECT}", json!(option));
        self.beside(selector, &body, limit).map(drop)
    }

    /// Makes an event of the class its name belongs to, such as a `MouseEvent` for `click`.
    pub fn dispatch_event(
        &self,
        selector: &str,
        kind: &str,
        init: &Value,
        limit: Duration,
    ) -> Result<()> {
        let init = if init.is_null() { &json!({}) } else { init };
        let body = format!("const kind = {}, init = {init};{DISPATCH}", json!(kind));
        self.beside(selector, &body, limit).map(drop)
    }

    /// Waits until the first element is `visible` or `attached`, or `hidden` or `detached`, which no element is too.
    pub fn wait_for_selector(
        &self,
        selector: &str,
        state: &str,
        is_strict: bool,
        limit: Duration,
    ) -> Result<()> {
        let (check, is_not) = match state {
            "visible" => (Check::Visible, false),
            "hidden" => (Check::Hidden, false),
            "attached" => (Check::Attached, false),
            "detached" => (Check::Attached, true),
            _ => return Err(Error::Refused(format!("no state is called {state}"))),
        };
        match self.look(selector, &check, is_not, is_strict, limit)? {
            Ok(()) => Ok(()),
            Err(Unmet { reason, .. }) => Err(Error::Timeout {
                limit: limit.as_millis(),
                reason: format!("waiting for locator('{selector}') to be {state} {reason}"),
            }),
        }
    }

    /// Reads something from all elements right now. `body` sees them as `matches`.
    fn read_all(&self, selector: &str, body: &str) -> Result<Value> {
        let limit = Duration::from_secs(30);
        let wire = self
            .engine()
            .evaluate_selector(selector, body, false, limit)?;
        Ok(serde_json::from_str(&decode_wire_value(&wire)?).map_err(RwError::from)?)
    }

    /// Right now, without waiting.
    pub fn is_visible(&self, selector: &str) -> Result<bool> {
        let body = "return matches.length > 1 ? matches.length : !!el && visible(el);";
        match self.read_all(selector, body)? {
            Value::Number(count) => Err(Error::Refused(format!(
                "strict mode violation: {count} elements"
            ))),
            is_visible => Ok(is_visible == true),
        }
    }

    /// Right now, without waiting.
    pub fn count(&self, selector: &str) -> Result<usize> {
        let body = "return matches.length;";
        let count = self.read_all(selector, body)?;
        let count = count.as_u64().and_then(|count| usize::try_from(count).ok());
        Ok(count.unwrap_or_default())
    }

    pub fn is_enabled(&self, selector: &str, limit: Duration) -> Result<bool> {
        let body = "return ['done', !disabledState(controlOf(el))];";
        Ok(self.beside(selector, body, limit)? == true)
    }

    fn text_of(&self, selector: &str, body: &str, limit: Duration) -> Result<Option<String>> {
        let text = self.beside(selector, body, limit)?;
        Ok(text.as_str().map(str::to_owned))
    }

    pub fn inner_text(&self, selector: &str, limit: Duration) -> Result<String> {
        let body = "return el instanceof HTMLElement ? ['done', el.innerText] : ['never', 'Node is not an HTMLElement'];";
        Ok(self.text_of(selector, body, limit)?.unwrap_or_default())
    }

    pub fn text_content(&self, selector: &str, limit: Duration) -> Result<String> {
        let body = "return ['done', el.textContent];";
        Ok(self.text_of(selector, body, limit)?.unwrap_or_default())
    }

    pub fn input_value(&self, selector: &str, limit: Duration) -> Result<String> {
        let body = "const control = controlOf(el);
            return /^(input|textarea|select)$/.test(control.localName) ? ['done', control.value]
              : ['never', 'Node is not an <input>, <textarea> or <select> element'];";
        Ok(self.text_of(selector, body, limit)?.unwrap_or_default())
    }

    pub fn get_attribute(
        &self,
        selector: &str,
        name: &str,
        limit: Duration,
    ) -> Result<Option<String>> {
        let body = format!("return ['done', el.getAttribute({})];", json!(name));
        self.text_of(selector, &body, limit)
    }

    /// Calls a function among the scripts of the element's own frame.
    fn call(
        &self,
        selector: &str,
        function: &str,
        argument: &Value,
        all: bool,
        limit: Duration,
    ) -> Result<Value> {
        let wire = self
            .engine()
            .call_on_selector(selector, function, argument, all, limit);
        let wire = wire.map_err(|error| match error {
            RwError::Timeout(_) => Error::Timeout {
                limit: limit.as_millis(),
                reason: format!("waiting for locator('{selector}')"),
            },
            error => error.into(),
        })?;
        Ok(serde_json::from_str(&decode_wire_value(&wire)?).map_err(RwError::from)?)
    }

    /// The answer of a function of the page that gets the element. It waits until there is one.
    pub fn eval_on_selector(
        &self,
        selector: &str,
        function: &str,
        argument: &Value,
        limit: Duration,
    ) -> Result<Value> {
        self.call(selector, function, argument, false, limit)
    }

    /// The answer of a function of the page that gets a list of all of them, which can be empty.
    pub fn eval_on_selector_all(&self, selector: &str, function: &str) -> Result<Value> {
        let limit = Duration::from_secs(30);
        self.call(selector, function, &Value::Null, true, limit)
    }

    /// Where it is on the page. An element that is there and drawn nowhere has none.
    pub fn bounding_box(&self, selector: &str, limit: Duration) -> Result<Option<Area>> {
        let body = "if (!el.getClientRects().length) return ['done', null];
            const { x, y, width, height } = el.getBoundingClientRect();
            return ['done', [x, y, width, height]];";
        let numbers = |found: Value| -> Vec<f64> {
            let all = found.as_array().map(Vec::as_slice).unwrap_or_default();
            all.iter().filter_map(Value::as_f64).collect()
        };
        let start = Instant::now();
        let found = numbers(self.beside(selector, body, limit)?);
        // An element counts from the corner of its own frame, and each frame from the one around it. A frame can be drawn larger or
        // smaller than it is, and then so is all that is in it.
        let content = "const { x, y, width, height } = el.getBoundingClientRect();
            const { paddingLeft, paddingTop } = getComputedStyle(el);
            const [across, down] = [width / el.offsetWidth || 1, height / el.offsetHeight || 1];
            return ['done', [x + (el.clientLeft + parseFloat(paddingLeft)) * across, y + (el.clientTop + parseFloat(paddingTop)) * down, across, down]];";
        let mut corner = (0.0, 0.0);
        let mut size = (1.0, 1.0);
        for (end, _) in selector.match_indices(ENTER_FRAME) {
            let left = limit.saturating_sub(start.elapsed());
            if let [x, y, across, down] = numbers(self.beside(&selector[..end], content, left)?)[..]
            {
                corner = (corner.0 + x * size.0, corner.1 + y * size.1);
                size = (size.0 * across, size.1 * down);
            }
        }
        Ok(match found[..] {
            [x, y, width, height] => Some(Area {
                x: corner.0 + x * size.0,
                y: corner.1 + y * size.1,
                width: width * size.0,
                height: height * size.1,
            }),
            _ => None,
        })
    }
}
