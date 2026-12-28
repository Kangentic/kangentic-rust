//! What was looked for before. Every viewer has the same list, and each field has its own place in it. A port of
//! `history.js` and of `HistoryInputBox`.

use super::find::Way;

const LIMIT: usize = 100;

/// The texts, the newest last.
#[derive(Clone, Debug, Default)]
pub struct History {
    texts: Vec<String>,
    /// Counts the changes. After one, each field starts anew from the end.
    version: u64,
}

/// Where a field is in the list.
#[derive(Clone, Copy, Debug, Default)]
pub struct HistoryPlace {
    /// 0 is before the first text, and one more than their number is after the last.
    index: usize,
    version: u64,
}

impl History {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    fn at(&self, place: &mut HistoryPlace, index: usize) -> Option<&str> {
        place.index = index.min(self.texts.len() + 1);
        self.text_at(*place)
    }

    fn text_at(&self, place: HistoryPlace) -> Option<&str> {
        self.texts
            .get(place.index.checked_sub(1)?)
            .map(String::as_str)
    }

    fn follow(&self, place: &mut HistoryPlace) {
        if place.version != self.version || place.index > self.texts.len() + 1 {
            place.version = self.version;
            place.index = self.texts.len() + 1;
        }
    }

    /// Notes what a field shows, unless it is the text the field is at: `addToHistory`.
    pub fn note(&mut self, place: &mut HistoryPlace, shown: &str) {
        if shown.is_empty() {
            return;
        }
        self.follow(place);
        let mut current = self.text_at(*place).map(str::to_owned);
        if current.is_none() {
            // To ask for the last one goes there, and then a step on.
            current = self.at(place, self.texts.len()).map(str::to_owned);
            self.at(place, place.index + 1);
        }
        if current.as_deref() == Some(shown) {
            return;
        }
        self.texts.retain(|text| text != shown);
        self.texts.push(shown.to_owned());
        let too_many = self.texts.len().saturating_sub(LIMIT);
        self.texts.drain(..too_many);
        self.version += 1;
        self.follow(place);
    }

    fn step(&self, place: &mut HistoryPlace, way: Way) -> Option<String> {
        let found = match way {
            Way::Next => self.at(place, place.index + 1),
            // From the first one it does not go back.
            Way::Previous if place.index != 1 => {
                let index = place.index.saturating_sub(1);
                if self.at(place, index).is_some() {
                    self.text_at(*place)
                } else {
                    self.at(place, 1)
                }
            }
            Way::Previous => self.at(place, 1),
        };
        found.map(str::to_owned)
    }

    /// The text a field shows after a step, when it shows another one: `showNextValue` and `showPreviousValue`.
    pub fn go(&mut self, place: &mut HistoryPlace, shown: &str, way: Way) -> Option<String> {
        self.follow(place);
        if !self.texts.iter().any(|text| text == shown) {
            self.note(place, shown);
        }
        let mut found = self.step(place, way);
        if found.as_deref() == Some(shown) {
            found = self.step(place, way);
        }
        match way {
            // After the last one the field is empty.
            Way::Next => Some(found.unwrap_or_default()),
            Way::Previous => found,
        }
    }
}
