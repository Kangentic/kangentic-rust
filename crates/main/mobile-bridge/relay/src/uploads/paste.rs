//! Pastes uploaded files into a session, as dropping them on its terminal does.

use std::pin::Pin;
use std::sync::Arc;

use kangentic_shared_domain::terminal::{
    convert_path_for_shell, drop_paste_packets, quote_for_shell, resolve_image_paste_text,
};
use kangentic_shared_types::{PastedImageCapability, StoredCliTarget};

use super::store::{AgentPathOutcome, StagedUpload, UploadStore};
use kangentic_analytics::outside::{BoxError, Platform};

/// Where a session's agent runs, when that is not this computer's own shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastePlace {
    Ssh { shell_name: String },
    Wsl,
}

/// The shell a session runs in, and the recorded place of its agent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionPathContext {
    pub shell: String,
    pub cli_target: Option<StoredCliTarget>,
}

pub type Pasting = Pin<Box<dyn Future<Output = Result<(), BoxError>> + Send>>;

/// What a paste asks the sessions and the agents for.
pub trait PasteSessions: Send + Sync {
    fn permission_prompt_open(&self, session_id: &str) -> bool;

    /// Whether the program in the terminal turned bracketed paste on. `None` when that is not known.
    fn bracketed_paste_mode(&self, session_id: &str) -> Option<bool>;

    fn path_context(&self, session_id: &str) -> Option<SessionPathContext>;

    /// What the session's agent does with a pasted image. `None` when the session has no agent the app knows.
    fn pasted_images(&self, session_id: &str) -> Option<PastedImageCapability>;

    /// `placeFromStored`
    fn place_from_stored(&self, target: &StoredCliTarget) -> Option<PastePlace>;

    /// `cliPathForTarget`: a file here, as the target's WSL distro names it.
    fn path_in_wsl(&self, local_path: &str, target: &StoredCliTarget) -> String;

    /// `terminalSubmit.pasteContent`, bracketed and with `mobile-bridge` as its source.
    fn paste_content(&self, session_id: &str, packets: Vec<String>) -> Pasting;
}

/// What a paste asks the [`UploadStore`] for.
pub trait PastedUploads: Sync {
    fn agent_path_for(
        &self,
        upload: &StagedUpload,
    ) -> impl Future<Output = AgentPathOutcome> + Send;

    fn mark_pasted(&self, upload: &StagedUpload) -> impl Future<Output = ()> + Send;
}

impl PastedUploads for UploadStore {
    async fn agent_path_for(&self, upload: &StagedUpload) -> AgentPathOutcome {
        Self::agent_path_for(self, upload).await
    }

    async fn mark_pasted(&self, upload: &StagedUpload) {
        Self::mark_pasted(self, upload).await;
    }
}

/// Why nothing was pasted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PasteRefusal {
    #[error("the program in the terminal turned bracketed paste off")]
    PasteModeOff,
    /// The prompt would take the paste as its answer.
    #[error("the agent has a permission prompt open")]
    PermissionPrompt,
    #[error("{reason}")]
    NotOnHost { reason: String },
}

#[derive(Debug, thiserror::Error)]
pub enum PasteError {
    #[error(transparent)]
    Refused(#[from] PasteRefusal),
    /// The terminal did not take the text.
    #[error(transparent)]
    Terminal(BoxError),
}

fn check_prompt(sessions: &dyn PasteSessions, session_id: &str) -> Result<(), PasteRefusal> {
    if sessions.permission_prompt_open(session_id) {
        return Err(PasteRefusal::PermissionPrompt);
    }
    if sessions.bracketed_paste_mode(session_id) == Some(false) {
        return Err(PasteRefusal::PasteModeOff);
    }
    Ok(())
}

/// The text to paste for the files, one packet each, to be pasted bracketed.
///
/// The prompt is checked again once the paths are known, because they can wait for a copy to a host.
///
/// # Errors
/// When the terminal would not take the text as a paste, or a file is not where the agent runs.
pub async fn upload_packets_for_session(
    sessions: &dyn PasteSessions,
    store: &impl PastedUploads,
    session_id: &str,
    uploads: &[Arc<StagedUpload>],
    platform: Platform,
) -> Result<Vec<String>, PasteRefusal> {
    check_prompt(sessions, session_id)?;
    let context = sessions.path_context(session_id).unwrap_or_default();
    let target = context.cli_target.as_ref();
    let place = target.and_then(|target| Some((target, sessions.place_from_stored(target)?)));
    let shell_name = match &place {
        Some((_, PastePlace::Ssh { shell_name })) => shell_name,
        _ => &context.shell,
    };
    let capability = sessions.pasted_images(session_id);
    let mut items = Vec::with_capacity(uploads.len());
    for upload in uploads {
        let agent_path = match store.agent_path_for(upload).await {
            AgentPathOutcome::Path(path) => path,
            AgentPathOutcome::NotOnHost { reason } => {
                return Err(PasteRefusal::NotOnHost { reason });
            }
        };
        let agent_path = match &place {
            Some((target, PastePlace::Wsl)) => {
                sessions.path_in_wsl(&upload.facts.local_path.to_string_lossy(), target)
            }
            Some((_, PastePlace::Ssh { .. })) => agent_path,
            None => convert_path_for_shell(&agent_path, shell_name, platform.node_name()),
        };
        let quoted_path = quote_for_shell(&agent_path, Some(shell_name));
        items.push(if upload.facts.media_type.starts_with("image/") {
            resolve_image_paste_text(&quoted_path, &agent_path, capability.as_ref())
        } else {
            quoted_path
        });
    }
    check_prompt(sessions, session_id)?;
    Ok(drop_paste_packets(&items))
}

/// Pastes the files, and keeps them for the agent from then on. `paste_text` takes the place of
/// [`PasteSessions::paste_content`] when the files go in with a message.
///
/// # Errors
/// When nothing was pasted, or the terminal failed to take it.
pub async fn paste_uploads_into_session(
    sessions: &dyn PasteSessions,
    store: &impl PastedUploads,
    session_id: &str,
    uploads: &[Arc<StagedUpload>],
    paste_text: Option<Box<dyn FnOnce(Vec<String>) -> Pasting + Send>>,
) -> Result<(), PasteError> {
    let platform = Platform::current();
    let packets =
        upload_packets_for_session(sessions, store, session_id, uploads, platform).await?;
    for upload in uploads {
        store.mark_pasted(upload).await;
    }
    let pasting = match paste_text {
        Some(paste_text) => paste_text(packets),
        None => sessions.paste_content(session_id, packets),
    };
    pasting.await.map_err(PasteError::Terminal)
}
