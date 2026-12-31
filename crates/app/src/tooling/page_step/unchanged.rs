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

use crate::tooling::preview::{KeptPages, is_code};

/// Holds a [`KeptFor`], as JSON.
pub const KEPT: &str = "KANGENTIC_LIVE_KEPT";

/// Beside the code, and names it.
const ID: &str = "page.id";

/// The first line that `dx` adds to the end of the page's script after this step. With the additions twice in it, no browser
/// takes the script.
const ADDED: &str = "\nexport { __wbg_get_imports };\n";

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
pub fn hand_back(folder: &Path, name: &str) -> bool {
    let Some(kept) = KeptFor::here() else {
        return false;
    };
    let done =
        KeptPages::page(kept.kept).hand_back(&kept.checkout, &kept.tools, kept.since, folder);
    let is_back = match done {
        Ok(false) => return false,
        Ok(true) => take_off_additions(&folder.join(format!("{name}.js"))).unwrap_or(false),
        Err(_) => false,
    };
    if !is_back {
        forget_code(folder);
    }
    is_back
}

/// The step writes every file again. Its code can be a second name of the kept one, and that one has to stay as it is.
fn forget_code(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if is_code(&entry.path()) {
            // One that is in use stays. The step then writes into it, and into the kept page with
            // it.
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Makes the script of a finished page again what this step wrote. False for one without the additions that are known here.
fn take_off_additions(script: &Path) -> io::Result<bool> {
    let text = fs::read_to_string(script)?;
    let Some((own, _)) = text.split_once(ADDED) else {
        return Ok(false);
    };
    fs::write(script, own)?;
    Ok(true)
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
    fn a_script_loses_what_dx_added_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("app.js");
        let own = "export { initSync, __wbg_init as default };\nexport { wasm as __wasm }\n";
        // `run_wasm_bindgen` and `write_js_glue_shim` of `dx` 0.7.10.
        let added = "\nexport { __wbg_get_imports };\n\nglobalThis.__wasm_split_main_initSync = initSync;\n";
        fs::write(&script, [own, added].concat()).unwrap();
        assert!(take_off_additions(&script).unwrap());
        assert_eq!(fs::read_to_string(&script).unwrap(), own);
        assert!(
            !take_off_additions(&script).unwrap(),
            "another dx adds something else"
        );
    }

    #[test]
    fn a_kept_page_that_came_back_in_part_is_not_written_into() {
        let folder = tempfile::tempdir().unwrap();
        let (kept, back) = (folder.path().join("kept.wasm"), folder.path().join("wasm"));
        fs::write(&kept, "the code").unwrap();
        fs::create_dir(&back).unwrap();
        fs::hard_link(&kept, back.join("app.wasm")).unwrap();
        fs::write(back.join("app.js"), "the script").unwrap();
        forget_code(&back);
        fs::write(back.join("app.wasm"), "the next code").unwrap();
        assert_eq!(fs::read_to_string(kept).unwrap(), "the code");
        assert!(back.join("app.js").exists());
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
