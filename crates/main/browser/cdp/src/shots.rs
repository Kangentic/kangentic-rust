//! The folder a screenshot goes to when it is too big to hand over.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};

use crate::capture::ImageFormat;
use crate::js;

const ROLLING_FILE_CAP: usize = 100;
const MAX_FILE_AGE: SignedDuration = SignedDuration::from_hours(24);

/// A file in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShotFile {
    pub name: OsString,
    pub modified: Timestamp,
}

/// The disk, as far as screenshots need it.
pub trait ShotFiles: Send + Sync {
    /// Makes the folder and every folder above it. Fine when it is there already.
    ///
    /// # Errors
    /// When it cannot be made.
    fn create_folder(&self, folder: &Path) -> io::Result<()>;

    /// The plain files directly inside, without any that cannot be read.
    ///
    /// # Errors
    /// When the folder cannot be read.
    fn files(&self, folder: &Path) -> io::Result<Vec<ShotFile>>;

    /// # Errors
    /// When the file cannot be written.
    fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()>;

    /// # Errors
    /// When the file cannot be removed.
    fn remove(&self, file: &Path) -> io::Result<()>;

    /// Removes a folder and all it holds.
    ///
    /// # Errors
    /// When it is not there or cannot be removed.
    fn remove_folder(&self, folder: &Path) -> io::Result<()>;

    /// Random bytes, which keep two files of one millisecond apart.
    fn random(&self) -> [u8; 3];
}

/// The real disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskShotFiles;

impl ShotFiles for DiskShotFiles {
    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)
    }

    fn files(&self, folder: &Path) -> io::Result<Vec<ShotFile>> {
        let readable = fs::read_dir(folder)?.filter_map(|entry| {
            let entry = entry.ok()?;
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            Some(ShotFile {
                name: entry.file_name(),
                modified: Timestamp::try_from(entry.metadata().ok()?.modified().ok()?).ok()?,
            })
        });
        let mut files: Vec<_> = readable.collect();
        // Node hands them over by name there. On Windows both take the order of the file system.
        if cfg!(unix) {
            files.sort_by(|left, right| left.name.cmp(&right.name));
        }
        Ok(files)
    }

    fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::write(file, bytes)
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        fs::remove_file(file)
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        fs::remove_dir_all(folder)
    }

    fn random(&self) -> [u8; 3] {
        // The first bytes of a version 4 id are all random.
        let [first, second, third, ..] = uuid::Uuid::new_v4().into_bytes();
        [first, second, third]
    }
}

/// A screenshot on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SavedShot {
    pub file_path: String,
    pub file_uri: String,
}

/// Where a project keeps its screenshots.
#[derive(Clone)]
pub struct ShotFolder {
    folder: PathBuf,
    files: Arc<dyn ShotFiles>,
}

impl ShotFolder {
    pub fn new(project_root: &Path, files: Arc<dyn ShotFiles>) -> Self {
        Self {
            folder: normalized(project_root)
                .join(".kangentic")
                .join("devtools-shots"),
            files,
        }
    }

    /// Writes one screenshot, after clearing out old ones. `None` when it cannot be written.
    pub(crate) fn save(
        &self,
        now: Timestamp,
        image: &[u8],
        format: ImageFormat,
    ) -> Option<SavedShot> {
        self.files.create_folder(&self.folder).ok()?;
        prune_shots(&*self.files, now, &self.folder, |_| true);
        let stamp = js::iso_text(now).replace([':', '.'], "-");
        let [first, second, third] = self.files.random();
        let extension = match format {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
        };
        let file = self.folder.join(format!(
            "{stamp}-{first:02x}{second:02x}{third:02x}.{extension}"
        ));
        self.files.write(&file, image).ok()?;
        let file_path = file.to_string_lossy().into_owned();
        Some(SavedShot {
            file_uri: file_url(&file_path),
            file_path,
        })
    }

    /// Clears the folder. The inspection bridge does this as it starts and as it ends, so nothing adds up
    /// from one run to the next.
    pub fn reset(&self) {
        // Nothing to clear is the usual case, and a leftover is pruned after a day.
        let _ = self.files.remove_folder(&self.folder);
    }
}

/// `root` as Node's `path.join` writes it, with this system's own separators and every `..` followed.
fn normalized(root: &Path) -> PathBuf {
    let mut folder = PathBuf::new();
    for part in root.components() {
        match part {
            // `//server/share` is read as a network folder, and keeps the slashes it was written with.
            Component::Prefix(prefix) => {
                folder.push(prefix.as_os_str().to_string_lossy().replace('/', "\\"));
            }
            Component::CurDir => {}
            Component::ParentDir => match folder.components().next_back() {
                Some(Component::Normal(_)) => {
                    folder.pop();
                }
                // Nothing is above the root.
                Some(Component::RootDir) => {}
                _ => folder.push(".."),
            },
            Component::RootDir | Component::Normal(_) => folder.push(part),
        }
    }
    folder
}

/// Keeps the newest 100 files in `folder`, none older than a day. `is_own_file` limits both to the files one
/// writer made, in a folder another writer shares.
pub fn prune_shots(
    files: &dyn ShotFiles,
    now: Timestamp,
    folder: &Path,
    is_own_file: impl Fn(&str) -> bool,
) {
    let Ok(found) = files.files(folder) else {
        return;
    };
    let remove = |file: &ShotFile| {
        // A file that cannot be removed is tried again before the next screenshot.
        let _ = files.remove(&folder.join(&file.name));
    };
    let (too_old, mut kept): (Vec<_>, Vec<_>) = found
        .into_iter()
        .filter(|file| is_own_file(&file.name.to_string_lossy()))
        .partition(|file| now.duration_since(file.modified) > MAX_FILE_AGE);
    too_old.iter().for_each(remove);
    kept.sort_by_key(|file| file.modified);
    let too_many = kept.len().saturating_sub(ROLLING_FILE_CAP);
    kept[..too_many].iter().for_each(remove);
}

/// A `file:` address for an absolute path, written the way Node's `pathToFileURL` writes it. An agent
/// opens these, so the choice of what is escaped is Node's.
///
/// Node also writes a network server's name with letters past ASCII in its encoded form. Here it comes
/// out escaped like the rest of the path.
#[must_use]
pub fn file_url(path: &str) -> String {
    url_of(path, cfg!(windows))
}

fn url_of(path: &str, is_windows: bool) -> String {
    let path = if is_windows {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let (server, path) = match path.strip_prefix("//") {
        // `\\server\share` names its server where a drive has nothing.
        Some(share) if is_windows => {
            let (server, rest) = share.split_at(share.find('/').unwrap_or(share.len()));
            (server.to_ascii_lowercase(), rest)
        }
        _ => (String::new(), path.as_str()),
    };
    let root = if path.starts_with('/') { "" } else { "/" };
    format!("file://{}{root}{}", escaped(&server), escaped(path))
}

fn escaped(text: &str) -> String {
    let is_plain = |byte: u8| byte.is_ascii_graphic() && !br##""#%<>?[\]^`{|}~"##.contains(&byte);
    text.bytes().fold(String::new(), |mut written, byte| {
        if is_plain(byte) {
            written.push(char::from(byte));
        } else {
            written.push_str(&format!("%{byte:02X}"));
        }
        written
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use kangentic_port_fixtures::{Case, load};
    use serde_json::json;

    use super::*;

    fn cases(fixture: &str) -> Vec<Case> {
        load(env!("CARGO_MANIFEST_DIR"), fixture)
    }

    /// Files in memory, all written as 2026 began, the way the recorder keeps them.
    struct MemoryFiles(Mutex<BTreeMap<String, String>>);

    fn key(file: &Path) -> String {
        file.to_string_lossy().replace('\\', "/")
    }

    impl ShotFiles for MemoryFiles {
        fn create_folder(&self, _: &Path) -> io::Result<()> {
            Ok(())
        }
        fn files(&self, folder: &Path) -> io::Result<Vec<ShotFile>> {
            let folder = format!("{}/", key(folder));
            let files = self.0.lock().unwrap();
            let names = files.keys().filter_map(|file| file.strip_prefix(&folder));
            Ok(names
                .map(|name| ShotFile {
                    name: name.into(),
                    modified: "2026-01-01T00:00:00Z".parse().unwrap(),
                })
                .collect())
        }
        fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()> {
            let text = String::from_utf8(bytes.to_vec()).unwrap();
            self.0.lock().unwrap().insert(key(file), text);
            Ok(())
        }
        fn remove(&self, file: &Path) -> io::Result<()> {
            self.0.lock().unwrap().remove(&key(file));
            Ok(())
        }
        fn remove_folder(&self, _: &Path) -> io::Result<()> {
            Ok(())
        }
        fn random(&self) -> [u8; 3] {
            [0, 0, 1]
        }
    }

    /// A file is a day old to the millisecond in the first recording, and one past it in the second.
    #[test]
    fn names_a_screenshot_and_clears_old_ones_out() {
        for (fixture, now) in [
            ("save-shot", "2026-01-02T00:00:00.000Z"),
            ("save-shot-a-day-later", "2026-01-02T00:00:00.001Z"),
        ] {
            for case in cases(fixture) {
                let files = Arc::new(MemoryFiles(Mutex::new(case.files().clone())));
                let folder = ShotFolder::new(
                    Path::new(&case.argument::<String>(0)),
                    Arc::clone(&files) as _,
                );
                let format = case.argument(1);
                let saved = folder.save(now.parse().unwrap(), b"image", format).unwrap();
                case.assert_returns(&key(Path::new(&saved.file_path)));
                assert_eq!(saved.file_uri, file_url(&saved.file_path));
                case.assert_files(&files.0.lock().unwrap());
            }
        }
    }

    /// As Node's `path.join` writes a root that is typed with dots.
    #[test]
    fn a_root_typed_with_dots_names_the_folder_it_means() {
        let files = Arc::new(MemoryFiles(Mutex::new(BTreeMap::new())));
        let folder = ShotFolder::new(Path::new("./shots/../../up"), Arc::clone(&files) as _);
        let saved = folder.save(Timestamp::UNIX_EPOCH, b"image", ImageFormat::Png);
        let written = key(Path::new(&saved.unwrap().file_path));
        assert!(
            written.starts_with("../up/.kangentic/devtools-shots/"),
            "{written}"
        );
    }

    /// Only Windows reads these roots the way they were recorded.
    #[cfg(windows)]
    #[test]
    fn follows_a_root_as_it_was_typed() {
        for case in cases("save-shot-odd-root") {
            let files = Arc::new(MemoryFiles(Mutex::new(case.files().clone())));
            let folder = ShotFolder::new(
                Path::new(&case.argument::<String>(0)),
                Arc::clone(&files) as _,
            );
            let now = "2026-01-02T00:00:00.000Z".parse().unwrap();
            let saved = folder.save(now, b"image", ImageFormat::Png).unwrap();
            case.assert_returns(&saved.file_path);
            case.assert_files(&files.0.lock().unwrap());
        }
    }

    #[test]
    fn writes_a_file_address_as_node_does() {
        for case in cases("file-url") {
            case.assert_returns(&json!(url_of(
                &case.argument::<String>(0),
                case.argument::<bool>(1)
            )));
        }
    }
}
