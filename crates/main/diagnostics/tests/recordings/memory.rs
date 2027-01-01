//! Files in memory, started from the ones a recording holds. A backslash in a path counts as a slash, as it
//! does in the recorder.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_diagnostics::logs::append_queue::AppendFiles;

#[derive(Default)]
struct Entries {
    files: BTreeMap<String, Vec<u8>>,
    directories: BTreeSet<String>,
}

impl Entries {
    fn kind(&self, path: &str) -> io::Result<EntryKind> {
        let below = format!("{path}/");
        if self.files.contains_key(path) {
            return Ok(EntryKind::File);
        }
        let mut all = self.files.keys().chain(&self.directories);
        match all.any(|entry| entry == path || entry.starts_with(&below)) {
            true => Ok(EntryKind::Directory),
            false => Err(io::ErrorKind::NotFound.into()),
        }
    }
}

/// Runs before a change, with its name and its path. It can wait, and it can fail the change.
type Hook = Box<dyn Fn(&str, &str) -> io::Result<()> + Send + Sync>;

#[derive(Default)]
pub struct MemoryFiles(Mutex<Entries>, Option<Hook>);

fn key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_owned()
}

impl MemoryFiles {
    pub fn new(files: &BTreeMap<String, String>) -> Self {
        let files = files
            .iter()
            .map(|(path, text)| (key(path), text.clone().into_bytes()));
        Self(
            Mutex::new(Entries {
                files: files.collect(),
                directories: BTreeSet::new(),
            }),
            None,
        )
    }

    pub fn with_hook(hook: impl Fn(&str, &str) -> io::Result<()> + Send + Sync + 'static) -> Self {
        Self(Mutex::default(), Some(Box::new(hook)))
    }

    /// Every file, path to text, for `Case::assert_files`.
    pub fn left(&self) -> BTreeMap<String, String> {
        let entries = self.0.lock().unwrap();
        let text = |(path, contents): (&String, &Vec<u8>)| {
            (path.clone(), String::from_utf8_lossy(contents).into_owned())
        };
        entries.files.iter().map(text).collect()
    }

    fn before(&self, change: &str, path: &str) -> io::Result<()> {
        self.1.as_ref().map_or(Ok(()), |hook| hook(change, path))
    }
    fn unused<T>() -> io::Result<T> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl AppendFiles for MemoryFiles {
    fn append(&self, path: &str, text: &str) -> io::Result<()> {
        self.before("append", path)?;
        let mut entries = self.0.lock().unwrap();
        entries
            .files
            .entry(key(path))
            .or_default()
            .extend_from_slice(text.as_bytes());
        Ok(())
    }
}

impl Files for MemoryFiles {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        let entries = self.0.lock().unwrap();
        Ok(FileStat {
            kind: entries.kind(&key(path))?,
            size: entries
                .files
                .get(&key(path))
                .map_or(0, |contents| contents.len() as u64),
            // The time the recorder gives every file.
            modified_ns: 1_767_225_600_000_000_000,
            inode: 0,
            owner: None,
            mode: None,
        })
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.stat(path)
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.0.lock().unwrap().kind(&key(path))?;
        Ok(path.to_owned())
    }

    fn identity(&self, _: &str) -> io::Result<FileIdentity> {
        Self::unused()
    }

    fn is_executable(&self, _: &str) -> bool {
        false
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let entries = self.0.lock().unwrap();
        match entries.kind(&key(path))? {
            EntryKind::File => Ok(entries.files[&key(path)].clone()),
            _ => Err(io::ErrorKind::IsADirectory.into()),
        }
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        let mut contents = self.read(path)?;
        contents.truncate(length);
        Ok(contents)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        let entries = self.0.lock().unwrap();
        entries.kind(&key(directory))?;
        let start = format!("{}/", key(directory));
        let paths = entries.files.keys().chain(&entries.directories);
        let names: BTreeSet<&str> = paths
            .filter_map(|path| path.strip_prefix(&start)?.split('/').next())
            .collect();
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.0
            .lock()
            .unwrap()
            .files
            .insert(key(path), contents.to_vec());
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        self.write(to, &self.read(from)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.before("rename", from)?;
        self.copy(from, to)?;
        self.remove_file(from)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let removed = self.0.lock().unwrap().files.remove(&key(path));
        removed
            .map(|_| ())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn remove_directory(&self, _: &str) -> io::Result<()> {
        Self::unused()
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let (path, below) = (key(path), format!("{}/", key(path)));
        let mut entries = self.0.lock().unwrap();
        entries
            .files
            .retain(|entry, _| *entry != path && !entry.starts_with(&below));
        entries
            .directories
            .retain(|entry| *entry != path && !entry.starts_with(&below));
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        self.before("mkdir", path)?;
        self.0.lock().unwrap().directories.insert(key(path));
        Ok(())
    }

    fn create_private_directory(&self, _: &str) -> io::Result<()> {
        Self::unused()
    }

    fn make_private(&self, _: &str) -> io::Result<()> {
        Self::unused()
    }

    fn create_temp_directory(&self, _: &str) -> io::Result<String> {
        Self::unused()
    }
}
