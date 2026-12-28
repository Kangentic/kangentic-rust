//! The two small files a project keeps about its panes: each owner's page, and each Command Terminal's
//! layout.

use std::collections::HashSet;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_shared_types::{CommandTerminalBrowserState, Number};
use serde_json::{Map, Value};

/// Files that hold one JSON value.
pub trait StateFiles: Send + Sync {
    /// `None` when it cannot be read.
    fn read(&self, file: &Path) -> Option<String>;

    /// `safeWriteJson`: replaces the file in one step, and reports a failure itself. `source` names the file
    /// in that report.
    fn write_json(&self, file: &Path, value: &Value, source: &'static str);
}

fn read_members(files: &dyn StateFiles, file: &Path) -> Map<String, Value> {
    match files
        .read(file)
        .and_then(|text| serde_json::from_str(&text).ok())
    {
        Some(Value::Object(members)) => members,
        _ => Map::new(),
    }
}

/// The page each owner's pane shows, over the project's own default.
#[derive(Clone)]
pub struct BrowserUrlStore {
    files: Arc<dyn StateFiles>,
}

impl BrowserUrlStore {
    #[must_use]
    pub fn new(files: Arc<dyn StateFiles>) -> Self {
        Self { files }
    }

    fn file(project: &Path) -> PathBuf {
        project.join(".kangentic").join("browser-urls.json")
    }

    fn write(&self, project: &Path, urls: Map<String, Value>) {
        self.files
            .write_json(&Self::file(project), &Value::Object(urls), "browser_url");
    }

    /// Every owner with a page of its own, in the file's order. Each value is text.
    #[must_use]
    pub fn read(&self, project: &Path) -> Map<String, Value> {
        let mut urls = read_members(&*self.files, &Self::file(project));
        urls.retain(|_, url| url.as_str().is_some_and(|url| !url.is_empty()));
        urls
    }

    #[must_use]
    pub fn get(&self, project: &Path, owner: &str) -> Option<String> {
        Some(self.read(project).get(owner)?.as_str()?.to_owned())
    }

    pub fn set(&self, project: &Path, owner: &str, url: &str) {
        let mut urls = self.read(project);
        urls.insert(owner.to_owned(), Value::from(url));
        self.write(project, urls);
    }

    pub fn clear(&self, project: &Path, owner: &str) {
        let mut urls = self.read(project);
        if urls.shift_remove(owner).is_some() {
            self.write(project, urls);
        }
    }

    /// Forget every owner that is not in `active`.
    pub fn prune<State: BuildHasher>(&self, project: &Path, active: &HashSet<String, State>) {
        let mut urls = self.read(project);
        let before = urls.len();
        urls.retain(|owner, _| active.contains(owner));
        if urls.len() != before {
            self.write(project, urls);
        }
    }
}

/// One stored or sent layout. A ratio is the terminal's share of the split, so one outside 0 to 1 goes.
#[must_use]
pub fn to_command_terminal_browser_state(value: &Value) -> Option<CommandTerminalBrowserState> {
    let ratio = value
        .get("ratio")
        .and_then(Value::as_f64)
        .filter(|ratio| *ratio > 0.0 && *ratio < 1.0);
    Some(CommandTerminalBrowserState {
        open: value.get("open")?.as_bool()?,
        ratio: ratio.map(Number::new),
    })
}

/// Whether each Command Terminal's pane is open, and its split.
#[derive(Clone)]
pub struct CommandTerminalBrowserStore {
    files: Arc<dyn StateFiles>,
}

impl CommandTerminalBrowserStore {
    #[must_use]
    pub fn new(files: Arc<dyn StateFiles>) -> Self {
        Self { files }
    }

    fn file(project: &Path) -> PathBuf {
        project
            .join(".kangentic")
            .join("command-terminal-browser.json")
    }

    fn read(&self, project: &Path) -> Map<String, Value> {
        read_members(&*self.files, &Self::file(project))
            .into_iter()
            .filter_map(|(slot, value)| {
                let state = to_command_terminal_browser_state(&value)?;
                Some((slot, serde_json::to_value(state).ok()?))
            })
            .collect()
    }

    fn write(&self, project: &Path, slots: Map<String, Value>) {
        self.files.write_json(
            &Self::file(project),
            &Value::Object(slots),
            "command_terminal_browser",
        );
    }

    #[must_use]
    pub fn get(&self, project: &Path, slot: &str) -> Option<CommandTerminalBrowserState> {
        to_command_terminal_browser_state(self.read(project).get(slot)?)
    }

    pub fn set(&self, project: &Path, slot: &str, state: &CommandTerminalBrowserState) {
        let mut slots = self.read(project);
        let Ok(state) = serde_json::to_value(state) else {
            return;
        };
        slots.insert(slot.to_owned(), state);
        self.write(project, slots);
    }

    pub fn clear(&self, project: &Path, slot: &str) {
        let mut slots = self.read(project);
        if slots.shift_remove(slot).is_some() {
            self.write(project, slots);
        }
    }
}
