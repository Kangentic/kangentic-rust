//! The commands and the skills an agent finds in `.claude` folders, for the list that opens at a `/`.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_i18n::compare_text;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentCommand, AgentCommandSource};

use super::filled;
use crate::app::OpenProject;

const MARK: &str = "---";

/// The message about commands.
#[derive(Clone)]
pub struct AgentCommandMessages {
    pub open: Rc<dyn OpenProject>,
    pub files: Arc<dyn Files>,
    pub platform: Platform,
    /// `app.getPath('home')`
    pub home: String,
}

/// What a file says of its command.
#[derive(Default)]
struct About {
    description: String,
    argument_hint: String,
}

/// `value.trim().replace(/^['"]|['"]$/g, '')`
fn unquoted(value: &str) -> String {
    let quotes = ['\'', '"'];
    let value = js::trim(value);
    let value = value.strip_prefix(quotes).unwrap_or(value);
    value.strip_suffix(quotes).unwrap_or(value).to_owned()
}

/// `parseFrontmatter`: it has to begin the file, and ends at the next `---`, wherever that is.
fn about(content: &str) -> About {
    let mut about = About::default();
    let block = content
        .strip_prefix(MARK)
        .and_then(|rest| Some(rest.split_once(MARK)?.0));
    for line in block.unwrap_or_default().split('\n') {
        let line = js::trim(line);
        if let Some(description) = line.strip_prefix("description:") {
            about.description = unquoted(description);
        } else if let Some(hint) = line.strip_prefix("argument-hint:") {
            about.argument_hint = unquoted(hint);
        }
    }
    about
}

/// The first line of text below the first heading.
///
/// The original takes any text there, so a skill whose settings end below a heading is described by `---`.
fn first_text_line(content: &str) -> String {
    let below = content
        .split('\n')
        .skip_while(|line| !line.starts_with('#'));
    let mut lines = below.filter(|line| !line.starts_with('#')).map(js::trim);
    lines
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// The commands that were found. The first of a name counts.
#[derive(Default)]
struct Found {
    names: HashSet<String>,
    commands: Vec<AgentCommand>,
}

impl Found {
    fn add(&mut self, name: String, about: About, source: AgentCommandSource) {
        self.names.insert(name.clone());
        self.commands.push(AgentCommand {
            display_name: format!("/{name}"),
            name,
            description: about.description,
            argument_hint: about.argument_hint,
            source,
        });
    }
}

impl AgentCommandMessages {
    /// `collectSearchRoots`: the folder, each one above it but the last, and the user's home.
    fn roots(&self, start: &str, kind: &str) -> Vec<String> {
        let root_of = |folder: &str| self.platform.join(&[folder, ".claude", kind]);
        let mut roots = Vec::new();
        let mut folder = self.platform.resolve(&[start]);
        loop {
            let above = self.platform.dirname(&folder);
            if above == folder {
                break;
            }
            roots.push(root_of(&folder));
            folder = above;
        }
        roots.push(root_of(&self.home));
        roots
    }

    /// What is in a folder. A link is neither a file nor a folder. Nothing for a folder that cannot be read.
    fn entries(&self, folder: &str) -> Vec<(String, String, EntryKind)> {
        let names = self.files.names_in(folder).unwrap_or_default().into_iter();
        let entries = names.filter_map(|name| {
            let path = self.platform.join(&[folder, &name]);
            let kind = self.files.link_stat(&path).ok()?.kind;
            Some((name, path, kind))
        });
        entries.collect()
    }

    /// `walkCommandsDirectory`. A folder's name comes before those of its commands.
    fn find_commands(&self, folder: &str, prefix: &str, found: &mut Found) {
        for (name, path, kind) in self.entries(folder) {
            if kind == EntryKind::Directory {
                self.find_commands(&path, &format!("{prefix}{name}:"), found);
                continue;
            }
            let Some(name) = name.strip_suffix(".md").filter(|_| kind == EntryKind::File) else {
                continue;
            };
            let name = format!("{prefix}{name}");
            if found.names.contains(&name) {
                continue;
            }
            // One that cannot be read is a command all the same.
            let content = self.files.read_text(&path).unwrap_or_default();
            found.add(name, about(&content), AgentCommandSource::Command);
        }
    }

    fn find_skills(&self, folder: &str, found: &mut Found) {
        for (name, path, kind) in self.entries(folder) {
            if kind != EntryKind::Directory || found.names.contains(&name) {
                continue;
            }
            let content = self
                .files
                .read_text(&self.platform.join(&[&path, "SKILL.md"]));
            if content
                .as_ref()
                .is_err_and(|error| self.is_out_of_reach(error))
            {
                continue;
            }
            let content = content.unwrap_or_default();
            let mut about = about(&content);
            if about.description.is_empty() {
                about.description = first_text_line(&content);
            }
            found.add(name, about, AgentCommandSource::Skill);
        }
    }

    /// `accessSync(path, R_OK)` fails. On Windows it only asks whether the file is there. Elsewhere it passes a
    /// folder, which cannot be read as a file.
    fn is_out_of_reach(&self, error: &io::Error) -> bool {
        match error.kind() {
            io::ErrorKind::NotFound => true,
            io::ErrorKind::IsADirectory => false,
            _ => !self.platform.is_windows(),
        }
    }

    /// `IPC.AGENT_LIST_COMMANDS`: what an agent finds that starts in the folder, and in the open project's without
    /// one. Nothing when no project is open.
    #[must_use]
    pub fn list(&self, cwd: Option<String>) -> Vec<AgentCommand> {
        let Some(project_path) = filled(self.open.path()) else {
            return Vec::new();
        };
        let start = filled(cwd).unwrap_or(project_path);
        let mut found = Found::default();
        for root in self.roots(&start, "commands") {
            self.find_commands(&root, "", &mut found);
        }
        for root in self.roots(&start, "skills") {
            self.find_skills(&root, &mut found);
        }
        let mut commands = found.commands;
        commands.sort_by(|left, right| compare_text(&left.name, &right.name));
        commands
    }
}

impl fmt::Debug for AgentCommandMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentCommandMessages")
            .finish_non_exhaustive()
    }
}
