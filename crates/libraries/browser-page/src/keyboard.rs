//! Keys, and the mouse that is moved by hand.
use serde_json::json;

use crate::keys::{mac_command, stroke};
use crate::page::Button;
use crate::{Error, Page, Result};

/// The keys that change what others do, with their part of the sum the browser takes.
const MODIFIERS: [(&str, i64); 4] = [("Alt", 1), ("Control", 2), ("Meta", 4), ("Shift", 8)];
const SHIFT: i64 = 8;

/// What is held down, and where the pointer is.
#[derive(Default)]
pub(crate) struct Hands {
    pub modifiers: i64,
    pressed: Vec<&'static str>,
    pub at: (f64, f64),
    last: Option<Button>,
    buttons: i64,
}

fn part_of(key: &str) -> i64 {
    MODIFIERS
        .iter()
        .find(|(name, _)| *name == key)
        .map_or(0, |(_, part)| *part)
}

/// `Control` is what `ControlOrMeta` means outside a Mac.
fn on_this_system(key: &str) -> &str {
    match key {
        "ControlOrMeta" if cfg!(target_os = "macos") => "Meta",
        "ControlOrMeta" => "Control",
        _ => key,
    }
}

/// `Control++` is Control and the key with the plus.
fn split(keys: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    for letter in keys.chars() {
        match parts.last_mut() {
            Some(part) if letter != '+' || part.is_empty() => part.push(letter),
            _ => parts.push(String::new()),
        }
    }
    parts
}

fn commands(modifiers: i64, code: &str, is_mac: bool) -> Vec<&'static str> {
    let held: Vec<&str> = ["Shift", "Control", "Alt", "Meta"]
        .into_iter()
        .filter(|name| modifiers & part_of(name) != 0)
        .collect();
    let command = mac_command(&held.join("+"), code);
    command.into_iter().filter(|_| is_mac).collect()
}

impl Page {
    /// Presses a key and holds it. A second time without `key_up` is what a held key does by itself.
    pub fn key_down(&self, key: &str) -> Result<()> {
        let mut hands = self.hands();
        let name = on_this_system(key);
        let found = stroke(name, hands.modifiers & SHIFT != 0);
        let mut found = found.ok_or_else(|| Error::Refused(format!("Unknown key: \"{name}\"")))?;
        if hands.modifiers & !SHIFT != 0 {
            found.text = "";
        }
        let is_repeated = hands.pressed.contains(&found.code);
        if !is_repeated {
            hands.pressed.push(found.code);
        }
        hands.modifiers |= part_of(found.key);
        let event = json!({
            "type": if found.text.is_empty() { "rawKeyDown" } else { "keyDown" },
            "modifiers": hands.modifiers,
            "windowsVirtualKeyCode": found.number,
            "code": found.code,
            "commands": commands(hands.modifiers, found.code, cfg!(target_os = "macos")),
            "key": found.key,
            "text": found.text,
            "unmodifiedText": found.text,
            "autoRepeat": is_repeated,
            "location": found.location,
            "isKeypad": found.location == 3,
        });
        drop(hands);
        self.send("Input.dispatchKeyEvent", event).map(drop)
    }

    pub fn key_up(&self, key: &str) -> Result<()> {
        let mut hands = self.hands();
        let name = on_this_system(key);
        let found = stroke(name, hands.modifiers & SHIFT != 0);
        let found = found.ok_or_else(|| Error::Refused(format!("Unknown key: \"{name}\"")))?;
        hands.modifiers &= !part_of(found.key);
        hands.pressed.retain(|code| *code != found.code);
        let event = json!({
            "type": "keyUp",
            "modifiers": hands.modifiers,
            "windowsVirtualKeyCode": found.number,
            "code": found.code,
            "key": found.key,
            "location": found.location,
            "isKeypad": found.location == 3,
        });
        drop(hands);
        self.send("Input.dispatchKeyEvent", event).map(drop)
    }

    /// Presses keys at once and lets them go, such as `Control+Shift+p`, into whatever has the focus.
    pub fn keyboard_press(&self, keys: &str) -> Result<()> {
        let keys = split(keys);
        for key in &keys {
            self.key_down(key)?;
        }
        keys.iter().rev().try_for_each(|key| self.key_up(key))
    }

    /// Types a text key by key. A letter that no key has is put in without one.
    pub fn keyboard_type(&self, text: &str) -> Result<()> {
        let mut letters = [0; 4];
        for letter in text.chars() {
            let letter: &str = letter.encode_utf8(&mut letters);
            if stroke(letter, false).is_some() {
                self.key_down(letter)?;
                self.key_up(letter)?;
            } else {
                self.insert_text(letter)?;
            }
        }
        Ok(())
    }

    /// Puts a text where the cursor is, without a key.
    pub fn insert_text(&self, text: &str) -> Result<()> {
        self.send("Input.insertText", json!({ "text": text }))
            .map(drop)
    }

    /// Moves the pointer there in as many steps.
    pub fn mouse_move(&self, x: f64, y: f64, steps: u32) -> Result<()> {
        let mut hands = self.hands();
        let (from_x, from_y) = std::mem::replace(&mut hands.at, (x, y));
        let (button, buttons, modifiers) = (hands.last, hands.buttons, hands.modifiers);
        drop(hands);
        for step in 1..=steps.max(1) {
            let part = f64::from(step) / f64::from(steps.max(1));
            let event = json!({
                "type": "mouseMoved",
                "button": button.map_or("none", Button::name),
                "buttons": buttons,
                "x": from_x + (x - from_x) * part,
                "y": from_y + (y - from_y) * part,
                "modifiers": modifiers,
                "force": if buttons == 0 { 0.0 } else { 0.5 },
            });
            self.send("Input.dispatchMouseEvent", event)?;
        }
        Ok(())
    }

    pub fn mouse_down(&self, button: Button) -> Result<()> {
        self.press_mouse("mousePressed", button, 1)
    }

    pub fn mouse_up(&self, button: Button) -> Result<()> {
        self.press_mouse("mouseReleased", button, 1)
    }

    pub fn mouse_click(&self, x: f64, y: f64) -> Result<()> {
        self.mouse_move(x, y, 1)?;
        self.mouse_down(Button::Left)?;
        self.mouse_up(Button::Left)
    }

    fn press_mouse(&self, kind: &str, button: Button, count: u32) -> Result<()> {
        let mut hands = self.hands();
        if kind == "mousePressed" {
            hands.last = Some(button);
            hands.buttons |= button.part();
        } else {
            hands.last = None;
            hands.buttons &= !button.part();
        }
        let event = json!({
            "type": kind,
            "button": button.name(),
            "buttons": hands.buttons,
            "x": hands.at.0,
            "y": hands.at.1,
            "modifiers": hands.modifiers,
            "clickCount": count,
            "force": if hands.buttons == 0 { 0.0 } else { 0.5 },
        });
        drop(hands);
        self.send("Input.dispatchMouseEvent", event).map(drop)
    }

    /// Turns the wheel where the pointer is.
    pub fn mouse_wheel(&self, x: f64, y: f64) -> Result<()> {
        let hands = self.hands();
        let event = json!({
            "type": "mouseWheel",
            "x": hands.at.0,
            "y": hands.at.1,
            "modifiers": hands.modifiers,
            "deltaX": x,
            "deltaY": y,
        });
        drop(hands);
        self.send("Input.dispatchMouseEvent", event).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plus_after_a_plus_is_a_key() {
        assert_eq!(split("Control+Shift+p"), ["Control", "Shift", "p"]);
        assert_eq!(split("Control++"), ["Control", "+"]);
        assert_eq!(split("+"), ["+"]);
        assert_eq!(split(" "), [" "]);
    }

    #[test]
    fn only_a_mac_is_told_what_a_key_does_to_a_text() {
        assert_eq!(commands(4, "KeyA", true), ["selectAll"]);
        assert_eq!(commands(4 + SHIFT, "KeyZ", true), ["redo"]);
        assert_eq!(commands(0, "KeyA", true), [""; 0]);
        assert_eq!(commands(4, "KeyA", false), [""; 0]);
    }
}
