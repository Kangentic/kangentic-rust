use super::{follow_exits, follow_sessions};
use crate::pop_out::app::PopOutApp;
use crate::screen::Life;

pub(in crate::pop_out) fn bootstrap(app: &PopOutApp, life: &Life) {
    follow_sessions(app, life);
    // Kept from the original: only this window takes the exit of a suspended session for its end.
    follow_exits(app, life, false);
}
