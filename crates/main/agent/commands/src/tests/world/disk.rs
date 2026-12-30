//! A disk in memory that behaves as the recorder's. A backslash in a path counts as a slash.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_artifacts::files::local::PatientDisk;
use kangentic_db_repositories::AttachmentFiles;
use kangentic_remote_hosts::disk::{Disk as HostDisk, DiskFile, WritableFile};
use serde_json::{Value, json};

/// A longer file is told by its size.
const MAX_SHOWN_BYTES: usize = 6000;

/// The files with their bytes, and the folders that were made.
#[derive(Default)]
struct Entries {
    files: BTreeMap<String, Vec<u8>>,
    folders: BTreeSet<String>,
    /// The end of the names that find the disk full.
    no_write: Option<String>,
    /// A folder that refuses to be listed.
    no_list: Option<String>,
}

impl Entries {
    fn has_entries(&self, folder: &str) -> bool {
        let start = format!("{folder}/");
        let mut paths = self.files.keys().chain(&self.folders);
        paths.any(|path| path.starts_with(&start))
    }

    fn kind(&self, path: &str) -> io::Result<EntryKind> {
        if self.files.contains_key(path) {
            Ok(EntryKind::File)
        } else if self.folders.contains(path) || self.has_entries(path) {
            Ok(EntryKind::Directory)
        } else {
            Err(missing())
        }
    }
}

/// A clone is the same disk.
#[derive(Clone, Default)]
pub(super) struct Disk(Arc<Mutex<Entries>>);

fn key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_owned()
}

fn is_within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The original moves a member of an artifact's record when it next reads the file, so the order shows nothing.
fn all_in_name_order(value: &Value) -> Value {
    match value {
        Value::Object(members) => {
            let members = members
                .iter()
                .map(|(name, member)| (name, all_in_name_order(member)));
            json!(members.collect::<BTreeMap<_, _>>())
        }
        Value::Array(list) => list.iter().map(all_in_name_order).collect(),
        value => value.clone(),
    }
}

fn missing() -> io::Error {
    io::ErrorKind::NotFound.into()
}

impl Disk {
    /// A long file is a text that repeats, with an end.
    pub(super) fn new(
        files: BTreeMap<String, Value>,
        no_write: Option<String>,
        no_list: Option<String>,
    ) -> Self {
        let text = |file: Value| match file {
            Value::String(text) => text,
            long => {
                let times = usize::try_from(long["times"].as_u64().unwrap()).unwrap();
                long["text"].as_str().unwrap().repeat(times) + long["end"].as_str().unwrap()
            }
        };
        let files = files
            .into_iter()
            .map(|(path, file)| (path, text(file).into_bytes()));
        Self(Arc::new(Mutex::new(Entries {
            files: files.collect(),
            folders: BTreeSet::new(),
            no_write,
            no_list,
        })))
    }

    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.0.lock().unwrap()
    }

    /// Writes the files a list of commands names. One of null goes, and so does all in a folder of null.
    pub(super) fn change(&self, files: &Value) {
        let mut entries = self.entries();
        for (path, text) in files.as_object().unwrap() {
            if let Some(text) = text.as_str() {
                entries.files.insert(path.clone(), text.as_bytes().to_vec());
            } else {
                entries.files.retain(|entry, _| !is_within(entry, path));
                entries.folders.retain(|entry| !is_within(entry, path));
            }
        }
    }

    pub(super) fn contents(&self) -> Value {
        let entries = self.entries();
        let files = entries.files.iter().map(|(path, bytes)| {
            if bytes.len() > MAX_SHOWN_BYTES {
                json!([path, bytes.len()])
            } else if path.ends_with("/artifact.json") && bytes.starts_with(b"{") {
                json!([
                    path,
                    all_in_name_order(&serde_json::from_slice(bytes).unwrap())
                ])
            } else {
                json!([path, STANDARD.encode(bytes)])
            }
        });
        let files: Vec<Value> = files.collect();
        let folders: Vec<_> = entries
            .folders
            .iter()
            .filter(|folder| folder.starts_with('/'))
            .collect();
        json!([files, folders])
    }

    pub(super) fn is_folder(&self, path: &str) -> bool {
        matches!(self.entries().kind(&key(path)), Ok(EntryKind::Directory))
    }

    fn bytes(&self, path: &str) -> io::Result<Vec<u8>> {
        let (entries, path) = (self.entries(), key(path));
        if let Some(bytes) = entries.files.get(&path) {
            return Ok(bytes.clone());
        }
        entries.kind(&path)?;
        Err(io::ErrorKind::IsADirectory.into())
    }

    fn put(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let (mut entries, path) = (self.entries(), key(path));
        // A file is written under a name beside its own first: `page.html.0000000a.tmp`.
        let name = path
            .strip_suffix(".tmp")
            .and_then(|path| path.rsplit_once('.'))
            .map_or(path.as_str(), |(name, _)| name);
        if entries
            .no_write
            .as_ref()
            .is_some_and(|end| name.ends_with(end))
        {
            return Err(io::ErrorKind::StorageFull.into());
        }
        entries.files.insert(path, bytes.to_vec());
        Ok(())
    }

    fn unlink(&self, path: &str) -> io::Result<()> {
        let removed = self.entries().files.remove(&key(path));
        removed.map(|_| ()).ok_or_else(missing)
    }
}

impl AttachmentFiles for Disk {
    fn create_folder(&self, path: &str) -> io::Result<()> {
        self.entries().folders.insert(key(path));
        Ok(())
    }

    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.put(path, bytes)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        // What Windows says of a folder.
        let refused = |error: io::Error| match error.kind() {
            io::ErrorKind::IsADirectory => io::ErrorKind::PermissionDenied.into(),
            _ => error,
        };
        self.bytes(path).map_err(refused)
    }

    fn size(&self, path: &str) -> io::Result<u64> {
        Ok(self.link_stat(path)?.size)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.unlink(path)
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        let (mut entries, path) = (self.entries(), key(path));
        if entries.has_entries(&path) {
            return Err(io::ErrorKind::DirectoryNotEmpty.into());
        }
        if entries.folders.remove(&path) {
            Ok(())
        } else {
            Err(missing())
        }
    }

    fn windows_paths(&self) -> bool {
        true
    }
}

impl Files for Disk {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        self.link_stat(path)
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        let (entries, path) = (self.entries(), key(path));
        Ok(FileStat {
            kind: entries.kind(&path)?,
            size: entries
                .files
                .get(&path)
                .map_or(0, |bytes| bytes.len() as u64),
            // The time the recorder gives every file.
            modified_ns: 1_767_225_600_000_000_000,
            inode: 0,
            owner: None,
            mode: None,
        })
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.link_stat(path).map(|_| path.to_owned())
    }

    fn identity(&self, _: &str) -> io::Result<FileIdentity> {
        panic!("not asked")
    }

    fn is_executable(&self, _: &str) -> bool {
        panic!("not asked")
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.bytes(path)
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        let mut bytes = self.bytes(path)?;
        bytes.truncate(length);
        Ok(bytes)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        let (entries, directory) = (self.entries(), key(directory));
        if entries.no_list.as_deref() == Some(directory.as_str()) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if entries.kind(&directory)? != EntryKind::Directory {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let start = format!("{directory}/");
        let paths = entries.files.keys().chain(&entries.folders);
        let names: BTreeSet<&str> = paths
            .filter_map(|path| path.strip_prefix(&start)?.split('/').next())
            .collect();
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.put(path, contents)
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        self.put(to, &self.bytes(from)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let (mut entries, from, to) = (self.entries(), key(from), key(to));
        entries.kind(&from)?;
        let moved = |path: String| match is_within(&path, &from) {
            true => format!("{to}{}", &path[from.len()..]),
            false => path,
        };
        let files = std::mem::take(&mut entries.files).into_iter();
        entries.files = files.map(|(path, bytes)| (moved(path), bytes)).collect();
        let folders = std::mem::take(&mut entries.folders).into_iter();
        entries.folders = folders.map(moved).collect();
        Ok(())
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.unlink(path)
    }

    fn remove_directory(&self, _: &str) -> io::Result<()> {
        panic!("not asked")
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let (mut entries, path) = (self.entries(), key(path));
        entries.files.retain(|entry, _| !is_within(entry, &path));
        entries.folders.retain(|entry| !is_within(entry, &path));
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        self.create_folder(path)
    }

    fn create_private_directory(&self, _: &str) -> io::Result<()> {
        panic!("not asked")
    }

    fn make_private(&self, _: &str) -> io::Result<()> {
        panic!("not asked")
    }

    fn create_temp_directory(&self, _: &str) -> io::Result<String> {
        panic!("not asked")
    }
}

impl HostDisk for Disk {
    fn write_with_mode(&self, _: &str, _: &[u8], _: u32) -> io::Result<()> {
        panic!("not asked")
    }

    fn append_with_mode(&self, _: &str, _: &[u8], _: u32) -> io::Result<()> {
        panic!("not asked")
    }

    fn create_private_directories(&self, _: &str) -> io::Result<()> {
        panic!("not asked")
    }

    fn open_to_read(&self, path: &str) -> io::Result<Box<dyn DiskFile>> {
        Ok(Box::new(OpenFile(self.bytes(path)?)))
    }

    fn open_to_write(&self, _: &str, _: bool) -> io::Result<Box<dyn WritableFile>> {
        panic!("not asked")
    }
}

/// The file as it was when it was opened.
struct OpenFile(Vec<u8>);

impl DiskFile for OpenFile {
    fn size(&mut self) -> io::Result<u64> {
        Ok(self.0.len() as u64)
    }

    fn read_at(&mut self, offset: u64, length: u64) -> io::Result<Vec<u8>> {
        let (start, length) = (
            usize::try_from(offset).unwrap(),
            usize::try_from(length).unwrap(),
        );
        Ok(self.0.iter().skip(start).take(length).copied().collect())
    }
}

#[async_trait]
impl PatientDisk for Disk {
    async fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        Files::rename(self, from, to)
    }

    async fn delete_tree(&self, path: &str) -> io::Result<()> {
        self.remove_tree(path)
    }
}
