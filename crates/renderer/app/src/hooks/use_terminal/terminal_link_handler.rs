//! Opens the links an agent gave an address itself (OSC 8) in the browser the click names.
//!
//! It opens on the clicks every terminal link opens on, and only an `http(s)` address. A terminal that reads
//! OSC 8 links has to leave out every other scheme on its own too, as xterm did, so the check here is the second.

use std::rc::Rc;

use kangentic_shared_domain::browser::{TERMINAL_LINK_SCHEMES, is_allowed_external_url};
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;

use kangentic_ui_utils_text::terminal::terminal_links::buffer_line_text::CellRange;
use kangentic_ui_utils_text::terminal::terminal_links::link_gesture::TerminalLinkGesture;
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkTargets;
use kangentic_ui_utils_text::terminal::terminal_links::link_tip::{LinkHover, TerminalLinkKind};

pub struct TerminalLinkHandler {
    pub targets: Rc<TerminalLinkTargets>,
    pub gesture: Option<Rc<TerminalLinkGesture>>,
}

impl TerminalLinkHandler {
    /// A click on the link, at its release.
    pub fn activate(&self, click: &ClickModifiers, uri: &str) {
        let Some(target) = self.targets.plan().target_for(click) else {
            return;
        };
        if self
            .gesture
            .as_ref()
            .is_some_and(|gesture| !gesture.opens_on_release(click))
        {
            return;
        }
        if !is_allowed_external_url(uri, &TERMINAL_LINK_SCHEMES) {
            tracing::warn!("[terminal-link-handler] Blocked link with disallowed scheme: {uri}");
            return;
        }
        self.targets.open(target, uri);
    }

    /// The pointer is on the link. The tip gets the address, since the cells may read as something else.
    pub fn hover(&self, client_y: f64, uri: &str, range: CellRange) {
        if let Some(gesture) = &self.gesture {
            gesture.note_link_hover(Some(LinkHover {
                client_y,
                range,
                kind: TerminalLinkKind::Url,
                osc8_uri: Some(uri.to_owned()),
            }));
        }
    }

    pub fn leave(&self) {
        if let Some(gesture) = &self.gesture {
            gesture.note_link_leave();
        }
    }
}
