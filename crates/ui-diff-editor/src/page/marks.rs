//! What is marked for the cursor: the two brackets around it, its word wherever that stands, and the selected text.
//! Parts of `bracketMatching.js`, `wordHighlighter.js` and `multicursor.js`.
//!
//! The original marks a word on the left by what the language's own checks say it is, a variable for example. Here it is
//! the same text on both sides, as the original has it on the right.

use std::rc::{Rc, Weak};

use super::diff::{BOTH, Side, State, act, at};
use super::side::SideView;
use super::timer::Timer;
use super::{Error, document};
use crate::ranges::Range;
use crate::view::cursor::Selection;
use crate::view::occurrences::{Matching, same_texts, same_words, word_to_mark};
use crate::view::overlays::{Decoration, Look, RulerColor};
use crate::view::pane::Owner;

/// How long the cursor has to rest, in milliseconds.
const REST: i32 = 50;

/// What waits to be marked in one text.
#[derive(Default)]
pub(super) struct Marking {
    brackets: Option<Timer>,
    words: Option<Timer>,
    /// Looks whether the focus is still in one of the two.
    leaving: Option<Timer>,
}

fn marks(ranges: Vec<Range>, look: Look) -> Vec<Decoration> {
    let look = Rc::new(look);
    let mark = |range| Decoration {
        range,
        look: Rc::clone(&look),
    };
    ranges.into_iter().map(mark).collect()
}

impl State {
    fn after(&self, wait: i32, side: Side, run: fn(&mut Self, Side)) -> Result<Option<Timer>, Error> {
        let itself = Weak::clone(&self.itself);
        let timer = Timer::after(wait, move || {
            act(&itself, move |state| {
                run(state, side);
                Ok(())
            });
        })?;
        Ok(Some(timer))
    }

    /// Hears that a cursor went to another place of its text.
    pub(super) fn mark_for_cursor(&mut self, side: Side) -> Result<(), Error> {
        self.mark_same_texts(side);
        self.marking[at(side)].brackets = self.after(REST, side, Self::mark_brackets)?;
        self.marking[at(side)].words = self.after(REST, side, Self::mark_words)?;
        Ok(())
    }

    /// Hears that a text got the focus or lost it.
    pub(super) fn mark_for_focus(&mut self, side: Side) -> Result<(), Error> {
        self.marking[at(side)].brackets = self.after(REST, side, Self::mark_brackets)?;
        if self.side(side).is_focused {
            self.marking[at(side)].words = self.after(REST, side, Self::mark_words)?;
        } else {
            self.see_focus_leave(side)?;
        }
        Ok(())
    }

    /// Takes the marks of words away once the focus is in neither text, nor in anything over it.
    pub(super) fn see_focus_leave(&mut self, side: Side) -> Result<(), Error> {
        self.marking[at(side)].leaving = self.after(0, side, |state, _| {
            let focused = document().ok().and_then(|page| page.active_element());
            let has_focus = |view: &SideView| view.editor.element.contains(focused.as_deref());
            if !state.sides.iter().any(has_focus) {
                state.unmark_words();
            }
        })?;
        Ok(())
    }

    /// Forgets what was to be marked in texts that are gone.
    pub(super) fn forget_marking(&mut self) {
        self.marking = Default::default();
        self.marked_word = None;
    }

    /// Frames the brackets at the cursor or around it, in the text with the focus.
    pub(super) fn mark_brackets(&mut self, side: Side) {
        let view = self.side(side);
        let found = view.pane.matching_brackets().filter(|_| view.is_focused);
        let found = found.map_or_else(Vec::new, |(brackets, touches)| {
            marks(
                brackets.to_vec(),
                Look {
                    class: Some("bracket-match".into()),
                    inline_class: Some("bracket-match-inline".into()),
                    ruler: touches.then_some(RulerColor::Bracket),
                    ..Look::default()
                },
            )
        });
        view.pane.mark(Owner::Brackets, found);
        self.wants_frame = true;
    }

    fn unmark_words(&mut self) {
        for side in BOTH {
            self.side(side).pane.mark(Owner::Words, Vec::new());
        }
        self.wants_frame = true;
    }

    fn mark_words(&mut self, side: Side) {
        let view = &self.sides[at(side)];
        let pane = &view.pane;
        if view.is_focused {
            let selection = pane.selection();
            let word = word_to_mark(pane.text(), pane.coloring(), selection);
            self.marked_word = word.map(|_| (side, selection));
        }
        // Without the focus, the word that was asked for last still counts.
        let Some((asked, selection)) = self.marked_word else {
            return self.unmark_words();
        };
        if asked != side || pane.is_marked(Owner::Words, pane.selection().cursor) {
            return;
        }
        let word = word_to_mark(pane.text(), pane.coloring(), Selection::at(selection.cursor));
        let found = word.map_or_else(Vec::new, |word| same_words(pane.text(), word));
        self.unmark_words();
        let look = Look {
            class: Some("wordHighlightText".into()),
            ruler: Some(RulerColor::Word),
            ..Look::default()
        };
        self.side(side).pane.mark(Owner::Words, marks(found, look));
    }

    fn mark_same_texts(&mut self, side: Side) {
        let pane = &mut self.side(side).pane;
        let found = same_texts(pane.text(), pane.selection(), Matching::default());
        let look = Look {
            class: Some("selectionHighlight".into()),
            ..Look::default()
        };
        pane.mark(Owner::SameText, marks(found, look));
        self.wants_frame = true;
    }
}
