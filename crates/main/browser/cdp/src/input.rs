//! The mouse and the keyboard, as the page gets them from a person.
//!
//! Every call here acts on the page, so each asks [`assert_may_act_on_page`] before it sends anything.

use std::borrow::Cow;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::capture_bounds::Point;
use crate::drive_tier::assert_may_act_on_page;
use crate::driver::PageDriver;
use crate::elements::NodeId;
use crate::error::DriverError;
use crate::js;
use crate::key_combo::{SHIFT, chord_key_identity, parse_key_combo};
use crate::selector::SelectorMatch;
use crate::started::Started;

/// How long a mouse move waits for its answer before the next event goes out.
///
/// Chromium holds a move until the next frame, so a window that draws answers inside 16 ms and the move still
/// comes a frame ahead of the press. One that does not draw (minimized, or covered) answers from a timer
/// instead: 5 s for each click, and for each step of a drag. The move stays in line past the limit and is
/// delivered in order.
///
/// Not waiting at all would change a visible window, where moves inside one frame become one.
const MOUSE_MOVE_ACK_TIMEOUT: Duration = Duration::from_millis(100);

/// The button a click presses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickButton {
    #[default]
    Left,
    Right,
    Middle,
}

impl ClickButton {
    /// Its bit in `PointerEvent.buttons`.
    const fn mask(self) -> u8 {
        match self {
            Self::Left => 1,
            Self::Right => 2,
            Self::Middle => 4,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum MouseEvent {
    Pressed,
    Released,
    Moved,
    Wheel { delta_x: f64, delta_y: f64 },
}

/// What a mouse event says about the buttons. Chromium does not remember a press from one event to the next,
/// so a move that names none reports none held, even halfway through a drag.
#[derive(Debug, Clone, Copy, Default)]
struct Buttons {
    /// The button the event is about. A press and a release default to the left one.
    button: Option<ClickButton>,
    /// The buttons held during it.
    held: Option<u8>,
}

/// The option of a `<select>` to choose. The page looks by `index` first, then by `value`, then by `label`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SelectChoice {
    pub value: Option<String>,
    pub label: Option<String>,
    pub index: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectOutcome {
    /// Chosen, with its value.
    Chosen(String),
    NotFound,
    NotASelect,
    NoMatch,
}

/// One press of a key: down, and up again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyPress {
    /// The UI Events `key`.
    pub key: Cow<'static, str>,
    /// The UI Events `code`.
    pub code: Option<Cow<'static, str>>,
    pub windows_virtual_key_code: Option<u32>,
    pub modifiers: Option<u8>,
    /// What the press types. It rides on the key's way down and never on a `char` event of its own: that one
    /// types even after the page cancelled the key, types twice into a terminal, and submits no form.
    pub text: Option<Cow<'static, str>>,
}

impl KeyPress {
    fn params(&self, kind: &str) -> Value {
        let mut params = json!({ "type": kind, "key": self.key });
        if let Some(code) = &self.code {
            params["code"] = json!(code);
        }
        if let Some(virtual_key) = self.windows_virtual_key_code {
            params["windowsVirtualKeyCode"] = json!(virtual_key);
        }
        if let Some(modifiers) = self.modifiers {
            params["modifiers"] = json!(modifiers);
        }
        params
    }

    fn down(&self) -> Value {
        let mut params = self.params("keyDown");
        if let Some(text) = &self.text {
            params["text"] = json!(text);
            params["unmodifiedText"] = json!(text);
        }
        params
    }

    fn up(&self) -> Value {
        self.params("keyUp")
    }

    /// The press that types a character.
    ///
    /// Only letters, digits, space and Enter name a key. A virtual-key code made from the code of a
    /// punctuation mark lands on a navigation key: every `.` in a typed address once arrived as Delete.
    fn typing(character: char) -> Self {
        let named = |code: String, virtual_key: u32| Self {
            key: character.to_string().into(),
            code: Some(code.into()),
            windows_virtual_key_code: Some(virtual_key),
            modifiers: None,
            text: Some(character.to_string().into()),
        };
        match character {
            '\n' | '\r' => Self {
                key: "Enter".into(),
                text: Some("\r".into()),
                ..named("Enter".to_owned(), 13)
            },
            'a'..='z' | 'A'..='Z' => {
                let upper = character.to_ascii_uppercase();
                named(format!("Key{upper}"), u32::from(upper))
            }
            '0'..='9' => named(format!("Digit{character}"), u32::from(character)),
            ' ' => named("Space".to_owned(), 32),
            _ => Self {
                code: None,
                windows_virtual_key_code: None,
                ..named(String::new(), 0)
            },
        }
    }
}

/// Sets a `<select>` and fires what a real choice fires.
const CHOOSE_OPTION: &str = r"function (value, label, index) {
    if (this.tagName !== 'SELECT') return { ok: false, reason: 'not-a-select' };
    var options = Array.prototype.slice.call(this.options);
    var match = null;
    if (typeof index === 'number') match = options[index] || null;
    else if (typeof value === 'string') match = options.filter(function (o) { return o.value === value; })[0] || null;
    else if (typeof label === 'string') match = options.filter(function (o) { return o.text.trim() === label.trim(); })[0] || null;
    if (!match) return { ok: false, reason: 'no-match' };
    this.value = match.value;
    this.dispatchEvent(new Event('input', { bubbles: true }));
    this.dispatchEvent(new Event('change', { bubbles: true }));
    return { ok: true, value: match.value };
  }";

impl PageDriver {
    async fn mouse(
        &self,
        event: MouseEvent,
        at: Point,
        buttons: Buttons,
    ) -> Result<(), DriverError> {
        assert_may_act_on_page("dispatchMouseEvent")?;
        let (kind, presses) = match event {
            MouseEvent::Pressed => ("mousePressed", true),
            MouseEvent::Released => ("mouseReleased", true),
            MouseEvent::Moved => ("mouseMoved", false),
            MouseEvent::Wheel { .. } => ("mouseWheel", false),
        };
        // Chromium refuses a wheel event that names a button, and one without its deltas.
        let button = match buttons.button {
            Some(button) => json!(button),
            None => json!(if presses { "left" } else { "none" }),
        };
        let mut params = json!({
            "type": kind,
            "x": js::number(at.x),
            "y": js::number(at.y),
            "button": button,
        });
        if let Some(held) = buttons.held {
            params["buttons"] = json!(held);
        }
        params["clickCount"] = json!(u8::from(presses));
        if let MouseEvent::Wheel { delta_x, delta_y } = event {
            params["deltaX"] = js::number(delta_x);
            params["deltaY"] = js::number(delta_y);
        }
        self.send("Input.dispatchMouseEvent", Some(params)).await?;
        Ok(())
    }

    /// Moves the mouse, and waits a moment for the page to take it.
    async fn move_mouse(&self, to: Point, buttons: Buttons) -> Result<(), DriverError> {
        // Asked here too, because the answer to the move itself is ignored.
        assert_may_act_on_page("dispatchMouseMoveBounded")?;
        // A move that is late or refused does not stop the step after it.
        let _ = timeout(
            MOUSE_MOVE_ACK_TIMEOUT,
            self.mouse(MouseEvent::Moved, to, buttons),
        )
        .await;
        Ok(())
    }

    /// Brings an element into the viewport. A click's coordinates are the viewport's, so one aimed at an
    /// element below the fold would land nowhere and still report success.
    async fn scroll_into_view(&self, node: NodeId) -> Result<(), DriverError> {
        assert_may_act_on_page("scrollNodeIntoView")?;
        let params = json!({ "nodeId": node });
        // One that cannot be scrolled is measured where it is.
        let _ = self.send("DOM.scrollIntoViewIfNeeded", Some(params)).await;
        Ok(())
    }

    /// Scrolls to an element and answers with its middle, measured after the scroll.
    async fn point_of(
        &self,
        selector: &str,
        which: SelectorMatch,
    ) -> Result<Option<Point>, DriverError> {
        let Some(node) = self.find_target(selector, which).await? else {
            return Ok(None);
        };
        self.scroll_into_view(node).await?;
        Ok(self.box_of(node).await.and_then(|model| model.center()))
    }

    /// Presses and releases a button at a point of the viewport.
    pub fn press_and_release(
        &self,
        at: Point,
        button: ClickButton,
    ) -> Started<Result<(), DriverError>> {
        self.run(move |driver| async move { driver.press(at, button).await })
    }

    async fn press(&self, at: Point, button: ClickButton) -> Result<(), DriverError> {
        assert_may_act_on_page("pressAndRelease")?;
        // A left click leaves out which buttons are held, as it always has. The others say it, which is what
        // opens a page's context menu.
        let holding = |held| match button {
            ClickButton::Left => Buttons::default(),
            _ => Buttons {
                button: Some(button),
                held: Some(held),
            },
        };
        self.mouse(MouseEvent::Pressed, at, holding(button.mask()))
            .await?;
        self.mouse(MouseEvent::Released, at, holding(0)).await
    }

    /// Clicks an element in its middle. `false` when nothing matches or it cannot be measured.
    ///
    /// The mouse moves there first, as a hand does. Without that a menu that opens on hover is still closed when
    /// the press comes, and the click hits what is under it.
    pub fn click(
        &self,
        selector: &str,
        which: SelectorMatch,
        button: ClickButton,
    ) -> Started<Result<bool, DriverError>> {
        let selector = selector.to_owned();
        self.run(move |driver| async move {
            let Some(point) = driver.point_of(&selector, which).await? else {
                return Ok(false);
            };
            driver.move_mouse(point, Buttons::default()).await?;
            driver.press(point, button).await?;
            Ok(true)
        })
    }

    /// Moves the mouse over an element and presses nothing.
    pub fn hover(
        &self,
        selector: &str,
        which: SelectorMatch,
    ) -> Started<Result<bool, DriverError>> {
        let selector = selector.to_owned();
        self.run(move |driver| async move {
            let Some(point) = driver.point_of(&selector, which).await? else {
                return Ok(false);
            };
            driver.move_mouse(point, Buttons::default()).await?;
            Ok(true)
        })
    }

    /// Turns the wheel at a point of the viewport. The inspection bridge times a terminal's scrolling with it.
    pub fn turn_wheel(
        &self,
        at: Point,
        delta_x: f64,
        delta_y: f64,
    ) -> Started<Result<(), DriverError>> {
        self.run(move |driver| async move {
            driver
                .mouse(
                    MouseEvent::Wheel { delta_x, delta_y },
                    at,
                    Buttons::default(),
                )
                .await
        })
    }

    /// Turns the wheel over an element, or over the middle of the page. `false` when nothing matches.
    pub fn scroll_by(
        &self,
        selector: Option<&str>,
        which: SelectorMatch,
        delta_x: f64,
        delta_y: f64,
    ) -> Started<Result<bool, DriverError>> {
        // Empty text is no selector.
        let selector = selector
            .filter(|selector| !selector.is_empty())
            .map(str::to_owned);
        self.run(move |driver| async move {
            let at = if let Some(selector) = selector {
                match driver.point_of(&selector, which).await? {
                    Some(point) => point,
                    None => return Ok(false),
                }
            } else {
                // A page that will not say its size is still scrolled, from a point inside any viewport.
                driver
                    .read_layout_metrics()
                    .await
                    .map_or(Point { x: 200.0, y: 200.0 }, |metrics| Point {
                        x: js::round(metrics.viewport_width / 2.0),
                        y: js::round(metrics.viewport_height / 2.0),
                    })
            };
            driver
                .mouse(
                    MouseEvent::Wheel { delta_x, delta_y },
                    at,
                    Buttons::default(),
                )
                .await?;
            Ok(true)
        })
    }

    /// Chooses an option of a `<select>`. A click cannot: the list it opens is drawn outside the page.
    ///
    /// It runs our function on one element, with the choice as its arguments. No code comes from the caller, so
    /// it needs no leave to evaluate.
    pub fn select_option(
        &self,
        selector: &str,
        choice: SelectChoice,
        which: SelectorMatch,
    ) -> Started<Result<SelectOutcome, DriverError>> {
        let selector = selector.to_owned();
        self.run(move |driver| async move {
            assert_may_act_on_page("selectOptionOnSelector")?;
            let Some(node) = driver.find_target(&selector, which).await? else {
                return Ok(SelectOutcome::NotFound);
            };
            Ok(driver
                .choose(node, &choice)
                .await
                .unwrap_or(SelectOutcome::NotFound))
        })
    }

    /// `None` when the element went away meanwhile.
    ///
    /// The original never lets go of the page's handle on the element, so each choice keeps one alive until
    /// the page navigates. Kept as it is.
    async fn choose(&self, node: NodeId, choice: &SelectChoice) -> Option<SelectOutcome> {
        let params = json!({ "nodeId": node });
        let resolved = self.send("DOM.resolveNode", Some(params)).await.ok()?;
        let object_id = resolved["object"]["objectId"]
            .as_str()
            .filter(|object_id| !object_id.is_empty())?;
        let argument = |value: Option<Value>| {
            value.map_or_else(|| json!({}), |value| json!({ "value": value }))
        };
        let params = json!({
            "objectId": object_id,
            "functionDeclaration": CHOOSE_OPTION,
            "arguments": [
                argument(choice.value.as_deref().map(Value::from)),
                argument(choice.label.as_deref().map(Value::from)),
                argument(choice.index.map(Value::from)),
            ],
            "returnByValue": true,
        });
        let answer = self
            .send("Runtime.callFunctionOn", Some(params))
            .await
            .ok()?;
        let answer = &answer["result"]["value"];
        Some(if answer["ok"] == true {
            SelectOutcome::Chosen(answer["value"].as_str().unwrap_or_default().to_owned())
        } else if answer["reason"] == "not-a-select" {
            SelectOutcome::NotASelect
        } else {
            SelectOutcome::NoMatch
        })
    }

    /// Drags one element onto another, in `steps` moves (ten when not given, and never fewer than two).
    /// `false` when either is missing or cannot be measured.
    pub fn drag(
        &self,
        from: &str,
        to: &str,
        steps: Option<u32>,
        which: SelectorMatch,
    ) -> Started<Result<bool, DriverError>> {
        let (from, to) = (from.to_owned(), to.to_owned());
        self.run(move |driver| async move {
            let Some(source) = driver.find_target(&from, which).await? else {
                return Ok(false);
            };
            driver.scroll_into_view(source).await?;
            let Some(target) = driver.find_target(&to, which).await? else {
                return Ok(false);
            };
            driver.scroll_into_view(target).await?;
            let target = driver.box_of(target).await;
            // Looked up again. Finding the target numbered every element anew, and scrolling to it moved the
            // source.
            let Some(source) = driver.find_target(&from, which).await? else {
                return Ok(false);
            };
            let source = driver.box_of(source).await;
            let middle =
                |model: Option<crate::elements::BoxModel>| model.and_then(|model| model.center());
            let (Some(source), Some(target)) = (middle(source), middle(target)) else {
                return Ok(false);
            };
            let steps = steps.unwrap_or(10).max(2);
            let pressing = |held| Buttons {
                button: None,
                held: Some(held),
            };
            driver
                .mouse(MouseEvent::Pressed, source, pressing(1))
                .await?;
            for step in 1..=steps {
                let fraction = f64::from(step) / f64::from(steps);
                let at = Point {
                    x: source.x + (target.x - source.x) * fraction,
                    y: source.y + (target.y - source.y) * fraction,
                };
                let dragging = Buttons {
                    button: Some(ClickButton::Left),
                    held: Some(1),
                };
                driver.move_mouse(at, dragging).await?;
            }
            driver
                .mouse(MouseEvent::Released, target, pressing(0))
                .await?;
            Ok(true)
        })
    }

    /// Drops files on an element, the way a drag out of the file manager lands. The page gets real files with
    /// their paths, which a script in the page could not give it.
    pub fn drop_files(
        &self,
        selector: &str,
        files: &[PathBuf],
        which: SelectorMatch,
    ) -> Started<Result<bool, DriverError>> {
        let selector = selector.to_owned();
        let files: Vec<String> = files
            .iter()
            .map(|file| file.to_string_lossy().into_owned())
            .collect();
        self.run(move |driver| async move {
            assert_may_act_on_page("dropFilesOnSelector")?;
            let Some(point) = driver.point_of(&selector, which).await? else {
                return Ok(false);
            };
            // 1 is copy, which is what a file manager offers.
            let data = json!({ "items": [], "files": files, "dragOperationsMask": 1 });
            for kind in ["dragEnter", "dragOver", "drop"] {
                let params = json!({
                    "type": kind,
                    "x": js::number(point.x),
                    "y": js::number(point.y),
                    "data": data,
                });
                driver.send("Input.dispatchDragEvent", Some(params)).await?;
            }
            Ok(true)
        })
    }

    /// Presses one key.
    ///
    /// Every key the driver sends goes through [`Page::send_key`](crate::Page::send_key), which holds it back
    /// when the window around the pane has the keyboard. Each event is checked, so a user who clicks into
    /// their terminal halfway through a text does not receive the rest of it.
    pub fn press_key(&self, press: KeyPress) -> Started<Result<(), DriverError>> {
        self.run(|driver| async move { driver.key(&press).await })
    }

    async fn key(&self, press: &KeyPress) -> Result<(), DriverError> {
        for event in [press.down(), press.up()] {
            assert_may_act_on_page("dispatchKeyEvent")?;
            self.page().send_key(event).await?;
        }
        Ok(())
    }

    /// Types text, a key for each character. A line break is one Enter, `\r\n` included.
    pub fn type_text(&self, text: &str) -> Started<Result<(), DriverError>> {
        let text = text.replace("\r\n", "\n");
        self.run(|driver| async move {
            for character in text.chars() {
                driver.key(&KeyPress::typing(character)).await?;
            }
            Ok(())
        })
    }

    /// Presses a chord like `Ctrl+Shift+P`, or types a character that stands alone. `false` when the chord
    /// cannot be read.
    pub fn press_chord(&self, combo: &str) -> Started<Result<bool, DriverError>> {
        let press = chord_press(combo);
        self.run(|driver| async move {
            let Some(press) = press else {
                return Ok(false);
            };
            driver.key(&press).await?;
            Ok(true)
        })
    }
}

/// The key press a chord means.
fn chord_press(combo: &str) -> Option<KeyPress> {
    let parsed = parse_key_combo(combo)?;
    let modifiers = parsed.modifier_flags;
    if let Some(special) = parsed.special {
        return Some(KeyPress {
            key: special.key.into(),
            code: Some(special.code.into()),
            windows_virtual_key_code: Some(special.vk),
            modifiers: Some(modifiers),
            // With any modifier but Shift the press is a shortcut, which types nothing on a real keyboard.
            text: special
                .text
                .filter(|_| modifiers & !SHIFT == 0)
                .map(Cow::Borrowed),
        });
    }
    let target = parsed.target;
    let character = target.chars().next()?;
    if modifiers == 0 {
        return Some(KeyPress::typing(character));
    }
    let identity = chord_key_identity(&target);
    let is_letter = character.is_ascii_alphabetic();
    let upper = character.to_ascii_uppercase().to_string();
    // A real Ctrl+V reports `v`, however the chord was spelled, and Ctrl+Shift+V reports `V`. Pages compare it.
    let key = if !is_letter {
        target
    } else if modifiers & SHIFT == 0 {
        character.to_ascii_lowercase().to_string()
    } else {
        upper.clone()
    };
    Some(KeyPress {
        key: key.into(),
        code: identity.code.map(Cow::Owned),
        windows_virtual_key_code: identity.vk,
        modifiers: Some(modifiers),
        // Shift alone types the letter. What Shift makes of a digit or a symbol depends on the keyboard's
        // layout, which nothing here knows, so those type nothing.
        text: (is_letter && modifiers == SHIFT).then(|| upper.into()),
    })
}
