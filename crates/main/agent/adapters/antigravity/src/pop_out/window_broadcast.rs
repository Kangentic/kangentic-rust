//! Sends a message to the main window and to every other window that shows what it is about.

use std::rc::Rc;

use serde_json::Value;

use super::{MessageTarget, PopOutWindowManager};

/// `recordPush` of `src/main/diagnostics/ipc-recorder.ts`: the message, what it carried, and whether no window
/// was there to hear it.
pub type RecordPush = dyn Fn(&str, &[Value], bool);

pub struct WindowBroadcast {
    pop_outs: Rc<PopOutWindowManager>,
    record_push: Box<RecordPush>,
}

impl WindowBroadcast {
    #[must_use]
    pub fn new(pop_outs: Rc<PopOutWindowManager>, record_push: Box<RecordPush>) -> Self {
        Self {
            pop_outs,
            record_push,
        }
    }

    /// `broadcast(mainWindow, channel, ...args)`
    pub fn send(&self, main_window: &dyn MessageTarget, channel: &str, args: &[Value]) {
        let main_window_hears = !main_window.is_destroyed();
        if main_window_hears {
            main_window.send(channel, args);
        }
        let pop_outs = self.pop_outs.windows_for_channel(channel);
        for window in &pop_outs {
            window.send(channel, args);
        }
        (self.record_push)(channel, args, !main_window_hears && pop_outs.is_empty());
    }
}
