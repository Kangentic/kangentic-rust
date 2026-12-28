//! Opening what an imported item came from, through the core.

use kangentic_core_link::Request;
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_kit::link::Core;
use kangentic_ui_utils_board::external_issue_link::Shell;

use crate::asking::{ask, go_on};
use crate::messages::OpenPath;

pub struct CoreShell<'a>(pub &'a Core);

impl CoreShell<'_> {
    fn send<Message: Request>(&self, message: Message) {
        let core = self.0.clone();
        drop(go_on(async move {
            if let Err(error) = ask(&core, message).await {
                // As in the original, nobody hears of it. The core has reported it.
                tracing::warn!(
                    error = error.message,
                    name = Message::NAME,
                    "nothing was opened"
                );
            }
        }));
    }
}

impl Shell for CoreShell<'_> {
    fn open_path(&self, path: &str) {
        self.send(OpenPath {
            dir_path: path.to_owned(),
        });
    }

    fn open_external(&self, url: &str) {
        self.send(OpenExternal {
            url: url.to_owned(),
        });
    }
}
