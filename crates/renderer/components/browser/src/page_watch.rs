//! How long the place of a page is looked at after something of the app changed.
//!
//! A look reads the styles and boxes of the app's page, and each one makes the browser draw a frame. While agents work,
//! something small changes several times a second, such as the bar of a card. So a change that is not around the pane
//! gets a few looks, and more only when one of them finds that something moved.

/// How long the places are looked at after a change that can move the pane. What opens and closes moves for about this
/// long.
const LOOK_MS: f64 = 300.0;

/// How many frames show whether a change moves anything. A transition stands still in its first frame.
const FIRST_FRAMES: u32 = 3;

/// What changed in the app's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The pane, something around it, or the whole window.
    Around,
    /// Something came or went, such as a menu.
    Came,
    /// A style of something else.
    Beside,
}

/// Whether the next frame needs a look.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Watch {
    until: f64,
    frames: u32,
    /// The pane was out of sight at the last look, by itself or by something around it.
    is_unseen: bool,
}

impl Watch {
    /// Takes a change in, and says whether it asks for a look.
    pub fn note(&mut self, change: Change, now: f64) -> bool {
        match change {
            // Only something around a pane that is out of sight can bring it back.
            Change::Came | Change::Beside if self.is_unseen => return false,
            Change::Around | Change::Came => self.until = now + LOOK_MS,
            Change::Beside => self.frames = FIRST_FRAMES,
        }
        true
    }

    /// Takes in what a look found, and says whether the next frame needs one too.
    pub fn looked(&mut self, has_moved: bool, is_unseen: bool, now: f64) -> bool {
        self.is_unseen = is_unseen;
        self.frames = self.frames.saturating_sub(1);
        if has_moved {
            self.until = now + LOOK_MS;
        }
        self.frames > 0 || now < self.until
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame at 125 Hz.
    const FRAME: f64 = 8.0;

    /// How many looks follow, when none of them finds a move.
    fn looks_from(watch: &mut Watch, mut now: f64) -> u32 {
        let mut looks = 1;
        while watch.looked(false, false, now) {
            looks += 1;
            now += FRAME;
        }
        looks
    }

    #[test]
    fn a_change_around_the_pane_and_something_new_are_followed_for_as_long_as_they_move() {
        for change in [Change::Around, Change::Came] {
            let mut watch = Watch::default();
            assert!(watch.note(change, 1000.0));
            assert!(watch.looked(false, false, 1299.0));
            assert!(!watch.looked(false, false, 1300.0));
        }
    }

    #[test]
    fn a_change_beside_the_pane_gets_three_looks() {
        let mut watch = Watch::default();
        assert!(watch.note(Change::Beside, 1000.0));
        assert_eq!(looks_from(&mut watch, 1000.0), 3);
        // Again after the next one.
        assert!(watch.note(Change::Beside, 2000.0));
        assert_eq!(looks_from(&mut watch, 2000.0), 3);
    }

    #[test]
    fn what_moves_is_followed_until_it_stands_still() {
        let mut watch = Watch::default();
        assert!(watch.note(Change::Beside, 1000.0));
        assert!(watch.looked(false, false, 1000.0));
        assert!(watch.looked(true, false, 1008.0));
        assert!(watch.looked(false, false, 1200.0));
        assert!(watch.looked(true, false, 1290.0));
        assert!(watch.looked(false, false, 1589.0));
        assert!(!watch.looked(false, false, 1590.0));
    }

    #[test]
    fn a_pane_out_of_sight_waits_for_a_change_around_it() {
        let mut watch = Watch::default();
        assert!(!watch.looked(false, true, 1000.0));
        assert!(!watch.note(Change::Beside, 1001.0));
        assert!(!watch.note(Change::Came, 1002.0));
        assert!(!watch.looked(false, true, 1003.0));
        assert!(watch.note(Change::Around, 1004.0));
        assert!(watch.looked(false, false, 1005.0));
        assert!(watch.note(Change::Beside, 1006.0));
    }
}
