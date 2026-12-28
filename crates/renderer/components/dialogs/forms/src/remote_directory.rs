//! A folder on a server, as it is typed.

use kangentic_shared_domain::js;
use kangentic_shared_types::SshDirectoryEntry;

pub const HOME_DIRECTORY: &str = "~/";

/// How many folders the list under the field shows.
pub const MAX_SUGGESTIONS: usize = 8;

/// A typed path, cut behind its last slash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedDirectory {
    /// The folder to list, with its slash.
    pub parent: String,
    /// The start of a name in it.
    pub tail: String,
}

#[must_use]
pub fn split_typed_directory(text: &str) -> TypedDirectory {
    let typed = js::trim(text);
    let (parent, tail) = match typed.rfind('/') {
        _ if typed == "~" => (HOME_DIRECTORY, ""),
        Some(slash) => typed.split_at(slash + 1),
        None => (HOME_DIRECTORY, typed),
    };
    TypedDirectory {
        parent: parent.to_owned(),
        tail: tail.to_owned(),
    }
}

#[must_use]
pub fn matching_folders<'a>(
    entries: &'a [SshDirectoryEntry],
    tail: &str,
) -> Vec<&'a SshDirectoryEntry> {
    let wanted = tail.to_lowercase();
    let matches = |entry: &&SshDirectoryEntry| entry.name.to_lowercase().starts_with(&wanted);
    entries.iter().filter(matches).collect()
}

#[must_use]
pub fn choose_folder(parent: &str, entry: &SshDirectoryEntry) -> String {
    format!("{parent}{}/", entry.name)
}

/// One folder on the way from the home folder to the one that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    pub label: String,
    pub path: String,
}

#[must_use]
pub fn breadcrumb_of(directory: &str, home: &str) -> Vec<Crumb> {
    let root = home.trim_end_matches('/');
    let mut crumbs = vec![Crumb {
        label: "~".to_owned(),
        path: root.to_owned(),
    }];
    let below = directory
        .strip_prefix(root)
        .and_then(|below| below.strip_prefix('/'));
    let mut walked = root.to_owned();
    for segment in below.into_iter().flat_map(|below| below.split('/')) {
        if segment.is_empty() {
            continue;
        }
        walked = format!("{walked}/{segment}");
        crumbs.push(Crumb {
            label: segment.to_owned(),
            path: walked.clone(),
        });
    }
    crumbs
}
