//! Puts one terminal's links together: its URLs, the paths it prints, and the tip every link shows.

use std::rc::Rc;

use kangentic_i18n::t;

use super::buffer_line_text::{TerminalBuffer, read_range_text};
use super::link_gesture::{LinkOpenPredicate, TerminalLinkGesture};
use super::link_path_cache::{LinkPathCache, PathAnswers};
use super::link_providers::{PathLinkProvider, UrlLinkProvider};
use super::link_targets::TerminalLinkTargets;
use super::link_tip::{
    LinkHover, LinkTip, LinkTipView, TerminalLinkKind, TerminalLinkTip, link_tip_content, osc8_destination,
};
use crate::link_open::is_link_open_gesture;
use crate::open::{FormatComboSegments, TimedToastInput, ToastVariant, Toasts};
use crate::page::{Spawn, Timers};
use crate::tooltip::TipSlot;

/// What a terminal's links ask of the main process.
pub trait SessionLinkPaths {
    /// Which of the printed paths exist (`sessions.resolveLinkPaths`). It starts by the call, not by the first
    /// poll.
    fn resolve_link_paths(&self, session_id: &str, paths: Vec<String>) -> PathAnswers;
    /// Shows a printed path in the file manager (`sessions.revealLinkPath`). `shown` is told whether that
    /// worked. A call that failed did not.
    fn reveal_link_path(&self, session_id: &str, path: &str, shown: Box<dyn FnOnce(bool)>);
    /// Milliseconds since 1970, for the age of an answer.
    fn now(&self) -> f64;
}

/// Which presses open a link: a URL on a plain click or with Ctrl or Cmd, a path with Ctrl or Cmd. The
/// terminal's gesture claims exactly these.
#[must_use]
pub fn link_opens_on(targets: Rc<TerminalLinkTargets>) -> LinkOpenPredicate {
    Box::new(move |click, kind| match kind {
        TerminalLinkKind::Path => is_link_open_gesture(click, targets.is_mac),
        TerminalLinkKind::Url => targets.plan().target_for(click).is_some(),
    })
}

/// What a terminal needs for its links.
pub struct TerminalLinkParts {
    pub terminal: Rc<dyn TerminalBuffer>,
    pub gesture: Rc<TerminalLinkGesture>,
    pub targets: Rc<TerminalLinkTargets>,
    /// `None` while the terminal has no element, and then its links show no tip.
    pub tip_view: Option<Rc<dyn LinkTipView>>,
    pub tip_slot: Rc<TipSlot>,
    pub timers: Rc<dyn Timers>,
    pub spawn: Rc<dyn Spawn>,
    pub toasts: Rc<dyn Toasts>,
    pub format_combo_segments: FormatComboSegments,
}

/// One terminal's links. Dropped with the terminal, which takes its tip off the page.
pub struct TerminalLinks {
    /// Ask the providers in this order, after the links an agent gave an address itself (OSC 8).
    pub urls: UrlLinkProvider,
    /// `None` for a pane with no session, which has no folder to look in.
    pub paths: Option<PathLinkProvider>,
    pub tip: Option<Rc<TerminalLinkTip>>,
}

impl Drop for TerminalLinks {
    fn drop(&mut self) {
        if let Some(tip) = &self.tip {
            tip.dispose();
        }
    }
}

/// Makes a terminal's links. `session` is its session and the way to ask about that session's paths.
pub fn register_terminal_links(
    parts: TerminalLinkParts,
    session: Option<(&str, Rc<dyn SessionLinkPaths>)>,
) -> TerminalLinks {
    let TerminalLinkParts {
        terminal,
        gesture,
        targets,
        tip_view,
        tip_slot,
        timers,
        spawn,
        toasts,
        format_combo_segments,
    } = parts;
    let is_mac = targets.is_mac;

    let tip = tip_view.map(|view| {
        let (terminal, targets) = (Rc::clone(&terminal), Rc::clone(&targets));
        // Read each time a tip opens, so a changed setting or a closed browser shows at the next hover.
        let describe = move |hover: &LinkHover| {
            let actions = match hover.kind {
                TerminalLinkKind::Url => targets.plan().actions(),
                TerminalLinkKind::Path => Vec::new(),
            };
            let destination = hover
                .osc8_uri
                .as_deref()
                .and_then(|uri| osc8_destination(uri, &read_range_text(&*terminal, &hover.range)));
            link_tip_content(hover.kind, &actions, destination, &format_combo_segments)
        };
        TerminalLinkTip::new(view, timers, tip_slot, Box::new(describe))
    });
    if let Some(tip) = &tip {
        gesture.set_tip(Rc::clone(tip) as Rc<dyn LinkTip>);
    }

    let session = session.filter(|(session_id, _)| !session_id.is_empty());
    let paths = session.map(|(session_id, main)| {
        let session_id: Rc<str> = session_id.into();
        let ask_main = {
            let (session_id, main) = (Rc::clone(&session_id), Rc::clone(&main));
            move |paths| main.resolve_link_paths(&session_id, paths)
        };
        let clock = Rc::clone(&main);
        let reveal_path = move |printed_path: &str| {
            let (toasts, path) = (Rc::clone(&toasts), printed_path.to_owned());
            let shown = move |shown: bool| {
                if !shown {
                    show_path_gone(&*toasts, path);
                }
            };
            main.reveal_link_path(&session_id, printed_path, Box::new(shown));
        };
        PathLinkProvider {
            terminal: Rc::clone(&terminal),
            gesture: Rc::clone(&gesture),
            cache: Rc::new(LinkPathCache::new(ask_main, move || clock.now(), spawn)),
            reveal_path: Box::new(reveal_path),
            is_mac,
        }
    });
    TerminalLinks {
        urls: UrlLinkProvider {
            terminal,
            gesture,
            targets,
        },
        paths,
        tip,
    }
}

fn show_path_gone(toasts: &dyn Toasts, printed_path: String) {
    toasts.add_toast(TimedToastInput {
        title: t!("Couldn't show file"),
        message: Some(printed_path),
        reported: None,
        variant: ToastVariant::Warning,
    });
}
