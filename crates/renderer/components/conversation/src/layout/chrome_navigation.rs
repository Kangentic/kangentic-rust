//! What a control around the screens does with the settings open: `chrome-navigation.ts`.

use kangentic_ui_stores::config::Configs;

/// Opens or closes what a control stands for. The settings cover everything, so a press leaves them first. What
/// they covered then shows, and the press has done enough when that is what was asked for.
pub fn open_from_chrome(configs: &Configs, is_showing: bool, open: impl FnOnce()) {
    if configs.leave_settings() && is_showing {
        return;
    }
    open();
}
