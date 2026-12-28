//! A page of which nothing has changed goes through its last step only once.
//!
//! `dx` 0.7.10 links the whole page at every start, and gives some 14,000 of its functions another order each time. So two
//! builds of the same sources do the same and differ in their bytes. When the window already shows the page of these sources,
//! this hands the very code of it to `dx`, which then makes patches for that one. Without it, the window would have to load its page
//! again a minute after it has opened.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::preview::KeptPages;

/// Holds a [`KeptFor`], as JSON.
pub const KEPT: &str = "KANGENTIC_LIVE_KEPT";

/// Beside the code, and names it.
const ID: &str = "page.id";

/// Where a kept page is, and what tells whether it is the one that `dx` builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptFor {
    pub kept: PathBuf,
    pub checkout: PathBuf,
    pub tools: String,
    /// When `dx` started. What was saved after that may be in the page or not.
    pub since: SystemTime,
}

impl KeptFor {
    /// For the environment. Empty is as good as none.
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    fn here() -> Option<Self> {
        serde_json::from_str(&env::var(KEPT).ok()?).ok()
    }
}

/// Puts the kept code into the folder that `dx` waits for. False when the page has to go through this step.
pub fn hand_back(folder: &Path) -> bool {
    let Some(kept) = KeptFor::here() else {
        return false;
    };
    let done =
        KeptPages::page(kept.kept).hand_back(&kept.checkout, &kept.tools, kept.since, folder);
    // The step writes every file again, so half of a page does no harm.
    done.unwrap_or(false)
}

/// Gives the code in the folder a name that no other has.
pub fn name(folder: &Path) -> io::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    fs::write(
        folder.join(ID),
        format!("{:x}-{:x}", now.as_nanos(), std::process::id()),
    )
}

/// The name of the code in this folder.
pub fn id_in(folder: &Path) -> io::Result<String> {
    fs::read_to_string(folder.join(ID))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_for_the_step_come_through_the_environment() {
        let kept = KeptFor {
            kept: PathBuf::from("a folder"),
            checkout: PathBuf::from("a checkout"),
            tools: "dx \"1\"".to_owned(),
            since: SystemTime::now(),
        };
        assert_eq!(serde_json::from_str::<KeptFor>(&kept.text()).unwrap(), kept);
    }

    #[test]
    fn each_page_has_a_name_of_its_own() {
        let folder = tempfile::tempdir().unwrap();
        assert!(id_in(folder.path()).is_err());
        name(folder.path()).unwrap();
        let first = id_in(folder.path()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        name(folder.path()).unwrap();
        assert_ne!(id_in(folder.path()).unwrap(), first);
    }
}
