//! Whether one key of the keyboard is held, as the library's `useKeyPress` takes it.
//!
//! The key counts only when it came down with no other one. A modifier whose end nobody heard of is let go with the
//! next event that says so.

/// The modifiers an event says are held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub meta: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Modifiers {
    const fn any(self) -> bool {
        self.ctrl || self.meta || self.shift || self.alt
    }

    /// Whether this is a modifier that is not held. `key` is a name such as `Shift` or `ShiftLeft`.
    fn miss(self, key: &str) -> bool {
        let is_held = match modifier_of(key) {
            Some("Control") => self.ctrl,
            Some("Meta") => self.meta,
            Some("Shift") => self.shift,
            Some(_) => self.alt,
            None => true,
        };
        !is_held
    }
}

/// `Shift` for `Shift`, `ShiftLeft` and `ShiftRight`, and so on.
fn modifier_of(key: &str) -> Option<&'static str> {
    let side = |name: &&str| {
        key.strip_prefix(*name)
            .is_some_and(|side| matches!(side, "" | "Left" | "Right"))
    };
    ["Control", "Meta", "Shift", "Alt"].into_iter().find(side)
}

/// A key that came down or up.
#[derive(Debug, Clone, Copy)]
pub struct KeyStroke<'event> {
    /// What it writes, such as `a` or `Control`.
    pub key: &'event str,
    /// Where it is on the keyboard, such as `KeyA` or `Space`.
    pub code: &'event str,
    pub modifiers: Modifiers,
}

/// What a key press is for the element that has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTarget {
    /// It takes text, or keeps its keys with `nokey`.
    Field,
    /// It is pressed with the keys itself.
    Button,
    Other,
}

/// The keys that are down, for the one that is watched.
#[derive(Debug)]
pub struct HeldKey {
    /// A `key` or a `code`.
    watched: &'static str,
    down: Vec<String>,
    /// The name each key had when it came down. With Shift it can have another one when it goes up.
    names: Vec<(String, String)>,
    is_held: bool,
}

impl HeldKey {
    pub const fn new(watched: &'static str) -> Self {
        Self {
            watched,
            down: Vec::new(),
            names: Vec::new(),
            is_held: false,
        }
    }

    pub const fn is_held(&self) -> bool {
        self.is_held
    }

    /// Whether any key is down, so that an event can say it is not.
    pub const fn has_keys(&self) -> bool {
        !self.down.is_empty()
    }

    fn is_alone(&self) -> bool {
        self.down.len() == 1 && self.down.iter().any(|name| name == self.watched)
    }

    fn name_of<'event>(&self, stroke: KeyStroke<'event>) -> &'event str {
        if stroke.code == self.watched {
            stroke.code
        } else {
            stroke.key
        }
    }

    /// Lets go of the modifiers that an event of the keyboard, the mouse or the wheel says are up.
    pub fn check(&mut self, modifiers: Modifiers) {
        let before = self.down.len();
        let is_meta_gone = self
            .down
            .iter()
            .any(|name| modifier_of(name) == Some("Meta") && modifiers.miss(name));
        // While Cmd is held a Mac tells nobody that another key went up.
        let is_gone =
            |name: &str| modifiers.miss(name) || (is_meta_gone && modifier_of(name).is_none());
        self.down.retain(|name| !is_gone(name));
        if self.down.len() < before && !self.is_alone() {
            self.is_held = false;
        }
    }

    /// Says whether the key is the canvas's own now, so the browser does nothing with it.
    pub fn press(&mut self, stroke: KeyStroke, target: KeyTarget) -> bool {
        self.check(stroke.modifiers);
        let has_modifier = stroke.modifiers.any();
        if target == KeyTarget::Field && !has_modifier {
            return false;
        }
        let name = self.name_of(stroke);
        if let Some((_, before)) = self.names.iter_mut().find(|(code, _)| code == stroke.code) {
            if before != name {
                self.down.retain(|down| down != before);
                name.clone_into(before);
            }
        } else if !stroke.code.is_empty() {
            self.names.push((stroke.code.to_owned(), name.to_owned()));
        }
        if !self.down.iter().any(|down| down == name) {
            self.down.push(name.to_owned());
        }
        if !self.is_alone() {
            return false;
        }
        self.is_held = true;
        has_modifier || target != KeyTarget::Button
    }

    pub fn release(&mut self, stroke: KeyStroke) {
        let name = self.name_of(stroke);
        let place = self.names.iter().position(|(code, _)| code == stroke.code);
        let before = place.map(|place| self.names.swap_remove(place).1);
        let is_gone = |down: &str| down == name || before.as_deref() == Some(down);
        let ends = is_gone(self.watched) && self.down.iter().any(|down| down == self.watched);
        if ends || stroke.key == "Meta" {
            // Only the modifiers stay that are still held.
            self.down.retain(|down| {
                !is_gone(down) && modifier_of(down).is_some() && !stroke.modifiers.miss(down)
            });
            self.is_held = self.is_alone();
        } else {
            self.down.retain(|down| !is_gone(down));
        }
    }

    /// The window lost the keyboard, so nobody knows what is held.
    pub fn forget(&mut self) {
        self.down.clear();
        self.names.clear();
        self.is_held = false;
    }
}
