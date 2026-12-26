//! What the core tells every window by itself.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use kangentic_app_config::config::BoardWindow;
use kangentic_artifact_viewer::bridge::messages::{Push, PushShape, board_config, config, pushes};
use kangentic_core_link::SharedState;
use serde_json::Value;

use crate::messages::{AppPushes, AppStarted, SentPush};

/// By their channels.
static SHAPES: LazyLock<HashMap<&str, PushShape>> =
    LazyLock::new(|| pushes().into_iter().map(|shape| (shape.channel, shape)).collect());

/// The line to the windows. A copy is the same line.
#[derive(Clone)]
pub struct Pushes(Arc<SharedState<AppPushes>>);

impl Default for Pushes {
    fn default() -> Self {
        Self(Arc::new(SharedState::new(AppStarted::default())))
    }
}

impl Pushes {
    /// What the windows follow.
    pub fn state(&self) -> Arc<SharedState<AppPushes>> {
        Arc::clone(&self.0)
    }

    pub fn send(&self, push: &impl Push) {
        match SentPush::of(push) {
            Some(push) => self.put(push),
            None => tracing::error!("[push] a message could not be written"),
        }
    }

    fn put(&self, push: SentPush) {
        self.0.change(|started| {
            started.sent += 1;
            (vec![push], ())
        });
    }

    /// How many were sent so far. A window that follows hears this number as the state's revision.
    pub fn count(&self) -> u64 {
        self.0.read(|started| started.sent)
    }

    /// To every window whose kind hears this channel, for the parts that name a push by it.
    pub fn send_on(&self, channel: &str, values: &[Value]) {
        self.send_as(None, channel, values);
    }

    /// `webContents.send`, to one page alone. The main window's is `MAIN_PAGE`.
    pub fn send_to(&self, page: u32, channel: &str, values: &[Value]) {
        self.send_as(Some(page), channel, values);
    }

    fn send_as(&self, to: Option<u32>, channel: &str, values: &[Value]) {
        let Some(shape) = SHAPES.get(channel) else {
            tracing::error!("[push] no window knows {channel}");
            return;
        };
        let push = SentPush {
            channel: channel.to_owned(),
            method: shape.method.to_owned(),
            params: shape.params(values),
            to,
        };
        self.put(push);
    }

    /// For a window that connects later. Only the start says it, before any window is there.
    pub fn no_project(&self, why: String) {
        self.0.change(|started| {
            started.trouble = Some(why);
            (Vec::new(), ())
        });
    }

    /// False when no window is there to hear it.
    pub fn write_failed(&self, message: &str) -> bool {
        let is_heard = self.0.is_followed();
        if is_heard {
            self.send(&config::OnWriteFailed {
                message: message.to_owned(),
            });
        }
        is_heard
    }
}

impl BoardWindow for Pushes {
    fn config_changed(&self, project_id: &str) {
        self.send(&board_config::OnChanged {
            project_id: project_id.to_owned(),
        });
    }

    fn local_config_applied(&self, project_id: &str) {
        self.send(&board_config::OnLocalApplied {
            project_id: project_id.to_owned(),
        });
    }

    fn config_warnings(&self, project_id: &str, warnings: &[String]) {
        self.send(&board_config::OnWarnings {
            project_id: project_id.to_owned(),
            warnings: warnings.to_vec(),
        });
    }
}
