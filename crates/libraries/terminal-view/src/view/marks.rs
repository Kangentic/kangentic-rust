//! The marks a search leaves on the lines.
//!
//! Follows `DecorationService.ts` of xterm.js.
//! Copyright (c) 2022 The xterm.js authors. MIT License.

use crate::find::Mark;
use crate::model::Content;

/// A mark with its line counted from the first line there ever was, so it moves up with its text.
#[derive(Debug)]
struct Placed {
    mark: Mark,
    line: i64,
    on_alternate: bool,
}

/// In the order they were made, which is the order they are drawn in.
#[derive(Debug, Default)]
pub(super) struct Marks(Vec<Placed>);

impl Marks {
    pub(super) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn add(&mut self, content: &Content, mark: Mark) {
        self.0.push(Placed {
            mark,
            line: i64::from(mark.line) + content.buffer().trimmed as i64,
            on_alternate: content.is_alternate(),
        });
    }

    /// Whether one of the lines dropped from the top since `before` had a mark.
    pub(super) fn were_on_dropped(&self, content: &Content, before: u64) -> bool {
        let dropped = before as i64..content.buffer().trimmed as i64;
        self.0.iter().any(|placed| {
            placed.on_alternate == content.is_alternate() && dropped.contains(&placed.line)
        })
    }

    /// Takes the marks out whose lines were dropped from the top.
    pub(super) fn follow(&mut self, content: &Content) {
        let trimmed = content.normal_buffer().trimmed as i64;
        let on_screen = content.buffer().trimmed as i64;
        self.0.retain(|placed| {
            let first = if placed.on_alternate {
                on_screen
            } else {
                trimmed
            };
            placed.line >= first
        });
    }

    pub(super) fn drop_active(&mut self) {
        self.0.retain(|placed| !placed.mark.is_active);
    }

    pub(super) fn drop_found(&mut self) {
        self.0.retain(|placed| placed.mark.is_active);
    }

    /// The alternate screen closed.
    pub(super) fn drop_alternate(&mut self) {
        self.0.retain(|placed| !placed.on_alternate);
    }

    pub(super) fn iter<'a>(&'a self, content: &'a Content) -> impl Iterator<Item = Mark> + 'a {
        self.0.iter().filter_map(|placed| {
            let buffer = if placed.on_alternate {
                content.buffer()
            } else {
                content.normal_buffer()
            };
            let line = i32::try_from(placed.line - buffer.trimmed as i64).ok()?;
            (line >= 0).then_some(Mark {
                line,
                ..placed.mark
            })
        })
    }
}
