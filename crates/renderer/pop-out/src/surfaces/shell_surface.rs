use super::{follow_exits, follow_sessions};
use crate::app::PopOutApp;
use kangentic_ui_stores_board::screen::Life;

pub(crate) fn bootstrap(app: &PopOutApp, life: &Life) {
    follow_sessions(app, life);
    // Kept from the original: only this window takes the exit of a suspended session for its end.
    follow_exits(app, life, false);
}
