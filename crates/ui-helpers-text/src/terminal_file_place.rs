//! Where a terminal's program finds a file that is on this computer.

use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::terminal::convert_path_for_shell;
use kangentic_ui_helpers_board::open::{IpcFailureToastFields, Toasts};
use serde::{Deserialize, Serialize};

/// A path to paste into a terminal, with the shell whose quoting it takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalFilePlace {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell_name: Option<String>,
}

/// Copies files to where a session runs.
pub trait HostFiles {
    /// Copies the file to the session's SSH host and gives its place there, or `None` for a session on this
    /// computer (`sessions.copyFileToHost`).
    fn copy_file_to_host(
        &self,
        session_id: &str,
        file_path: &str,
    ) -> LocalBoxFuture<'static, Result<Option<TerminalFilePlace>, CaughtError>>;
}

/// The place of `file_path` for the terminal of a session.
///
/// A session on an SSH host gets the path of a copy there, and one on this computer (`platform`) the path in
/// its own shell's form. `None` when the copy did not land, which a toast says: a path that names nothing on
/// the host is never pasted.
pub async fn terminal_file_place(
    (host, toasts, failure_fields): (&dyn HostFiles, &dyn Toasts, IpcFailureToastFields),
    session_id: Option<&str>,
    file_path: &str,
    shell_name: Option<&str>,
    platform: &str,
) -> Option<TerminalFilePlace> {
    if let Some(session_id) = session_id.filter(|id| !id.is_empty()) {
        match host.copy_file_to_host(session_id, file_path).await {
            Ok(Some(on_host)) => return Some(on_host),
            Ok(None) => {}
            Err(error) => {
                let title = t!("Couldn't send the file to the host");
                toasts.add_toast(failure_fields(&error).into_toast(title));
                return None;
            }
        }
    }
    let shell = shell_name.filter(|name| !name.is_empty());
    Some(TerminalFilePlace {
        path: shell.map_or_else(
            || file_path.to_owned(),
            |shell| convert_path_for_shell(file_path, shell, platform),
        ),
        shell_name: shell_name.map(str::to_owned),
    })
}
