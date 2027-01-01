//! What is marked for the cursor: the two brackets around it, its word wherever that stands, and the selected text.
//! Parts of `bracketMatching.js`, `wordHighlighter.js` and `multicursor.js`.
//!
//! The original marks a word on the left by what the language's own checks say it is, a variable for example. Here it is
//! the same text on both sides, as the original has it on the right.

use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use crate::page::diff::{BOTH, Side, State, act, at};
use crate::page::dom::timer::Timer;
use crate::page::side::SideView;
use crate::page::{Error, document};
use crate::ranges::Range;
use crate::view::cursor::Selection;
use crate::view::cursor::occurrences::{same_words, word_to_mark};
use crate::view::draw::overlays::{Decoration, Look, RulerColor};
use crate::view::pane::Owner;

/// How long the cursor has to rest, in milliseconds.
const REST: i32 = 50;

/// What waits to be marked in one text.
#[derive(Default)]
pub(in crate::page) struct Marking {
    brackets: Option<Timer>,
    words: Option<Timer>,
    /// Looks whether the focus is still in one of the two.
    leaving: Option<Timer>,
}

pub(in crate::page) fn marks(ranges: Vec<Range>, look: Look) -> Vec<Decoration> {
    let look = Rc::new(look);
    let mark = |range| Decoration {
        range,
        look: Rc::clone(&look),
    };
    ranges.into_iter().map(mark).collect()
}

impl SideView {
    /// Whether the focus is in the text or in something over it, such as the find widget.
    fn holds_focus(&self) -> bool {
        // A window behind others has none, and still knows which element had it.
        let has_window = document().is_ok_and(|page| page.has_focus().unwrap_or(true));
        has_window && self.focused().is_some()
    }

    /// What has the focus in it.
    fn focused(&self) -> Option<Element> {
        let focused = document().ok()?.active_element()?;
        self.editor
            .element
            .contains(Some(&focused))
            .then_some(focused)
    }

    pub(in crate::page) fn let_go_of_focus(&self) {
        if let Some(focused) = self
            .focused()
            .and_then(|focused| focused.dyn_into::<HtmlElement>().ok())
        {
            // Nothing depends on an answer.
            focused.blur().ok();
        }
    }
}

impl State {
    fn after(
        &self,
        wait: i32,
        side: Side,
        run: fn(&mut Self, Side),
    ) -> Result<Option<Timer>, Error> {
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
    pub(in crate::page) fn mark_for_cursor(&mut self, side: Side) -> Result<(), Error> {
        self.mark_same_texts(side);
        self.marking[at(side)].brackets = self.after(REST, side, Self::mark_brackets)?;
        self.marking[at(side)].words = self.after(REST, side, Self::mark_words)?;
        Ok(())
    }

    /// Hears that a text or something over it got the focus or lost it.
    pub(in crate::page) fn mark_for_focus(&mut self, side: Side) -> Result<(), Error> {
        self.marking[at(side)].brackets = self.after(REST, side, Self::mark_brackets)?;
        if self.side(side).is_focused {
            self.marking[at(side)].words = self.after(REST, side, Self::mark_words)?;
        } else {
            self.see_focus_leave(side)?;
        }
        Ok(())
    }

    /// Takes the marks of words away once the focus is in neither text, nor in anything over it.
    fn see_focus_leave(&mut self, side: Side) -> Result<(), Error> {
        self.marking[at(side)].leaving = self.after(0, side, |state, _| {
            if !state.sides.iter().any(SideView::holds_focus) {
                state.unmark_words();
            }
        })?;
        Ok(())
    }

    /// Forgets what was to be marked in texts that are gone.
    pub(in crate::page) fn forget_marking(&mut self) {
        self.marking = Default::default();
        self.marked_word = None;
    }

    /// Frames the brackets at the cursor or around it, in the text with the focus.
    pub(in crate::page) fn mark_brackets(&mut self, side: Side) {
        let view = self.side(side);
        let found = if view.holds_focus() {
            view.pane.matching_brackets()
        } else {
            Vec::new()
        };
        let looks = [false, true].map(|touches| {
            Rc::new(Look {
                class: Some("bracket-match".into()),
                inline_class: Some("bracket-match-inline".into()),
                ruler: touches.then_some(RulerColor::Bracket),
                ..Look::default()
            })
        });
        let found = found.into_iter().flat_map(|(brackets, touches)| {
            let look = &looks[usize::from(touches)];
            brackets.map(|range| Decoration {
                range,
                look: Rc::clone(look),
            })
        });
        let found = found.collect();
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
        let word = word_to_mark(
            pane.text(),
            pane.coloring(),
            Selection::at(selection.cursor),
        );
        let found = word.map_or_else(Vec::new, |word| same_words(pane.text(), word));
        self.unmark_words();
        let look = Look {
            class: Some("wordHighlightText".into()),
            ruler: Some(RulerColor::Word),
            ..Look::default()
        };
        self.side(side).pane.mark(Owner::Words, marks(found, look));
    }

    pub(in crate::page) fn mark_same_texts(&mut self, side: Side) {
        let view = &mut self.sides[at(side)];
        let found = self.finding[at(side)]
            .find
            .same_texts(&view.pane, view.is_focused);
        let pane = &mut view.pane;
        let look = Look {
            class: Some("selectionHighlight".into()),
            ..Look::default()
        };
        pane.mark(Owner::SameText, marks(found, look));
        self.wants_frame = true;
    }
}
