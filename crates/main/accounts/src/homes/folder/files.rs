//! The entries of an account folder that are files made from the home's.

use std::io;

use kangentic_agent_common::files::{EntryKind, is_not_found};
use kangentic_agent_launch::accounts::{
    AnyError, CopyFile, DeriveContext, DeriveJson, JsonRecord, ParseFile, TextFromHome,
};
use kangentic_shared_domain::js;
use serde_json::Value;
use uuid::Uuid;

use super::{
    AccountFolderProblemCode, FolderError, FolderHost, Refresh, UserOwnedShape, kind_if_present,
    reads_closed,
};
use crate::homes::home_record::{
    EntryRecord, account_own_parts, count_replaced, file_parts, hash_parts, whole_file_hash,
    whole_file_json_hash,
};
use crate::json;

/// The source a derived file is written under when its entry names none.
const STATE_WRITE_SOURCE: &str = "agent_account_state";

/// The JSON object of a file.
#[derive(Default)]
struct JsonFile {
    value: JsonRecord,
    /// The file is there, and its content cannot be used.
    unreadable: bool,
    /// It holds an object with something in it. An empty file may be one that is being written.
    answered: bool,
    missing: bool,
}

impl FolderHost {
    /// False when the file does not hold the text now.
    fn write_if_changed(&self, target: &str, content: &str) -> bool {
        if self
            .disk
            .read_text(target)
            .is_ok_and(|held| held == content)
        {
            return true;
        }
        let temporary = format!("{target}.tmp.{}.{}", std::process::id(), Uuid::new_v4());
        let written = self
            .ensure_parent(target)
            .and_then(|()| self.disk.write_private(&temporary, content.as_bytes()))
            .and_then(|()| self.disk.rename(&temporary, target));
        if written.is_err() {
            // It may not have been made.
            let _gone = self.disk.remove_file(&temporary);
        }
        written.is_ok()
    }

    fn read_json(&self, path: &str, parse: Option<&ParseFile>) -> JsonFile {
        let text = match self.disk.read_text(path) {
            Ok(text) => text,
            Err(error) => {
                let missing = is_not_found(&error);
                return JsonFile {
                    unreadable: !missing,
                    missing,
                    ..JsonFile::default()
                };
            }
        };
        if js::trim(&text).is_empty() {
            return JsonFile::default();
        }
        let parsed = parse.map_or_else(|| json::parse(&text), |parse| parse(&text));
        match parsed {
            Some(value) => JsonFile {
                answered: !value.is_empty(),
                value,
                ..JsonFile::default()
            },
            None => JsonFile {
                unreadable: true,
                ..JsonFile::default()
            },
        }
    }
}

/// The record to judge parts by. One made when the file was still judged whole counts only while the home's has not
/// changed since.
fn recorded_for_parts(
    recorded: Option<EntryRecord>,
    home: &JsonRecord,
    home_parts: &JsonRecord,
) -> Option<EntryRecord> {
    match recorded.as_ref().and_then(whole_file_hash) {
        None => recorded,
        Some(hash) => (hash == whole_file_json_hash(home)).then(|| Some(hash_parts(home_parts))),
    }
}

impl Refresh<'_> {
    pub(super) fn copy_file(&mut self, name: &str, copy: &CopyFile) -> io::Result<()> {
        let host = self.host;
        let (source, target) = (self.home_entry(name), self.account_entry(name));
        if !host.disk.exists(&source) {
            if copy.report_replaced && self.record.get(name).is_none() {
                self.record.set(name, None);
            }
            return Ok(());
        }
        if kind_if_present(&*host.disk, &target)? == Some(EntryKind::Link) {
            self.user_owned(
                name,
                format!("{target} is a link"),
                UserOwnedShape::Link,
                None,
            );
            self.report.conversation_link_failed |= copy.required;
            return Ok(());
        }
        let content = match host.disk.read_text(&source) {
            Ok(content) => content,
            Err(error) => {
                self.copy_failed(name, copy, format!("Could not read {source}: {error}"));
                return Ok(());
            }
        };
        let next = match &copy.transform {
            Some(transform) => transform(&content),
            None => content,
        };
        let next_parts = copy.report_replaced.then(|| file_parts(&next));
        let replaced = next_parts.as_ref().map_or(0, |next_parts| {
            let is_file = host
                .disk
                .link_stat(&target)
                .is_ok_and(|stat| stat.kind == EntryKind::File);
            let held = if is_file {
                host.disk.read_text(&target).ok()
            } else {
                None
            };
            held.filter(|held| *held != next).map_or(0, |held| {
                count_replaced(self.record.get(name), &file_parts(&held), next_parts)
            })
        });
        if !host.write_if_changed(&target, &next) {
            self.copy_failed(name, copy, format!("Could not copy {source}"));
            return Ok(());
        }
        let Some(next_parts) = next_parts else {
            return Ok(());
        };
        if replaced > 0 {
            let detail =
                format!("A change made in {target} was replaced by the default home's copy");
            self.problem(name, AccountFolderProblemCode::ChangeReplaced, detail);
        }
        self.record.set(name, Some(hash_parts(&next_parts)));
        Ok(())
    }

    /// Only a copy the account cannot do without is reported.
    fn copy_failed(&mut self, name: &str, copy: &CopyFile, detail: String) {
        if copy.required {
            self.problem(name, AccountFolderProblemCode::LinkFailed, detail);
            self.report.conversation_link_failed = true;
        }
    }

    pub(super) fn write_text(&mut self, name: &str, text: &TextFromHome) {
        let host = self.host;
        let Some(content) = text(&self.input.default_home) else {
            return;
        };
        if !host.disk.exists(&self.home_entry(name)) {
            return;
        }
        let target = self.account_entry(name);
        let content_parts = file_parts(&content);
        match self.make_room(name, &target, &content, &content_parts) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                let detail = format!("Could not keep {target} aside: {error}");
                self.problem(name, AccountFolderProblemCode::LinkFailed, detail);
                return;
            }
        }
        if host.write_if_changed(&target, &content) {
            self.record.set(name, Some(hash_parts(&content_parts)));
        }
    }

    /// Moves a text the account has of its own aside. False when no file may be written there.
    fn make_room(
        &mut self,
        name: &str,
        target: &str,
        content: &str,
        content_parts: &JsonRecord,
    ) -> io::Result<bool> {
        let host = self.host;
        match kind_if_present(&*host.disk, target)? {
            None => return Ok(true),
            Some(EntryKind::File) => {}
            Some(_) => {
                let detail = format!("{target} is a link or a folder");
                self.user_owned(name, detail, UserOwnedShape::NotAFile, None);
                return Ok(false);
            }
        }
        let held = host.disk.read_text(target)?;
        // Without a record, any text of the account's is one a person may have written.
        let recorded = self.record.get(name).cloned().flatten();
        if held != content && count_replaced(Some(&recorded), &file_parts(&held), content_parts) > 0
        {
            let aside = host.set_aside(target)?;
            let detail = format!("The account's own {name} was kept at {aside}");
            self.problem(name, AccountFolderProblemCode::KeptAside, detail);
        }
        Ok(true)
    }

    pub(super) async fn derive_json(
        &mut self,
        name: &str,
        entry: &DeriveJson,
    ) -> Result<(), FolderError> {
        let source = match &entry.source_path {
            Some(source_path) => source_path(&self.input.default_home),
            None => self.home_entry(name),
        };
        let target = match &entry.target_path {
            Some(target_path) => target_path(&self.input.account_folder),
            None => self.account_entry(name),
        };
        let host = self.host;
        let open_reads = &*host.open_reads;
        let write = async {
            reads_closed(open_reads, &target).await;
            self.write_derived(name, entry, &source, &target)?;
            Ok::<(), AnyError>(())
        };
        match &entry.lock {
            Some(lock) => lock(&target, Box::pin(write)).await,
            None => write.await,
        }
        .map_err(FolderError::Entry)
    }

    fn write_derived(
        &mut self,
        name: &str,
        entry: &DeriveJson,
        source: &str,
        target: &str,
    ) -> io::Result<()> {
        let host = self.host;
        let home = host.read_json(source, entry.parse.as_ref());
        if home.unreadable && entry.required {
            self.report.conversation_link_failed = true;
            let detail = format!("Could not read {source}");
            self.problem(name, AccountFolderProblemCode::LinkFailed, detail);
            return Ok(());
        }
        let user_parts = entry.user_parts.as_ref();
        let keeps_account_parts = entry.keep_account_parts && user_parts.is_some();
        if keeps_account_parts && host.is_link(target)? {
            self.user_owned(
                name,
                format!("{target} is a link"),
                UserOwnedShape::Link,
                None,
            );
            return Ok(());
        }
        if keeps_account_parts && !home.answered {
            if home.missing && self.record.get(name).is_none() {
                self.record.set(name, None);
            }
            return Ok(());
        }
        let account = host.read_json(target, entry.parse.as_ref());
        let current = account.value;
        let parts_of = |answered: bool, value: &JsonRecord| {
            user_parts
                .filter(|_| answered)
                .map(|user_parts| user_parts(value))
        };
        let home_parts = parts_of(home.answered, &home.value);
        let current_parts = parts_of(account.answered, &current);
        let stored = user_parts.and_then(|_| self.record.get(name).cloned());
        let recorded = match &home_parts {
            Some(home_parts) if keeps_account_parts => {
                recorded_for_parts(stored, &home.value, home_parts)
            }
            _ => stored,
        };
        let mut context = DeriveContext::default();
        if let (Some(recorded), Some(home_parts)) = (&recorded, &home_parts) {
            let had = recorded.iter().flat_map(|hashes| hashes.keys());
            context.removed_from_home = had
                .filter(|part| !home_parts.contains_key(*part))
                .cloned()
                .collect();
            if let Some(current_parts) = current_parts.as_ref().filter(|_| keeps_account_parts) {
                context.account_own_parts = account_own_parts(recorded, current_parts, home_parts);
            }
        }
        let next = (entry.derive)(&home.value, &current, &mut context);
        let (next, current) = (Value::Object(next), Value::Object(current));
        let mut replaced = 0;
        if js::stringify(&next) != js::stringify(&current) {
            if let (Some(user_parts), Some(mut account_parts), Value::Object(next)) =
                (user_parts, current_parts, &next)
            {
                account_parts.retain(|part, _| !context.discarded_parts.contains(part));
                replaced = count_replaced(recorded.as_ref(), &account_parts, &user_parts(next));
            }
            host.ensure_parent(target)?;
            let write_source = entry.write_source.as_deref().unwrap_or(STATE_WRITE_SOURCE);
            if !host.writer.write_private_json(target, &next, write_source) {
                return Ok(());
            }
        }
        if replaced > 0 {
            let detail =
                format!("{replaced} parts changed in {target} were replaced by the default home's");
            self.problem(name, AccountFolderProblemCode::ChangeReplaced, detail);
        }
        if let Some(home_parts) = home_parts {
            self.record.set(name, Some(hash_parts(&home_parts)));
        }
        Ok(())
    }
}
