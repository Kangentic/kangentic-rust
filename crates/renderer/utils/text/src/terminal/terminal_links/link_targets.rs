//! Where one terminal's links open: the default browser, and the Kangentic browser when there is one beside
//! it. A link asks at the hover for its tip and at the click to open, so the two always agree.

use std::rc::Rc;

use kangentic_shared_types::{LinkClickTarget, OrUnknown};

use crate::links::link_open::{LinkActionPlan, LinkTarget, plan_link_actions};

/// The Kangentic browser beside a terminal.
pub trait TerminalLinkBrowser {
    /// Shows the browser if it is hidden and loads the URL in it. The keyboard stays with the terminal, except
    /// for a browser in a window of its own, which comes to the front.
    fn open(&self, url: &str);
}

/// The user's "Click opens links in" setting.
#[must_use]
pub fn read_link_click_target(
    link_click_target: Option<&OrUnknown<LinkClickTarget>>,
) -> LinkClickTarget {
    link_click_target
        .and_then(OrUnknown::known)
        .unwrap_or(LinkClickTarget::Default)
}

pub struct TerminalLinkTargets {
    /// The browser beside the terminal now.
    pub get_browser: Box<dyn Fn() -> Option<Rc<dyn TerminalLinkBrowser>>>,
    pub open_external: Box<dyn Fn(&str)>,
    /// Reads the setting now. See [`read_link_click_target`].
    pub read_click_target: Box<dyn Fn() -> LinkClickTarget>,
    pub is_mac: bool,
}

impl TerminalLinkTargets {
    /// What a link offers now: a changed setting or a closed browser shows at the next hover.
    #[must_use]
    pub fn plan(&self) -> LinkActionPlan {
        plan_link_actions(
            (self.read_click_target)(),
            (self.get_browser)().is_some(),
            self.is_mac,
        )
    }

    /// Opens a URL the caller already checked is http(s).
    pub fn open(&self, target: LinkTarget, url: &str) {
        let browser = match target {
            LinkTarget::KangenticBrowser => (self.get_browser)(),
            LinkTarget::DefaultBrowser => None,
        };
        match browser {
            Some(browser) => browser.open(url),
            None => (self.open_external)(url),
        }
    }
}
