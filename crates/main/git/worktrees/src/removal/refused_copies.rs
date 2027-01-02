//! Remembers which worktrees that were set aside would not go, until it is sure enough to tell the user.
//!
//! A folder that another program is about to let go of answers exactly like one whose rights deny this user. So one
//! refusal says nothing yet, and the user hears of it when the same entry is refused again half a minute later.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use kangentic_shared_types::ProjectFolderLeft;
use tokio_util::sync::CancellationToken;

/// How long the same entry has to stay refused.
const REFUSAL_CONFIRM_MS: i64 = 30_000;

/// When the second look comes. A little later than that, so that the wait is always over by then.
pub(crate) const SECOND_LOOK_AFTER: Duration = Duration::from_millis(31_000);

/// Called once for each copy that stays on the disk because access to it is refused.
pub type FolderLeftListener = Arc<dyn Fn(ProjectFolderLeft) + Send + Sync>;

struct RefusedCopy {
    /// The entry that kept it, which has to be the same one the next time.
    blocked_path: Option<String>,
    first_refused_at: i64,
    is_told: bool,
}

/// What one more refusal of a copy means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// It needs a second look.
    TooEarly,
    /// The user has to hear of it now, and this was noted as done.
    Lasting,
    /// The user has heard of it.
    Told,
}

/// The copies this run was refused access to, and the second looks that are planned.
#[derive(Default)]
pub(crate) struct RefusedCopies {
    /// By their path.
    copies: HashMap<String, RefusedCopy>,
    /// By the key of the project, which has one at the most.
    second_looks: HashMap<String, CancellationToken>,
}

impl RefusedCopies {
    pub(crate) fn note(
        &mut self,
        copy: &str,
        blocked_path: Option<String>,
        now_ms: i64,
    ) -> Refusal {
        match self.copies.get_mut(copy) {
            Some(known) if known.is_told => Refusal::Told,
            Some(known) if known.blocked_path == blocked_path => {
                known.is_told = now_ms - known.first_refused_at >= REFUSAL_CONFIRM_MS;
                if known.is_told {
                    Refusal::Lasting
                } else {
                    Refusal::TooEarly
                }
            }
            _ => {
                let refused = RefusedCopy {
                    blocked_path,
                    first_refused_at: now_ms,
                    is_told: false,
                };
                self.copies.insert(copy.to_owned(), refused);
                Refusal::TooEarly
            }
        }
    }

    /// It is gone after all.
    pub(crate) fn forget(&mut self, copy: &str) {
        self.copies.remove(copy);
    }

    /// Notes a second look for the project. `None` when one is planned already. The token calls it off.
    pub(crate) fn plan(&mut self, key: &str) -> Option<CancellationToken> {
        if self.second_looks.contains_key(key) {
            return None;
        }
        let called_off = CancellationToken::new();
        self.second_looks.insert(key.to_owned(), called_off.clone());
        Some(called_off)
    }

    /// The second look begins, or it is called off. Either way another one can be planned.
    pub(crate) fn take_plan(&mut self, key: &str) -> Option<CancellationToken> {
        self.second_looks.remove(key)
    }
}
