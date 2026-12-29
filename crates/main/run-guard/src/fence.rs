//! Which processes this program may end, and the one door through which it ends them.
//!
//! Other agents and dev servers run on the same computer, as the same user. A number that Windows gave out again, a
//! tag or a folder can name one of them. So nothing here trusts a number. [`Fence`] opens the process, asks the system whether
//! that very process is behind the fence, and ends it through what it has opened. What is outside is refused and written to the
//! log. A caller never tries it another way.
//!
//! - **A preview on Windows:** behind the fence is what is in the preview's job (`windows.rs`).
//! - **The test container:** all of it, because nothing of the owner's is in it.
//! - **Anywhere else:** nothing on Windows. On macOS and Linux the programs that this one started and still knows, by their
//!   number and the time of their start (`unix.rs`).

use std::sync::OnceLock;

use crate::{RunGuard, TestBox};

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::{OwnChildren, ProcessSignal};
#[cfg(windows)]
pub use windows::{JobError, PreviewJobHolder, Tree, TreeEnd};

/// Why a process was not ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotEnded {
    #[error("there is no such process any more")]
    Gone,
    #[error("it is not a program of this preview")]
    Outside,
    #[error("this program may end no process here")]
    NoFence,
    #[error("the system refused it")]
    Refused,
}

/// Why this program is in no preview's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "agents and terminals start only in a preview that its launcher has put in a job, and this is none: {missing}"
)]
pub struct NotInAPreview {
    pub(crate) missing: &'static str,
}

/// Says that this program is in the job of the preview that has this data folder. Only [`PreviewJob::here`] makes one, and it
/// asks the system. There is no flag, no variable and no file for it. Whoever makes such a job by hand has built the fence, and
/// every end stays inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewJob(());

impl PreviewJob {
    /// # Errors
    /// When this program is in no such job, or the job would let its programs leave or live on. On macOS and Linux always.
    pub fn here(guard: &RunGuard) -> Result<Self, NotInAPreview> {
        #[cfg(windows)]
        let is_in = windows::is_in_job_of(guard);
        #[cfg(not(windows))]
        let is_in = {
            let _ = guard;
            Err(NotInAPreview {
                missing: "only Windows has such jobs",
            })
        };
        is_in.map(|()| Self(()))
    }
}

/// See the module.
#[derive(Debug)]
pub struct Fence(Behind);

#[derive(Debug)]
enum Behind {
    /// The test container.
    Everything,
    /// What is in the job of this name.
    #[cfg(windows)]
    Job(windows::JobName),
    /// See the module.
    Nothing,
}

impl Fence {
    /// Finds out once which fence this program is behind. Its first lines call it, before anything can start or end.
    pub fn enter(guard: &RunGuard) {
        #[cfg(windows)]
        if PreviewJob::here(guard).is_ok() {
            // The second one is the same.
            let _ = ENTERED.set(Self(Behind::Job(windows::JobName::of(guard))));
        }
        #[cfg(not(windows))]
        let _ = guard;
    }

    /// The one this program is behind.
    #[must_use]
    pub fn here() -> &'static Self {
        static OTHER: OnceLock<Fence> = OnceLock::new();
        ENTERED.get().unwrap_or_else(|| {
            OTHER.get_or_init(|| {
                Self(match TestBox::here() {
                    Ok(_) => Behind::Everything,
                    Err(_) => Behind::Nothing,
                })
            })
        })
    }

    /// Whether this program is in a preview's job.
    #[must_use]
    pub fn is_of_a_preview(&self) -> bool {
        !matches!(self.0, Behind::Everything | Behind::Nothing)
    }
}

static ENTERED: OnceLock<Fence> = OnceLock::new();

/// Writes down a refusal, because whoever asked goes on as if the process were gone.
fn refused(pid: u32, why: NotEnded) -> NotEnded {
    if why != NotEnded::Gone {
        tracing::warn!("[fence] process {pid} was not ended: {why}");
    }
    why
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn no_other_system_has_the_job_of_a_preview() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let refused = PreviewJob::here(&guard).unwrap_err();
        assert_eq!(refused.missing, "only Windows has such jobs");
        Fence::enter(&guard);
        assert!(!Fence::here().is_of_a_preview());
    }
}
