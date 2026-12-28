//! The entries of an account folder that are links into the home, or folders of the account's own.

use std::collections::HashSet;
use std::io;

use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::path_containment::{comparable, is_lexically_inside};
use kangentic_agent_launch::accounts::HardlinkHolds;

use super::{
    AccountFolderProblemCode, FolderHost, LinkTargetClass, Refresh, UserOwnedShape, entry_path,
    kind_if_present, real_or_resolved, without_long_path_prefix,
};

/// A link that does not lead where the entry should.
struct ForeignLink {
    leads_to: LinkTargetClass,
    /// The app made it, for another home or another account. So it may be replaced.
    is_ours: bool,
}

impl FolderHost {
    fn comparable(&self, path: &str) -> String {
        comparable(path, self.platform)
    }

    fn real_or_resolved(&self, path: &str) -> String {
        real_or_resolved(&*self.disk, self.platform, path)
    }

    /// The whole path a link names, whether or not anything is there.
    fn named_target(&self, link: &str) -> Option<String> {
        let target = without_long_path_prefix(&self.disk.read_link(link).ok()?);
        Some(
            self.platform
                .resolve(&[&self.platform.dirname(link), &target]),
        )
    }

    pub(super) fn is_link(&self, path: &str) -> io::Result<bool> {
        Ok(kind_if_present(&*self.disk, path)? == Some(EntryKind::Link))
    }

    /// Removes a link, never what it leads to.
    fn remove_link(&self, link: &str) -> io::Result<()> {
        // Windows removes a junction as a folder, and an empty one at that.
        self.disk
            .remove_file(link)
            .or_else(|error| self.disk.remove_directory(link).map_err(|_| error))
    }

    /// Whether the link leads to the entry of the home, which may be gone.
    fn links_to(&self, link: &str, home_entry: &str) -> bool {
        let real_entry = self.comparable(&self.real_or_resolved(home_entry));
        if let Ok(real) = self.disk.real_path(link) {
            return self.comparable(&real) == real_entry;
        }
        self.named_target(link).is_some_and(|named| {
            let named = self.comparable(&named);
            named == self.comparable(home_entry) || named == real_entry
        })
    }

    /// Moves each entry of a folder into another. Answers how many stay, because the other has one of that name or
    /// the move fails.
    fn merge_tree(&self, from: &str, to: &str) -> io::Result<usize> {
        let mut kept = 0;
        for name in self.disk.names_in(from)? {
            let source = self.platform.join(&[from, &name]);
            let destination = self.platform.join(&[to, &name]);
            let there = kind_if_present(&*self.disk, &destination)?;
            let Some(moved) = kind_if_present(&*self.disk, &source)? else {
                continue;
            };
            let directory = EntryKind::Directory;
            kept += match there {
                None => usize::from(self.disk.rename(&source, &destination).is_err()),
                Some(there) if moved == directory && there == directory => {
                    self.merge_tree(&source, &destination).unwrap_or(1)
                }
                Some(_) => 1,
            };
        }
        Ok(kept)
    }

    fn append_missing_lines(&self, from: &str, into: &str) -> io::Result<()> {
        let current = self.disk.read_text(into)?;
        let existing: HashSet<&str> = current.split('\n').collect();
        let added = self.disk.read_text(from)?;
        let lines: Vec<&str> = added
            .split('\n')
            .filter(|line| !line.is_empty() && !existing.contains(line))
            .collect();
        if lines.is_empty() {
            return Ok(());
        }
        let separator = if current.is_empty() || current.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        let text = format!("{separator}{}\n", lines.join("\n"));
        self.disk.append_private(into, text.as_bytes())
    }

    /// Makes the file of the account the same file as the home's. False when the two are on different disks.
    fn hard_link(&self, source: &str, target: &str) -> io::Result<bool> {
        self.ensure_parent(target)?;
        if kind_if_present(&*self.disk, source)?.is_none() {
            self.disk.append_private(source, b"")?;
        }
        let shared = self.disk.identity(source)?;
        let folder = self.disk.identity(&self.platform.dirname(target))?;
        if folder.device != shared.device {
            return Ok(false);
        }
        if kind_if_present(&*self.disk, target)?.is_some() {
            let own = self.disk.identity(target)?;
            if own.inode == shared.inode && own.device == shared.device {
                return Ok(true);
            }
            self.append_missing_lines(target, source)?;
            self.disk.remove_file(target)?;
        }
        self.disk.hard_link(source, target)?;
        Ok(true)
    }
}

impl Refresh<'_> {
    /// Whether `named` is the entry `link` stands for, in another account's folder.
    fn is_same_entry_of_another_account(
        &self,
        named: &str,
        link: &str,
        accounts_root: &str,
    ) -> bool {
        let platform = self.host.platform;
        let parts = |from: &str, to: &str| -> Vec<String> {
            let relative =
                platform.relative(&self.host.comparable(from), &self.host.comparable(to));
            relative
                .split(platform.separator())
                .map(str::to_owned)
                .collect()
        };
        let in_folder = parts(&self.input.account_folder, link);
        // The agent and the number of the account come first.
        let under_root = parts(accounts_root, named);
        under_root.len() == in_folder.len() + 2 && under_root[2..] == in_folder
    }

    fn judge(&self, link: &str, name: &str) -> ForeignLink {
        let platform = self.host.platform;
        let foreign = |leads_to, is_ours| ForeignLink { leads_to, is_ours };
        let Some(named) = self.host.named_target(link) else {
            return foreign(LinkTargetClass::Other, false);
        };
        let is_entry_of = |home: &str| {
            self.host.comparable(&named) == self.host.comparable(&entry_path(platform, home, name))
        };
        let given = |home: &Option<String>| home.clone().filter(|home| !home.is_empty());
        if let Some(home) = given(&self.input.known_homes.builtin_home)
            && is_lexically_inside(&named, &home, platform)
        {
            return foreign(LinkTargetClass::BuiltinHome, is_entry_of(&home));
        }
        if let Some(root) = given(&self.input.known_homes.accounts_root)
            && is_lexically_inside(&named, &root, platform)
        {
            let is_ours = self.is_same_entry_of_another_account(&named, link, &root);
            return foreign(LinkTargetClass::KangenticAccount, is_ours);
        }
        if self.record.linked_home().is_some_and(is_entry_of) {
            return foreign(LinkTargetClass::RecordedHome, true);
        }
        foreign(LinkTargetClass::Other, false)
    }

    /// Makes the entry a link to the folder of the home. What the account had there moves into that folder.
    pub(super) fn link_directory(
        &mut self,
        name: &str,
        holds_conversations: bool,
    ) -> io::Result<()> {
        let linked = self.make_link(name)?;
        if !linked && holds_conversations {
            self.report.conversation_link_failed = true;
        }
        Ok(())
    }

    /// False when the entry is no link to the home's folder now. The report says why.
    fn make_link(&mut self, name: &str) -> io::Result<bool> {
        let host = self.host;
        let (source, target) = (self.home_entry(name), self.account_entry(name));
        let failed = AccountFolderProblemCode::LinkFailed;
        if kind_if_present(&*host.disk, &source)?.is_none()
            && let Err(error) = host.disk.create_directories(&source)
        {
            self.problem(name, failed, format!("Could not create {source}: {error}"));
            return Ok(false);
        }
        match kind_if_present(&*host.disk, &target)? {
            None => {}
            Some(EntryKind::Link) => {
                if let Ok(resolved) = host.disk.real_path(&target) {
                    if host.comparable(&resolved)
                        == host.comparable(&host.real_or_resolved(&source))
                    {
                        return Ok(true);
                    }
                    let foreign = self.judge(&target, name);
                    if !foreign.is_ours {
                        let detail = format!("{target} links somewhere else");
                        let shape = UserOwnedShape::LinkElsewhere;
                        self.user_owned(name, detail, shape, Some(foreign.leads_to));
                        return Ok(false);
                    }
                    match host.is_link(&target) {
                        // Something else took its place meanwhile.
                        Ok(false) => return Ok(true),
                        Ok(true) => {}
                        Err(error) => return Ok(self.link_kept(name, &target, &error)),
                    }
                    if let Err(error) = host.remove_link(&target) {
                        return Ok(self.link_kept(name, &target, &error));
                    }
                } else {
                    // It leads nowhere.
                    host.disk
                        .remove_file(&target)
                        .or_else(|_| host.disk.remove_directory(&target))?;
                }
            }
            Some(EntryKind::Directory) => {
                if let Err(error) = self.clear_folder(name, &source, &target) {
                    let detail = format!("Could not clear {target} for its link: {error}");
                    self.problem(name, failed, detail);
                    return Ok(false);
                }
            }
            Some(EntryKind::File | EntryKind::Other) => {
                self.user_owned(
                    name,
                    format!("{target} is a file, not a folder"),
                    UserOwnedShape::File,
                    None,
                );
                return Ok(false);
            }
        }
        let made = host
            .ensure_parent(&target)
            .and_then(|()| host.disk.link_directory(&source, &target));
        if let Err(error) = made {
            self.problem(name, failed, format!("Could not link {target}: {error}"));
            return Ok(false);
        }
        Ok(true)
    }

    fn link_kept(&mut self, name: &str, link: &str, error: &io::Error) -> bool {
        let detail = format!("Could not remove the link {link}: {error}");
        self.problem(name, AccountFolderProblemCode::LinkFailed, detail);
        false
    }

    /// Moves what the account's folder holds into the home's, and the rest aside.
    fn clear_folder(&mut self, name: &str, source: &str, target: &str) -> io::Result<()> {
        let kept = self.host.merge_tree(target, source)?;
        if kept == 0 && self.host.disk.names_in(target)?.is_empty() {
            return self.host.disk.remove_directory(target);
        }
        let aside = self.host.set_aside(target)?;
        let detail = format!("{kept} entries already in {source} were kept at {aside}");
        self.problem(name, AccountFolderProblemCode::KeptAside, detail);
        Ok(())
    }

    /// Makes the entry a folder of the account's own, where an earlier version of the app made a link.
    pub(super) fn own_directory(&mut self, name: &str) -> io::Result<()> {
        let host = self.host;
        let (home_entry, target) = (self.home_entry(name), self.account_entry(name));
        match kind_if_present(&*host.disk, &target)? {
            None => {}
            Some(EntryKind::Directory) => return Ok(()),
            Some(EntryKind::Link) => {
                if !host.links_to(&target, &home_entry) {
                    let foreign = self.judge(&target, name);
                    if !foreign.is_ours {
                        let detail = format!("{target} links somewhere else");
                        let shape = UserOwnedShape::LinkElsewhere;
                        self.user_owned(name, detail, shape, Some(foreign.leads_to));
                        return Ok(());
                    }
                }
                match host.is_link(&target) {
                    Ok(false) => return Ok(()),
                    Ok(true) => {}
                    Err(error) => {
                        self.link_kept(name, &target, &error);
                        return Ok(());
                    }
                }
                if let Err(error) = host.remove_link(&target) {
                    self.link_kept(name, &target, &error);
                    return Ok(());
                }
            }
            Some(EntryKind::File | EntryKind::Other) => {
                self.user_owned(
                    name,
                    format!("{target} is a file, not a folder"),
                    UserOwnedShape::File,
                    None,
                );
                return Ok(());
            }
        }
        let made = host
            .ensure_parent(&target)
            .and_then(|()| host.disk.create_private_directory(&target));
        if let Err(error) = made {
            let detail = format!("Could not create {target}: {error}");
            self.problem(name, AccountFolderProblemCode::LinkFailed, detail);
        }
        Ok(())
    }

    /// Makes the entry the same file as the home's. What only the account's had goes to the end of that one.
    pub(super) fn link_file(&mut self, name: &str, holds: HardlinkHolds) {
        let (source, target) = (self.home_entry(name), self.account_entry(name));
        let detail = match self.host.hard_link(&source, &target) {
            Ok(true) => return,
            Ok(false) => "The account folder is on another drive".to_owned(),
            Err(error) => error.to_string(),
        };
        if holds == HardlinkHolds::PromptHistory {
            self.report.history_private = true;
        }
        self.problem(name, AccountFolderProblemCode::HistoryPrivate, detail);
    }
}
