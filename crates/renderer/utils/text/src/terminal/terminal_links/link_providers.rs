//! Finds the links on a terminal's row, and says what the pointer does on one.

use std::future::Future;
use std::rc::Rc;

use kangentic_shared_domain::browser::{TERMINAL_LINK_SCHEMES, is_allowed_external_url};
use kangentic_shared_domain::js::{first_units, length};
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;

use super::buffer_line_text::{
    CellRange, LogicalLine, TerminalBuffer, cell_range_of, read_logical_line,
};
use super::link_gesture::TerminalLinkGesture;
use super::link_path_cache::LinkPathCache;
use super::link_targets::TerminalLinkTargets;
use super::link_tip::{LinkHover, TerminalLinkKind};
use super::parse_links::{TextSpan, parse_paths, parse_urls};
use crate::links::link_open::is_link_open_gesture;

/// A link on the screen, as its provider found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalLink {
    pub range: CellRange,
    /// What the cells show: a URL, or a path with its `:line:column`.
    pub text: String,
    /// What a click opens: the URL, or the path alone.
    pub target: String,
}

fn hover(kind: TerminalLinkKind, link: &TerminalLink, client_y: f64) -> LinkHover {
    LinkHover {
        client_y,
        range: link.range,
        kind,
        osc8_uri: None,
    }
}

/// A row of the buffer, counted from 1.
fn logical_line(terminal: &dyn TerminalBuffer, buffer_row: u32) -> LogicalLine {
    read_logical_line(terminal, buffer_row.saturating_sub(1))
}

/// The `http(s)` URLs a terminal shows.
pub struct UrlLinkProvider {
    pub terminal: Rc<dyn TerminalBuffer>,
    pub gesture: Rc<TerminalLinkGesture>,
    pub targets: Rc<TerminalLinkTargets>,
}

impl UrlLinkProvider {
    /// The links on a row of the buffer, counted from 1. It never waits, since a terminal shows no link
    /// until every provider has answered.
    #[must_use]
    pub fn links(&self, buffer_row: u32) -> Vec<TerminalLink> {
        let line = logical_line(&*self.terminal, buffer_row);
        let links = parse_urls(&line.text).into_iter().filter_map(|parsed| {
            Some(TerminalLink {
                range: cell_range_of(&line, parsed.span.start, parsed.span.end)?,
                text: parsed.url.clone(),
                target: parsed.url,
            })
        });
        links
            .filter(|link| link.range.touches_row(buffer_row))
            .collect()
    }

    /// The pointer is on the link. When it goes, tell the gesture (`note_link_leave`).
    pub fn hover(&self, link: &TerminalLink, client_y: f64) {
        self.gesture
            .note_link_hover(Some(hover(TerminalLinkKind::Url, link, client_y)));
    }

    /// A click on the link, at its release.
    pub fn activate(&self, link: &TerminalLink, click: &ClickModifiers) {
        let Some(target) = self.targets.plan().target_for(click) else {
            return;
        };
        // A plain click that turned into a drag, or only brought the terminal forward, opens nothing.
        if self.gesture.opens_on_release(click)
            && is_allowed_external_url(&link.target, &TERMINAL_LINK_SCHEMES)
        {
            self.targets.open(target, &link.target);
        }
    }
}

/// The file paths a terminal shows that exist.
pub struct PathLinkProvider {
    pub terminal: Rc<dyn TerminalBuffer>,
    pub gesture: Rc<TerminalLinkGesture>,
    pub cache: Rc<LinkPathCache>,
    /// Shows a printed path in the file manager.
    pub reveal_path: Box<dyn Fn(&str)>,
    pub is_mac: bool,
}

impl PathLinkProvider {
    /// The links on a row of the buffer, counted from 1. Ask when the pointer enters a row, never while
    /// drawing. `None` for a row with no path in it, and when the main process gave no answer.
    ///
    /// The row is read, and the main process asked, by the call. The future only waits.
    pub fn links(
        &self,
        buffer_row: u32,
    ) -> impl Future<Output = Option<Vec<TerminalLink>>> + use<> {
        let line = logical_line(&*self.terminal, buffer_row);
        let urls: Vec<TextSpan> = parse_urls(&line.text)
            .into_iter()
            .map(|url| url.span)
            .collect();
        let candidates = parse_paths(&line.text, &urls);
        let paths = candidates.iter().map(|parsed| parsed.path.clone());
        let unanswered: Vec<String> = paths
            .filter(|path| self.cache.peek(path).is_none())
            .collect();
        let cache = Rc::clone(&self.cache);
        // Every path of the row in one call.
        let lookup = (!unanswered.is_empty()).then(|| cache.resolve(unanswered));
        async move {
            if candidates.is_empty() {
                return None;
            }
            if let Some(lookup) = lookup {
                lookup.await.ok()?;
            }
            let existing = candidates
                .into_iter()
                .filter(|parsed| cache.peek(&parsed.path) == Some(true));
            let links = existing.filter_map(|parsed| {
                Some(TerminalLink {
                    range: cell_range_of(&line, parsed.span.start, parsed.span.end)?,
                    text: text_of(&line.text, parsed.span).to_owned(),
                    target: parsed.path,
                })
            });
            Some(
                links
                    .filter(|link| link.range.touches_row(buffer_row))
                    .collect(),
            )
        }
    }

    /// The pointer is on the link. When it goes, tell the gesture (`note_link_leave`).
    pub fn hover(&self, link: &TerminalLink, client_y: f64) {
        self.gesture
            .note_link_hover(Some(hover(TerminalLinkKind::Path, link, client_y)));
    }

    /// A click on the link, at its release.
    pub fn activate(&self, link: &TerminalLink, click: &ClickModifiers) {
        if is_link_open_gesture(click, self.is_mac) {
            (self.reveal_path)(&link.target);
        }
    }
}

fn text_of(text: &str, span: TextSpan) -> &str {
    let before = first_units(text, span.start);
    let rest = &text[before.len()..];
    first_units(rest, span.end - length(before))
}
