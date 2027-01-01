//! What a click on a link does, everywhere a link shows: in a terminal, on a PR pill, in a task's artifacts.
//!
//! A plain click opens the browser the user chose in the settings, and Ctrl+Click (Cmd on a Mac) the other
//! one. A place with no Kangentic browser beside it opens the default browser on both.

use kangentic_i18n::{Message, msg};
use kangentic_shared_content::keybindings::registry::CLICK_TOKEN;
use kangentic_shared_types::LinkClickTarget;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use serde::{Deserialize, Serialize};

/// Where a link opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkTarget {
    DefaultBrowser,
    KangenticBrowser,
}

impl LinkTarget {
    /// What every tip calls the place.
    #[must_use]
    pub const fn label(self) -> Message {
        match self {
            Self::DefaultBrowser => msg!("Open in default browser"),
            Self::KangenticBrowser => msg!("Open in Kangentic browser"),
        }
    }

    const fn other(self) -> Self {
        match self {
            Self::DefaultBrowser => Self::KangenticBrowser,
            Self::KangenticBrowser => Self::DefaultBrowser,
        }
    }
}

/// The plain click, as a shortcut a tip draws as key chips.
pub const PLAIN_CLICK_COMBO: &str = CLICK_TOKEN;
/// `Mod+` and [`CLICK_TOKEN`].
pub const MODIFIED_CLICK_COMBO: &str = "Mod+Mouse:Left";

/// One way to open a link: the place, and the click that does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LinkAction {
    pub target: LinkTarget,
    pub combo: &'static str,
}

/// Cmd, or Ctrl off a Mac: the click that opens the other browser. Ctrl+click on a Mac is a right click.
#[must_use]
pub const fn is_link_open_gesture(click: &ClickModifiers, is_mac: bool) -> bool {
    click.meta_key || (click.ctrl_key && !is_mac)
}

/// A click with no modifier held. Shift and Alt clicks are left to whatever owns them (a selection).
#[must_use]
pub fn is_plain_click(click: &ClickModifiers) -> bool {
    *click == ClickModifiers::default()
}

/// What a tip lists for one link at one moment, and how a click is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkActionPlan {
    plain: LinkTarget,
    /// What Ctrl or Cmd opens when it is another place.
    modified: Option<LinkTarget>,
    is_mac: bool,
}

impl LinkActionPlan {
    /// The tip's rows, the plain click first.
    #[must_use]
    pub fn actions(&self) -> Vec<LinkAction> {
        let plain = LinkAction {
            target: self.plain,
            combo: PLAIN_CLICK_COMBO,
        };
        let modified = self.modified.map(|target| LinkAction {
            target,
            combo: MODIFIED_CLICK_COMBO,
        });
        std::iter::once(plain).chain(modified).collect()
    }

    /// Where this click opens the link, or `None` when it names no action.
    #[must_use]
    pub fn target_for(&self, click: &ClickModifiers) -> Option<LinkTarget> {
        if is_link_open_gesture(click, self.is_mac) {
            return Some(self.modified.unwrap_or(self.plain));
        }
        is_plain_click(click).then_some(self.plain)
    }
}

/// The plan for one link at one moment. `click_opens` is the user's setting.
#[must_use]
pub fn plan_link_actions(
    click_opens: LinkClickTarget,
    kangentic_browser_available: bool,
    is_mac: bool,
) -> LinkActionPlan {
    let plain = match click_opens {
        LinkClickTarget::Kangentic if kangentic_browser_available => LinkTarget::KangenticBrowser,
        _ => LinkTarget::DefaultBrowser,
    };
    LinkActionPlan {
        plain,
        modified: kangentic_browser_available.then(|| plain.other()),
        is_mac,
    }
}
