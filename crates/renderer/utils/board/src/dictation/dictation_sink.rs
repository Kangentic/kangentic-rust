//! Puts dictated text where it goes, again and again as the words change, and takes back what it put there.

use std::cell::Cell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;

use crate::dictation::dictation_target::DictationTarget;
use crate::dictation::guest_text_target::write_guest_field;
use crate::dictation::text_target::{
    ComposeTextTargetInput, compose_text_target_value, may_auto_submit, submit_text_target,
    write_content_editable, write_text_target,
};
use crate::js;
use crate::page::{GuestView, Page, Spawn};

/// What a terminal reads as Backspace.
const ERASE: &str = "\x7f";

/// The main process, which types into terminals.
pub trait DictationTerminal {
    fn live_write(&self, session_id: &str, text: &str);
    /// Takes back `erase_count` characters, types the text and presses Enter. It is started by the call, not by
    /// the first poll.
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        erase_count: usize,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>>;
}

/// The guest page's field as it was when dictation began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestAnchor {
    pub base_value: String,
    pub anchor_start: usize,
    pub anchor_end: usize,
    /// An editor made of ordinary elements.
    pub rich_text: bool,
}

/// What a sink works with.
pub struct SinkParts<CurrentPage> {
    pub page: CurrentPage,
    pub terminal: Rc<dyn DictationTerminal>,
    pub spawner: Rc<dyn Spawn>,
    /// Called around a text that is sent to a terminal with Enter, which takes a moment. No other text may go
    /// to that terminal in between.
    pub on_submit_started: Rc<dyn Fn()>,
    pub on_submit_settled: Rc<dyn Fn()>,
    pub guest_anchor: Option<GuestAnchor>,
}

/// The place the text goes to, for one dictation.
pub struct DictationSink<CurrentPage: Page> {
    place: Place<CurrentPage::Element>,
    parts: SinkParts<CurrentPage>,
    /// How many characters it has put there and may take back, in UTF-16 units.
    written: Cell<usize>,
}

enum Place<PageElement> {
    Terminal(String),
    Input {
        element: PageElement,
        base_value: String,
        anchor_start: usize,
        anchor_end: usize,
    },
    ContentEditable(PageElement),
    Guest(PageElement, GuestAnchor),
}

/// `None` for a target that takes no text: a password field, or a guest page whose field is not known.
#[must_use]
pub fn create_dictation_sink<CurrentPage>(
    target: DictationTarget<CurrentPage::Element>,
    parts: SinkParts<CurrentPage>,
) -> Option<DictationSink<CurrentPage>>
where
    CurrentPage: Page<Element: GuestView>,
{
    use crate::page::Element;
    let place = match target {
        DictationTarget::Terminal { session_id } => Place::Terminal(session_id),
        DictationTarget::Input { element } => {
            let base_value = element.value();
            let end = js::length(&base_value);
            let (anchor_start, anchor_end) = element.selection().unwrap_or((end, end));
            Place::Input {
                element,
                base_value,
                anchor_start,
                anchor_end,
            }
        }
        DictationTarget::ContentEditable { element } => Place::ContentEditable(element),
        DictationTarget::Guest { webview } => Place::Guest(webview, parts.guest_anchor.clone()?),
        DictationTarget::RefusedPassword => return None,
    };
    Some(DictationSink {
        place,
        parts,
        written: Cell::new(0),
    })
}

impl<CurrentPage> DictationSink<CurrentPage>
where
    CurrentPage: Page<Element: GuestView>,
{
    /// Puts this text in place of what it put before. False when the place is gone.
    fn replace_with(&self, text: &str) -> bool {
        let previous = self.written.get();
        let landed = match &self.place {
            Place::Terminal(session_id) => {
                let typed = ERASE.repeat(previous) + text;
                self.parts.terminal.live_write(session_id, &typed);
                true
            }
            Place::Input {
                element,
                base_value,
                anchor_start,
                anchor_end,
            } => {
                let composed = compose_text_target_value(ComposeTextTargetInput {
                    base_value,
                    anchor_start: *anchor_start,
                    anchor_end: *anchor_end,
                    text,
                });
                write_text_target(element, &composed.value, composed.caret)
            }
            Place::ContentEditable(element) => {
                write_content_editable(&self.parts.page, element, text, previous)
            }
            Place::Guest(webview, anchor) => {
                write_guest(webview, anchor, text, previous);
                true
            }
        };
        if landed {
            self.written.set(js::length(text));
        }
        landed
    }

    /// Shows the text heard so far.
    pub fn write(&self, text: &str) {
        self.replace_with(text);
    }

    /// Leaves the final text there. `auto_submit` then presses Enter, in a terminal and in a field that is the
    /// only one of its form. A guest page and an editor are never submitted.
    pub fn submit(&self, text: &str, auto_submit: bool) {
        let presses_enter = auto_submit && !js::trim(text).is_empty();
        if let Place::Terminal(session_id) = &self.place
            && presses_enter
        {
            self.send_to_terminal(session_id, text);
            return;
        }
        let landed = self.replace_with(text);
        self.written.set(0);
        if let Place::Input { element, .. } = &self.place
            && landed
            && presses_enter
            && may_auto_submit(Some(element))
        {
            submit_text_target(element);
        }
    }

    fn send_to_terminal(&self, session_id: &str, text: &str) {
        let erase_count = self.written.replace(0);
        (self.parts.on_submit_started)();
        let sending = self.parts.terminal.submit(session_id, text, erase_count);
        let on_settled = Rc::clone(&self.parts.on_submit_settled);
        self.parts.spawner.spawn(Box::pin(async move {
            if let Err(error) = sending.await {
                tracing::warn!(
                    "dictated text did not reach its terminal: {}",
                    error.message
                );
            }
            on_settled();
        }));
    }

    /// Takes back what it put there.
    pub fn clear(&self) {
        if self.written.get() == 0 {
            return;
        }
        let landed = self.replace_with("");
        // A field that is gone keeps the count, as in the original. No other place does.
        if landed || !matches!(self.place, Place::Input { .. }) {
            self.written.set(0);
        }
    }
}

fn write_guest(webview: &impl GuestView, anchor: &GuestAnchor, text: &str, previous_length: usize) {
    // The script has started, and nobody waits for its answer.
    if anchor.rich_text {
        drop(write_guest_field(
            webview,
            text,
            js::length(text),
            previous_length,
        ));
        return;
    }
    let composed = compose_text_target_value(ComposeTextTargetInput {
        base_value: &anchor.base_value,
        anchor_start: anchor.anchor_start,
        anchor_end: anchor.anchor_end,
        text,
    });
    drop(write_guest_field(
        webview,
        &composed.value,
        composed.caret,
        0,
    ));
}
