//! Links in the text: the ones a program writes with OSC 8, and the ones the page finds.
//!
//! Follows `browser/OscLinkProvider.ts` and `browser/Linkifier.ts` of xterm.js.
//! Copyright (c) 2019, 2022 The xterm.js authors. MIT License.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::model::Content;
use crate::model::line::Line;
use crate::select::Point;

/// A link and the cells it covers. Unlike the rest of this crate, `start` and `end` count from 1 and
/// `end` is the last cell, because the app's link finders do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub text: String,
    pub start: Point,
    pub end: Point,
}

impl Link {
    const fn covers(&self, at: Point, columns: i32) -> bool {
        let current = at.y * columns + at.x;
        self.first(columns) <= current && current <= self.last(columns)
    }

    const fn first(&self, columns: i32) -> i32 {
        self.start.y * columns + self.start.x
    }

    const fn last(&self, columns: i32) -> i32 {
        self.end.y * columns + self.end.x
    }

    pub(crate) const fn length(&self, columns: i32) -> i32 {
        self.last(columns) - self.first(columns) + 1
    }
}

/// A question to the page: which links are on a line. The page hands it back with its answer.
#[derive(Clone, Debug)]
pub struct Ask {
    pub(crate) finder: usize,
    /// The cell the mouse is on, counted from 1.
    pub(crate) at: Point,
    /// Shared by the questions asked together, so only one answer of them is shown.
    pub(crate) is_answered: Rc<Cell<bool>>,
}

impl Ask {
    /// Which of the page's link finders this is for, counted from 0.
    #[must_use]
    pub const fn finder(&self) -> usize {
        self.finder - 1
    }

    /// The line to look at, counted from 1 at the top of the history.
    #[must_use]
    pub const fn row(&self) -> i32 {
        self.at.y
    }
}

/// The program's own links, which come before the page's.
pub(crate) const PROGRAM: usize = 0;

/// A link the mouse can be on, and which finder it came from. `PROGRAM` is the program itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) finder: usize,
    pub(crate) link: Link,
}

impl Found {
    pub(crate) const fn covers(&self, at: Point, columns: i32) -> bool {
        self.link.covers(at, columns)
    }
}

/// What the mouse is on, and what is known about the links of that line.
#[derive(Debug, Default)]
pub(crate) struct Hover {
    pub(crate) current: Option<Found>,
    pub(crate) pressed: Option<Link>,
    /// Where the mouse last was, in pixels.
    pub(crate) mouse: Option<(f64, f64)>,
    pub(crate) last_cell: Option<Point>,
    pub(crate) is_inside: bool,
    pub(crate) was_resized: bool,
    pub(crate) row: i32,
    /// Each finder's answer for the line. None stands for a finder that found nothing.
    answers: Option<BTreeMap<usize, Option<Vec<Link>>>>,
}

impl Hover {
    pub(crate) const fn has_answers(&self) -> bool {
        self.answers.is_some()
    }

    pub(crate) fn start_line(&mut self, row: i32) {
        self.answers = Some(BTreeMap::new());
        self.row = row;
    }

    pub(crate) fn is_known(&self, finder: usize) -> bool {
        let answers = self.answers.as_ref();
        answers.is_some_and(|answers| matches!(answers.get(&finder), Some(Some(_))))
    }

    pub(crate) fn add_answer(&mut self, finder: usize, links: Option<Vec<Link>>) {
        if let Some(answers) = &mut self.answers {
            answers.insert(finder, links);
        }
    }

    /// The link to show for a finder's answer. A finder's links wait until every finder before it found
    /// nothing, or all of them answered.
    pub(crate) fn pick(
        &self,
        finder: usize,
        at: Point,
        is_answered: bool,
        finders: usize,
        columns: i32,
    ) -> Option<Found> {
        let answers = self.answers.as_ref()?;
        let link_of = |finder: usize| {
            let links = answers.get(&finder)?.as_ref()?;
            let link = links.iter().find(|link| link.covers(at, columns))?.clone();
            Some(Found { finder, link })
        };
        let is_first = (0..finder).all(|before| matches!(answers.get(&before), Some(None)));
        if is_first && let Some(found) = link_of(finder) {
            return Some(found);
        }
        (answers.len() == finders && !is_answered)
            .then(|| (0..finders).find_map(link_of))
            .flatten()
    }

    /// Once every finder answered, drops the links that overlap one from a finder before it.
    pub(crate) fn drop_overlaps(&mut self, finders: usize, columns: i32) {
        let Some(answers) = self
            .answers
            .as_mut()
            .filter(|answers| answers.len() == finders)
        else {
            return;
        };
        let mut kept: Vec<(i32, i32)> = Vec::new();
        for links in answers.values_mut().flatten() {
            links.retain(|link| {
                let (first, last) = (link.first(columns), link.last(columns));
                if first > last {
                    return true;
                }
                let overlaps = kept
                    .iter()
                    .any(|(start, end)| first <= *end && *start <= last);
                if !overlaps {
                    kept.push((first, last));
                }
                !overlaps
            });
        }
    }

    /// Whether a link found earlier is still where the mouse is.
    pub(crate) fn is_on_current(&self, at: Point, columns: i32) -> bool {
        self.current
            .as_ref()
            .is_some_and(|found| found.link.covers(at, columns))
    }
}

fn link_number(line: &Line, column: usize) -> u32 {
    line.extended(column).link
}

/// The links a program wrote on a line, counted from 1. None when there is no such line.
///
/// Two bugs of xterm are kept. It never finds a link that starts on the last letter of a line. And it
/// can take the one letter after a link for a link too, because it looks at that letter in a place where
/// it has meanwhile put a letter of the line above or below.
pub(crate) fn written_on(
    content: &Content,
    row: i32,
    is_web_address: fn(&str) -> bool,
) -> Option<Vec<Link>> {
    let line = content.buffer().line_at(row - 1)?;
    let mut links = Vec::new();
    let length = line.trimmed_len();
    let mut open: Option<(usize, u32)> = None;
    for column in 0..length {
        // A link starts on text, and goes on over the empty cells after it.
        if open.is_none() && !line.has_content(column) {
            continue;
        }
        let mut number = link_number(line, column);
        let Some((start, current)) = open else {
            open = (number != 0).then_some((column, number));
            continue;
        };
        let is_over = number != current;
        if !is_over && column + 1 < length {
            continue;
        }
        if let Some(link) = content.link(current) {
            let end = if is_over { column } else { column + 1 };
            let range = with_wrapped(content, row, (start, end), current, &mut number);
            if is_web_address(&link.uri) {
                links.push(Link {
                    text: link.uri.clone(),
                    ..range
                });
            }
        }
        open = (number != 0).then_some((column, number));
    }
    Some(links)
}

/// Joins a link with its parts on the lines above and below that belong to the same wrapped line.
/// `seen` is the link of the last cell it looked at.
///
/// When one link fills every line there is, xterm goes round its ring of lines forever and the page
/// freezes. The port stops after as many lines as there are.
fn with_wrapped(
    content: &Content,
    row: i32,
    (start, end): (usize, usize),
    number: u32,
    seen: &mut u32,
) -> Link {
    let buffer = content.buffer();
    let mut is_linked = |line: &Line, column: usize| {
        *seen = link_number(line, column);
        *seen == number
    };
    let most = buffer.lines.len() as i32;
    let (mut first_row, mut first) = (row, start);
    while first == 0
        && row - first_row < most
        && buffer
            .line_at(first_row - 1)
            .is_some_and(|line| line.is_wrapped)
        && let Some(above) = buffer.line_at(first_row - 2)
    {
        let length = above.trimmed_len();
        let part = (0..length)
            .rev()
            .take_while(|column| is_linked(above, *column))
            .count();
        if part == 0 {
            break;
        }
        first = length - part;
        first_row -= 1;
    }
    let (mut last_row, mut last) = (row, end);
    while last_row - row < most
        && let Some(line) = buffer.line_at(last_row - 1)
        && line.trimmed_len() == last
        && let Some(below) = buffer.line_at(last_row).filter(|below| below.is_wrapped)
    {
        let part = (0..below.trimmed_len())
            .take_while(|column| is_linked(below, *column))
            .count();
        if part == 0 {
            break;
        }
        last = part;
        last_row += 1;
    }
    Link {
        text: String::new(),
        start: Point {
            x: first as i32 + 1,
            y: first_row,
        },
        end: Point {
            x: last as i32,
            y: last_row,
        },
    }
}
