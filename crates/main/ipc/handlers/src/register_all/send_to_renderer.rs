//! `send-to-renderer.ts`: tells a window something, and writes that down in the log of messages.

use kangentic_diagnostics::logs::ipc_recorder::IpcRecorder;
use kangentic_ipc_task_lifecycle::app::Failure;
use serde_json::Value;

/// A window that messages are sent to.
pub trait Renderer {
    fn is_destroyed(&self) -> bool;

    /// `webContents.send`
    ///
    /// # Errors
    /// When the page is gone.
    fn send(&self, channel: &str, values: &[Value]) -> Result<(), Failure>;
}

/// `recordPush` of the log of messages.
pub trait PushLog {
    fn record(&self, channel: &str, values: Vec<Value>, is_dropped: bool);
}

impl PushLog for IpcRecorder {
    fn record(&self, channel: &str, values: Vec<Value>, is_dropped: bool) {
        self.record_push(channel, || values, is_dropped);
    }
}

/// `sendToRenderer`. For a window that is closed, the log says that the message was dropped.
///
/// # Errors
/// When the page is gone though its window is not. The log then says nothing.
pub fn send_to_renderer(
    window: &dyn Renderer,
    log: &dyn PushLog,
    channel: &str,
    values: Vec<Value>,
) -> Result<(), Failure> {
    if window.is_destroyed() {
        log.record(channel, values, true);
        return Ok(());
    }
    window.send(channel, &values)?;
    log.record(channel, values, false);
    Ok(())
}
