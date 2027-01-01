//! `system.ts`: the messages about the app itself and the computer it runs on. Each group of them has a file.

pub mod agent_commands;
pub mod agents;
pub mod clipboard;
pub mod dialogs;
pub mod git;
pub mod handoffs;
pub mod notifications;
pub mod picker_start_folder;
pub mod settings;
pub mod shell;
pub mod windows;

use std::fmt;
use std::rc::Rc;

use kangentic_pop_out::{MessageTarget, WindowBroadcast};

/// `broadcast(mainWindow, channel)`: tells the main window, and each other window that listens to the channel.
pub trait Broadcasts {
    fn broadcast(&self, channel: &str);
}

/// The windows of the app.
#[derive(Clone)]
pub struct AppWindows {
    pub main: Rc<dyn MessageTarget>,
    pub others: Rc<WindowBroadcast>,
}

impl Broadcasts for AppWindows {
    fn broadcast(&self, channel: &str) {
        self.others.send(&*self.main, channel, &[]);
    }
}

impl fmt::Debug for AppWindows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppWindows").finish_non_exhaustive()
    }
}

/// `text || null`
fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}
