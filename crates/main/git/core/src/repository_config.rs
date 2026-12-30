//! What a repository's own settings say about places outside it. Git reads them after `programs.rs` has let it start.
//!
//! This is no whole reader of the format. What it cannot read for sure it says so, and the guard then takes the strict way.

use std::fs;
use std::path::Path;

use kangentic_shared_domain::missing_file::is_not_found;

/// The settings that lead out of a repository.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RepositoryConfig {
    /// `core.worktree`: the folder whose files it has, in place of its own.
    pub work_trees: Vec<String>,
    /// The remotes that are folders of this computer.
    pub local_remotes: Vec<String>,
    /// More remotes may be somewhere else, or an address may mean another one.
    pub hides_remotes: bool,
    /// Another file may say where its files are.
    pub hides_work_tree: bool,
}

impl RepositoryConfig {
    /// What a file says. One that is not there says nothing.
    pub fn read(file: &Path) -> Self {
        match fs::read(file) {
            Ok(bytes) => Self::of(&String::from_utf8_lossy(&bytes)),
            Err(error) if is_not_found(&error) => Self::default(),
            Err(_) => Self {
                hides_remotes: true,
                hides_work_tree: true,
                ..Self::default()
            },
        }
    }

    fn of(text: &str) -> Self {
        let mut config = Self::default();
        let mut section = String::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let mut line = line.trim();
            if line.starts_with(['#', ';']) {
                continue;
            }
            // Whatever the setting is, it takes the next line for its own, and that line only looks like one of these.
            let goes_on = line
                .chars()
                .rev()
                .take_while(|&letter| letter == '\\')
                .count()
                % 2
                == 1;
            config.hides_work_tree |= goes_on;
            config.hides_remotes |= goes_on;
            // A setting can stand on the line of its section.
            if let Some((head, rest)) = line.strip_prefix('[').and_then(|line| line.split_once(']'))
            {
                let name = head.split([' ', '\t', '.', '"']).next().unwrap_or_default();
                section = name.to_ascii_lowercase();
                let includes = matches!(section.as_str(), "include" | "includeif");
                config.hides_work_tree |= includes;
                config.hides_remotes |= includes || section == "url";
                line = rest.trim();
            }
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            // The name of a section can hold a `]`, and then a part of it is still before the setting.
            let name = name
                .trim()
                .rsplit([' ', '\t', ']'])
                .next()
                .unwrap_or_default();
            config.add(&section, &name.to_ascii_lowercase(), value.trim());
        }
        config
    }

    fn add(&mut self, section: &str, name: &str, value: &str) {
        let is_work_tree = section == "core" && name == "worktree";
        let is_address = matches!(name, "url" | "pushurl");
        // A branch can name a folder in place of a remote, and `.` is the repository itself.
        let is_source = matches!(name, "remote" | "pushremote" | "pushdefault");
        if !is_work_tree && !is_address && !is_source {
            return;
        }
        let Some(value) = plain_value(value) else {
            self.hides_work_tree |= is_work_tree;
            self.hides_remotes = true;
            return;
        };
        if is_work_tree {
            self.work_trees.push(value);
        } else if (is_address || value == "." || value.contains(['/', '\\']))
            && let Some(folder) = local_folder(&value)
        {
            self.local_remotes.push(folder);
        }
    }
}

/// The value without its quotes, its escapes and what is said about it. `None` when it goes on in the next line or has a
/// letter that no path here has.
fn plain_value(value: &str) -> Option<String> {
    let (mut plain, mut is_quoted) = (String::new(), false);
    let mut letters = value.chars();
    while let Some(letter) = letters.next() {
        if letter == '\\' {
            plain.push(letters.next().filter(|next| matches!(next, '\\' | '"'))?);
        } else if letter == '"' {
            is_quoted = !is_quoted;
        } else if !is_quoted && matches!(letter, '#' | ';') {
            break;
        } else {
            plain.push(letter);
        }
    }
    Some(plain.trim_end().to_owned())
}

/// The folder that an address names. `None` for one on another computer.
pub fn local_folder(address: &str) -> Option<String> {
    if let Some(folder) = address_of_file(address) {
        let of_a_drive = folder.strip_prefix('/').filter(|rest| has_drive(rest));
        return Some(match of_a_drive {
            Some(folder) => folder.to_owned(),
            None if folder.starts_with('/') => folder.to_owned(),
            // The first part is a computer, as in a network share.
            None => format!("//{folder}"),
        });
    }
    if has_drive(address) {
        return Some(address.to_owned());
    }
    // `https://host/path`, `ext::command` and `user@host:path`. A colon after a slash is part of a name.
    let first_part = address.split(['/', '\\']).next().unwrap_or_default();
    (!first_part.contains(':')).then(|| address.to_owned())
}

/// What follows `file://`.
pub fn address_of_file(address: &str) -> Option<&str> {
    let (scheme, folder) = address.split_at_checked(7)?;
    scheme.eq_ignore_ascii_case("file://").then_some(folder)
}

/// `C:` is a computer named `C` elsewhere than on Windows.
fn has_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    cfg!(windows) && bytes.get(1) == Some(&b':') && bytes[0].is_ascii_alphabetic()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_remotes_that_are_folders() {
        let found = RepositoryConfig::of(
            "\u{feff}[core]\n\tbare = false\n[remote \"origin\"]\n\turl = \"/a b/one\" ; the first\n\tpushurl = ../two\n\
             [remote \"hub\"] url = https://example.com/a.git\n\turl = git@example.com:a/b.git\n\tURL=FILE:///three\n\
             # url = /none\n[remote \"a]b\"] url = /four\n\
             [branch \"main\"]\n\tremote = origin\n\tmerge = /none\n[branch \"b\"]\n\tremote = .\n\tpushRemote = ../five\n",
        );
        let expected = ["/a b/one", "../two", "/three", "/four", ".", "../five"];
        assert_eq!(found.local_remotes, expected);
        assert!(found.work_trees.is_empty());
        assert!(!found.hides_remotes && !found.hides_work_tree);
        assert_eq!(
            local_folder("file://host/share").as_deref(),
            Some("//host/share")
        );
        assert_eq!(local_folder("ext::calc"), None);
    }

    #[test]
    fn a_folder_of_windows_is_no_computer_there() {
        // Two of them are one letter, and the line ends there.
        let ends = RepositoryConfig::of("[core]\n\tworktree = C:\\\\work\\\\\n");
        assert_eq!(ends.work_trees, [r"C:\work\"]);
        assert!(!ends.hides_work_tree);
        let found = RepositoryConfig::of(
            "[remote \"origin\"]\n\turl = C:\\\\real\\\\one\n\turl = file:///C:/two\n",
        );
        if cfg!(windows) {
            assert_eq!(found.local_remotes, [r"C:\real\one", "C:/two"]);
        } else {
            assert_eq!(found.local_remotes, ["/C:/two"]);
        }
    }

    #[test]
    fn says_where_its_files_are_and_what_cannot_be_known() {
        let moved = RepositoryConfig::of("[Core]\n\tworkTree = /real\n");
        assert_eq!(moved.work_trees, ["/real"]);
        for (text, hides_work_tree) in [
            ("[include]\n\tpath = more\n", true),
            ("[includeIf \"gitdir:/a\"]\n\tpath = more\n", true),
            ("[core]\n\tworktree = /re\\\nal\n", true),
            (
                "[url \"/real\"]\n\tinsteadOf = https://example.com\n",
                false,
            ),
            ("[core]\n\tx = a\\\n[foo]\n\tworktree = /real\n", true),
            ("[remote \"origin\"]\n\turl = /re\\\nal\n", true),
            ("[remote \"origin\"]\n\turl = /re\\tal\n", false),
        ] {
            let config = RepositoryConfig::of(text);
            assert!(config.hides_remotes, "{text}");
            assert_eq!(config.hides_work_tree, hides_work_tree, "{text}");
        }
        assert_eq!(
            RepositoryConfig::read(Path::new("not there")),
            RepositoryConfig::default()
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_hides_all_it_may_say() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("config");
        // A byte that is no UTF-8 stands in a value nobody asks for.
        let text = b"[user]\n\tname = \xff\n[core]\n\tworktree = /real\n";
        fs::write(&file, text).unwrap();
        let read = RepositoryConfig::read(&file);
        assert_eq!(read.work_trees, ["/real"]);
        assert!(!read.hides_remotes && !read.hides_work_tree);
        // A folder is there and has nothing to read.
        let refused = RepositoryConfig::read(folder.path());
        assert!(refused.hides_remotes && refused.hides_work_tree);
        assert!(refused.work_trees.is_empty() && refused.local_remotes.is_empty());
    }
}
