//! The rows of the file list and what a click on one picks. Nothing here draws.

use std::cmp::Ordering;
use std::collections::HashSet;

use kangentic_i18n::compare_text;
use kangentic_shared_types::{
    AppConfigDiffFileSort, ChangesFileGroup, GitDiffFileEntry, GitDiffStatus,
};
use kangentic_ui_stores::Shared;
use serde::Serialize;

pub type FileEntry = Shared<GitDiffFileEntry>;

/// Files under one heading. Without a group there is no heading.
#[derive(Debug, Clone, PartialEq)]
pub struct FileSection {
    pub group: Option<ChangesFileGroup>,
    pub files: Vec<FileEntry>,
}

/// The files picked with Ctrl or Shift. They are all of one group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedFiles {
    pub group: ChangesFileGroup,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryNode {
    pub name: String,
    pub full_path: String,
    pub children: Vec<DirectoryNode>,
    pub files: Vec<FileEntry>,
}

/// The folders of these files. A folder that only holds one other folder is one row with it, the top one included.
#[must_use]
pub fn build_directory_tree(files: &[FileEntry]) -> DirectoryNode {
    let mut root = DirectoryNode::default();
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        let mut current = &mut root;
        for (index, name) in parts[..parts.len() - 1].iter().enumerate() {
            let place = current
                .children
                .iter()
                .position(|child| child.name == *name);
            let place = place.unwrap_or_else(|| {
                current.children.push(DirectoryNode {
                    name: (*name).to_owned(),
                    full_path: parts[..=index].join("/"),
                    ..DirectoryNode::default()
                });
                current.children.len() - 1
            });
            current = &mut current.children[place];
        }
        current.files.push(file.clone());
    }
    compact_tree(root)
}

fn compact_tree(mut node: DirectoryNode) -> DirectoryNode {
    node.children = node.children.into_iter().map(compact_tree).collect();
    while node.children.len() == 1 && node.files.is_empty() {
        let child = node.children.remove(0);
        node = DirectoryNode {
            name: if node.name.is_empty() {
                child.name
            } else {
                format!("{}/{}", node.name, child.name)
            },
            ..child
        };
    }
    node
}

const fn status_rank(status: GitDiffStatus) -> u8 {
    match status {
        GitDiffStatus::A => 0,
        GitDiffStatus::U => 1,
        GitDiffStatus::M => 2,
        GitDiffStatus::R => 3,
        GitDiffStatus::C => 4,
        GitDiffStatus::D => 5,
    }
}

/// What stands after the last slash.
#[must_use]
pub fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// In lowercase. A name that starts with its only dot has none.
fn file_extension(path: &str) -> String {
    match base_name(path).rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => extension.to_lowercase(),
        _ => String::new(),
    }
}

#[must_use]
pub fn compare_files(
    left: &GitDiffFileEntry,
    right: &GitDiffFileEntry,
    sort: AppConfigDiffFileSort,
) -> Ordering {
    let size = |file: &GitDiffFileEntry| file.insertions + file.deletions;
    let first = match sort {
        AppConfigDiffFileSort::Status => status_rank(left.status).cmp(&status_rank(right.status)),
        // The largest change first.
        AppConfigDiffFileSort::Size => size(right).get().total_cmp(&size(left).get()),
        AppConfigDiffFileSort::Ext => {
            compare_text(&file_extension(&left.path), &file_extension(&right.path))
        }
        AppConfigDiffFileSort::Name => Ordering::Equal,
    };
    first.then_with(|| compare_text(&left.path, &right.path))
}

/// Folders are always by name.
pub fn sort_directory_tree(node: &mut DirectoryNode, sort: AppConfigDiffFileSort) {
    node.files
        .sort_by(|left, right| compare_files(left, right, sort));
    node.children
        .sort_by(|left, right| compare_text(&left.name, &right.name));
    for child in &mut node.children {
        sort_directory_tree(child, sort);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlatDirectoryRow {
    pub key: String,
    pub name: String,
    pub full_path: String,
    pub expansion_key: String,
    pub depth: usize,
    pub has_children: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlatFileRow {
    pub key: String,
    pub file: FileEntry,
    pub depth: usize,
    pub group: Option<ChangesFileGroup>,
}

/// The heading of a group.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlatSectionRow {
    pub key: String,
    pub group: ChangesFileGroup,
    pub count: usize,
}

/// The heading of the files with one status, in the flat list sorted by status.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlatGroupRow {
    pub key: String,
    pub status: GitDiffStatus,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FlatRow {
    Directory(FlatDirectoryRow),
    File(FlatFileRow),
    Group(FlatGroupRow),
    Section(FlatSectionRow),
}

impl FlatRow {
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::Directory(row) => &row.key,
            Self::File(row) => &row.key,
            Self::Group(row) => &row.key,
            Self::Section(row) => &row.key,
        }
    }
}

/// A folder is open or shut by itself in each group.
fn expansion_key_of(group: Option<ChangesFileGroup>, full_path: &str) -> String {
    format!("{}:{full_path}", group.map_or("", |group| group.as_str()))
}

fn row_key(kind: &str, group: Option<ChangesFileGroup>, path: &str) -> String {
    match group {
        Some(group) => format!("{kind}:{}:{path}", group.as_str()),
        None => format!("{kind}:{path}"),
    }
}

fn file_row(file: &FileEntry, depth: usize, group: Option<ChangesFileGroup>) -> FlatRow {
    FlatRow::File(FlatFileRow {
        key: row_key("file", group, &file.path),
        file: file.clone(),
        depth,
        group,
    })
}

/// Adds the rows of the folders that are open. In each, its files stand before its folders.
pub fn flatten_tree(
    node: &DirectoryNode,
    depth: usize,
    expanded: &HashSet<String>,
    rows: &mut Vec<FlatRow>,
    group: Option<ChangesFileGroup>,
) {
    let has_row = !node.name.is_empty();
    if has_row {
        let expansion_key = expansion_key_of(group, &node.full_path);
        let is_open = expanded.contains(&expansion_key);
        rows.push(FlatRow::Directory(FlatDirectoryRow {
            key: row_key("dir", group, &node.full_path),
            name: node.name.clone(),
            full_path: node.full_path.clone(),
            expansion_key,
            depth,
            has_children: !node.children.is_empty() || !node.files.is_empty(),
        }));
        if !is_open {
            return;
        }
    }
    let child_depth = if has_row { depth + 1 } else { depth };
    rows.extend(
        node.files
            .iter()
            .map(|file| file_row(file, child_depth, group)),
    );
    for child in &node.children {
        flatten_tree(child, child_depth, expanded, rows, group);
    }
}

/// A section with its folders.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionTree {
    pub section: FileSection,
    pub tree: DirectoryNode,
}

#[must_use]
pub fn section_trees(sections: &[FileSection], sort: AppConfigDiffFileSort) -> Vec<SectionTree> {
    let with_tree = |section: &FileSection| {
        let mut tree = build_directory_tree(&section.files);
        sort_directory_tree(&mut tree, sort);
        SectionTree {
            section: section.clone(),
            tree,
        }
    };
    sections.iter().map(with_tree).collect()
}

/// What [`Expansion`] knows each folder by.
#[must_use]
pub fn all_directory_keys(trees: &[SectionTree]) -> HashSet<String> {
    fn collect(node: &DirectoryNode, group: Option<ChangesFileGroup>, keys: &mut HashSet<String>) {
        if !node.full_path.is_empty() {
            keys.insert(expansion_key_of(group, &node.full_path));
        }
        for child in &node.children {
            collect(child, group, keys);
        }
    }
    let mut keys = HashSet::new();
    for SectionTree { section, tree } in trees {
        collect(tree, section.group, &mut keys);
    }
    keys
}

/// Every row of the list, those out of sight too.
#[must_use]
pub fn flat_rows(
    trees: &[SectionTree],
    is_flat: bool,
    sort: AppConfigDiffFileSort,
    expanded: &HashSet<String>,
) -> Vec<FlatRow> {
    let mut rows = Vec::new();
    for SectionTree { section, tree } in trees {
        let FileSection { group, files } = section;
        if let Some(group) = *group {
            if files.is_empty() {
                continue;
            }
            rows.push(FlatRow::Section(FlatSectionRow {
                key: format!("section:{}", group.as_str()),
                group,
                count: files.len(),
            }));
        }
        if !is_flat {
            flatten_tree(tree, 0, expanded, &mut rows, *group);
            continue;
        }
        let mut sorted = files.clone();
        sorted.sort_by(|left, right| compare_files(left, right, sort));
        let has_headings = sort == AppConfigDiffFileSort::Status && group.is_none();
        let mut last_status = None;
        for file in &sorted {
            if has_headings && last_status != Some(file.status) {
                last_status = Some(file.status);
                rows.push(FlatRow::Group(FlatGroupRow {
                    key: format!("group:{}", file.status.as_str()),
                    status: file.status,
                    count: sorted
                        .iter()
                        .filter(|other| other.status == file.status)
                        .count(),
                }));
            }
            rows.push(file_row(file, 0, *group));
        }
    }
    rows
}

/// "Collapse all" and "Expand all". Each press has the next number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpansionCommand {
    pub expand: bool,
    pub nonce: u32,
}

/// Which folders are open.
pub struct Expansion {
    expanded: Shared<HashSet<String>>,
    merged: Shared<HashSet<String>>,
    applied_nonce: u32,
}

impl Expansion {
    /// All of them are. A command from before this list was drawn does not count.
    #[must_use]
    pub fn new(all: &Shared<HashSet<String>>, command: ExpansionCommand) -> Self {
        Self {
            expanded: all.clone(),
            merged: all.clone(),
            applied_nonce: command.nonce,
        }
    }

    /// Takes in what changed since the last drawing.
    ///
    /// Each new list of folders opens all it names. So a folder somebody shut is open again after a new read of the
    /// files, another order or a letter in the filter, although only new folders were meant. That is the original's.
    pub fn follow(&mut self, all: &Shared<HashSet<String>>, command: ExpansionCommand) {
        if self.merged != *all {
            self.merged = all.clone();
            if !all.is_subset(&self.expanded) {
                self.expanded
                    .change(|expanded| expanded.extend(all.iter().cloned()));
            }
        }
        if self.applied_nonce != command.nonce {
            self.applied_nonce = command.nonce;
            self.expanded = if command.expand {
                all.clone()
            } else {
                Shared::default()
            };
        }
    }

    pub fn toggle(&mut self, key: &str) {
        self.expanded.change(|expanded| {
            if !expanded.remove(key) {
                expanded.insert(key.to_owned());
            }
        });
    }

    #[must_use]
    pub const fn expanded(&self) -> &Shared<HashSet<String>> {
        &self.expanded
    }
}

/// The files with this text in their path, whatever its case.
#[must_use]
pub fn sections_of(
    files: &[FileEntry],
    staged: Option<&[FileEntry]>,
    query: &str,
) -> Vec<FileSection> {
    let query = query.to_lowercase();
    let filter = |files: &[FileEntry]| {
        let files = files.iter();
        files
            .filter(|file| query.is_empty() || file.path.to_lowercase().contains(&query))
            .cloned()
            .collect()
    };
    let section = |group, files| FileSection {
        group,
        files: filter(files),
    };
    match staged {
        None => vec![section(None, files)],
        Some(staged) => vec![
            section(Some(ChangesFileGroup::Staged), staged),
            section(Some(ChangesFileGroup::Changes), files),
        ],
    }
}

/// Each path once: a file can be staged and changed again.
#[must_use]
pub fn all_paths(files: &[FileEntry], staged: Option<&[FileEntry]>) -> Vec<String> {
    let seen: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
    let staged = staged.unwrap_or_default().iter();
    let only_staged = staged.filter(|file| !seen.contains(file.path.as_str()));
    let all = files.iter().chain(only_staged);
    all.map(|file| file.path.clone()).collect()
}

/// A press on the row of a file.
#[derive(Debug, Clone, PartialEq)]
pub struct RowPress {
    pub row: FlatFileRow,
    /// Ctrl or Cmd.
    pub toggle: bool,
    pub shift: bool,
}

/// The file from which a Shift click picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickAnchor {
    pub group: ChangesFileGroup,
    pub path: String,
}

/// What is picked and what shows, before a press.
pub struct Chosen<'list> {
    pub picked: Option<&'list PickedFiles>,
    pub file: Option<&'list str>,
    pub group: ChangesFileGroup,
}

/// What is picked after a press with Ctrl or Shift. It can be nothing: Ctrl also takes a file out.
///
/// `ordered` are all the files of the list, from the top.
#[must_use]
pub fn pick(
    press: &RowPress,
    group: ChangesFileGroup,
    chosen: &Chosen<'_>,
    anchor: &mut Option<PickAnchor>,
    ordered: &[FlatRow],
) -> Option<PickedFiles> {
    let path = &press.row.file.path;
    if press.toggle {
        let mut paths = match (chosen.picked, chosen.file.filter(|file| !file.is_empty())) {
            (Some(picked), _) if picked.group == group => picked.paths.clone(),
            (_, Some(file)) if chosen.group == group => vec![file.to_owned()],
            _ => Vec::new(),
        };
        if paths.contains(path) {
            paths.retain(|picked| picked != path);
        } else {
            paths.push(path.clone());
        }
        *anchor = Some(PickAnchor {
            group,
            path: path.clone(),
        });
        return (!paths.is_empty()).then_some(PickedFiles { group, paths });
    }
    let in_group: Vec<&str> = ordered
        .iter()
        .filter_map(|row| match row {
            FlatRow::File(row) if row.group == Some(group) => Some(row.file.path.as_str()),
            _ => None,
        })
        .collect();
    let place_of = |path: &str| in_group.iter().position(|other| *other == path);
    let anchor = match anchor {
        Some(anchor) if anchor.group == group => Some(anchor.path.as_str()),
        _ => chosen.file.filter(|_| chosen.group == group),
    };
    let target = place_of(path)?;
    let anchor = anchor.and_then(place_of).unwrap_or(target);
    let paths = &in_group[anchor.min(target)..=anchor.max(target)];
    Some(PickedFiles {
        group,
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    })
}

/// What "Stage" in the menu of a file is about: all that is picked when the file is one of them.
#[must_use]
pub fn stage_targets(
    path: &str,
    group: Option<ChangesFileGroup>,
    picked: Option<&PickedFiles>,
) -> Vec<String> {
    match picked {
        Some(picked)
            if Some(picked.group) == group && picked.paths.iter().any(|other| other == path) =>
        {
            picked.paths.clone()
        }
        _ => vec![path.to_owned()],
    }
}
