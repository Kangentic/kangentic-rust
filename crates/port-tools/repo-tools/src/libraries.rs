//! `cargo tools libraries take` gives a new worktree the outside libraries that another one has compiled, and
//! `cargo tools libraries keep` puts those of this worktree on the shelf that all share.
//!
//! What is on the shelf is a copy of what Cargo left for them in one `target`. A copy is taken only for the compiler, the
//! versions and the profiles it was made with, which are its key. Cargo looks at each file again: its name holds the same, so
//! one that does not fit is compiled.
//!
//! - A copy comes from one `target` as a whole and is never added to. Two builds of one library fit each other's names and
//!   not always each other.
//! - A `target` that began with another key is never kept. It has the libraries from before beside the new ones, and each
//!   copy would hand on all that the last one had.
//! - The times of the files stay, because Cargo compares them.
//! - Our own crates stay out. Their names hold the path of the worktree, so no other one could use them.
//! - A profile in which something was built takes nothing.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, TryLockError};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

use crate::at_once::at_once;
use crate::checkout;
use crate::error::{ToolError, of_file};

/// What is built together, and in which folders below `target`. The page takes its tools from a second one.
pub const GROUPS: [(&str, &[&str]); 2] = [
    ("program", &["debug"]),
    ("page", &["wasm-dev", "wasm32-unknown-unknown/wasm-dev"]),
];

/// Copies of each group. A branch with another `Cargo.lock` is worked on beside `main`.
const MOST: usize = 2;

/// A copy goes in place of one with the same key when it has a tenth more in it. The first one can come from a worktree that
/// built only the tests of one crate.
const IS_MORE: (usize, usize) = (11, 10);

/// Written last. Without it a copy is none.
const LIST: &str = "made-from.json";
/// How the folder of a copy that is being written begins, and that of one on its way out.
const UNFINISHED: &str = "part-";
/// Nobody writes that long.
const GIVEN_UP: Duration = Duration::from_secs(60 * 60);

/// Cargo's notes. A build looks at them first, so they come last.
const NOTES: &str = ".fingerprint";

/// The command. `words` are what follows its name: what to do, and the groups when not both are meant.
pub fn run(words: &[String]) -> Result<(), ToolError> {
    let is_group = |word: &String| GROUPS.iter().any(|(group, _)| group == word);
    let (is_take, named) = match words.split_first() {
        Some((word, named)) if word == "take" && named.iter().all(is_group) => (true, named),
        Some((word, named)) if word == "keep" && named.iter().all(is_group) => (false, named),
        _ => {
            let how = "say `take` or `keep`, and `program` or `page` for one group alone";
            return Err(ToolError::Refused(how.into()));
        }
    };
    let checkout = checkout::root()?;
    let shelf = Shelf(shelf_of_all()?);
    let other = std::env::var_os("CARGO_TARGET_DIR").filter(|other| !other.is_empty());
    let target = checkout.join(other.unwrap_or_else(|| "target".into()));
    let lock = read(&checkout.join("Cargo.lock"))?;
    let libraries = Libraries::of(&lock);
    let key = key_of(&checkout, &libraries)?;
    let mut ended = Ok(());
    for (group, profiles) in GROUPS {
        if !named.is_empty() && !named.iter().any(|name| name == group) {
            continue;
        }
        let began = Instant::now();
        let (done, did) = if is_take {
            (shelf.take(group, profiles, &key, &target), "Took")
        } else {
            let kept = shelf.keep(group, profiles, &key, &target, &libraries);
            (kept, "Kept")
        };
        match done {
            Ok(Done::Copied { files, bytes }) => println!(
                "{did} the finished libraries of the {group}: {files} files, {} MB in {:.1} s",
                bytes / 1_000_000,
                began.elapsed().as_secs_f64()
            ),
            Ok(Done::Nothing(why)) => println!("The libraries of the {group}: {why}"),
            // The other group has nothing to do with it.
            Err(error) => ended = ended.and(Err(error)),
        }
    }
    ended
}

/// Beside the pages and programs that previews keep. `data_home` of `crates/main/program/src/place.rs` has the same places.
fn shelf_of_all() -> Result<PathBuf, ToolError> {
    let folder = |name: &str| {
        let value = std::env::var_os(name).filter(|value| !value.is_empty());
        value.map(PathBuf::from)
    };
    let home = if cfg!(windows) {
        folder("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        folder("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        folder("XDG_DATA_HOME").or_else(|| folder("HOME").map(|home| home.join(".local/share")))
    };
    let home = home.ok_or_else(|| ToolError::Refused("no folder for data is set".into()))?;
    Ok(home.join("kangentic-port").join("ready").join("libraries"))
}

fn read(file: &Path) -> Result<String, ToolError> {
    fs::read_to_string(file).map_err(of_file(file))
}

/// The packages in `Cargo.lock` that come from outside.
pub struct Libraries {
    names: HashSet<String>,
    /// `<name>-<version>`, in the order of the file.
    versions: Vec<String>,
}

impl Libraries {
    pub fn of(lock: &str) -> Self {
        let (mut names, mut versions, mut ours) = (HashSet::new(), Vec::new(), HashSet::new());
        for package in lock.replace("\r\n", "\n").split("[[package]]\n").skip(1) {
            let value = |key: &str| {
                let start = format!("{key} = \"");
                let line = package.lines().find_map(|line| line.strip_prefix(&start))?;
                Some(line.trim_end_matches('"').to_owned())
            };
            let (Some(name), Some(version)) = (value("name"), value("version")) else {
                continue;
            };
            if value("source").is_some() {
                versions.push(format!("{name}-{version}"));
                names.insert(name);
            } else {
                ours.insert(name);
            }
        }
        names.retain(|name| !ours.contains(name));
        Self { names, versions }
    }
}

/// Where the profiles and the features of the libraries stand.
const SAY_HOW: [&str; 3] = [
    "Cargo.toml",
    ".cargo/config.toml",
    "crates/port-tools/library-features/Cargo.toml",
];

/// The same for two checkouts whose libraries come out the same: the compiler, the versions, the features that all our crates
/// share and the profiles. A feature in the manifest of one crate is not in it, and Cargo compiles such a library again.
fn key_of(checkout: &Path, libraries: &Libraries) -> Result<String, ToolError> {
    let compiler = checkout::output(checkout, "rustc", &["-vV"])?;
    let mut said = String::new();
    for file in SAY_HOW {
        said.push_str(&read(&checkout.join(file))?);
        said.push('\n');
    }
    Ok(key_from(&compiler, libraries, &said))
}

/// `said` is all that stands in the files of `SAY_HOW`.
fn key_from(compiler: &[u8], libraries: &Libraries, said: &str) -> String {
    let mut hash = DefaultHasher::new();
    compiler.hash(&mut hash);
    libraries.versions.hash(&mut hash);
    for line in said.lines() {
        // A new crate of ours changes no library.
        if !line.contains("crates/") && !line.trim_start().starts_with('#') {
            line.trim_end().hash(&mut hash);
        }
    }
    format!("{:016x}", hash.finish())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    Copied { files: usize, bytes: u64 },
    Nothing(&'static str),
}

/// The folder with the copies: `<group>-<key>` for each.
pub struct Shelf(pub PathBuf);

impl Shelf {
    /// Copies the libraries of this group into a `target` in which nothing of it was built yet.
    pub fn take(
        &self,
        group: &str,
        profiles: &[&str],
        key: &str,
        target: &Path,
    ) -> Result<Done, ToolError> {
        let is_new = |profile: &&str| !target.join(profile).join(NOTES).exists();
        if !profiles.iter().all(is_new) {
            return Ok(Done::Nothing("this worktree has its own"));
        }
        let copies = self.copies(group);
        let place = self.place(group, key);
        let Some(copy) = copies.iter().find(|copy| copy.folder == place) else {
            begin(target, group, key)?;
            return Ok(Done::Nothing("nobody has kept any for these versions yet"));
        };
        let folders: Vec<PathBuf> = profiles.iter().map(|one| target.join(one)).collect();
        for folder in &folders {
            fs::create_dir_all(folder).map_err(of_file(folder))?;
        }
        let Some(_locks) = locked(&folders)? else {
            return Ok(Done::Nothing("a build runs here"));
        };
        // One may have begun and ended before the lock was ours.
        if !profiles.iter().all(is_new) {
            return Ok(Done::Nothing("this worktree has its own"));
        }
        // Nothing is built here yet, also when the copy fails.
        begin(target, group, key)?;
        let mut all = Vec::new();
        let filled = fill(copy, profiles, &folders, &mut all);
        if filled.is_err() {
            for (_, into) in &all {
                // What was not copied yet is not there, and Cargo writes over what stays.
                let _ = fs::remove_file(into);
            }
        }
        filled
    }

    /// Puts the libraries of this group on the shelf, unless as many are there already.
    pub fn keep(
        &self,
        group: &str,
        profiles: &[&str],
        key: &str,
        target: &Path,
        libraries: &Libraries,
    ) -> Result<Done, ToolError> {
        let folders: Vec<PathBuf> = profiles.iter().map(|one| target.join(one)).collect();
        if !folders.iter().all(|folder| folder.join(NOTES).is_dir()) {
            return Ok(Done::Nothing("nothing of it was built here"));
        }
        if fs::read_to_string(began_with(target, group))
            .ok()
            .as_deref()
            != Some(key)
        {
            return Ok(Done::Nothing(
                "this worktree did not begin with these versions, so another one keeps them",
            ));
        }
        let Some(_locks) = locked(&folders)? else {
            return Ok(Done::Nothing("a build runs here"));
        };
        let found = folders.iter().map(|folder| units(folder, libraries));
        let found: Vec<Vec<Unit>> = found.collect::<io::Result<_>>().map_err(of_file(target))?;
        // A build that was stopped early has the tools of the page and nothing for the page itself.
        if found.iter().any(Vec::is_empty) {
            return Ok(Done::Nothing("nothing of it was built here"));
        }
        let count: usize = found.iter().map(Vec::len).sum();
        let place = self.place(group, key);
        let copies = self.copies(group);
        let there = copies.iter().find(|copy| copy.folder == place);
        let (more, than) = IS_MORE;
        if there.is_some_and(|there| count * than < there.units * more) {
            return Ok(Done::Nothing("the shelf has as many"));
        }

        let beside = self.unfinished();
        let mut all = Vec::new();
        for ((profile, folder), units) in profiles.iter().zip(&folders).zip(&found) {
            let into = beside.join(profile);
            for unit in units {
                for file in &unit.files {
                    let name = file.file_name().unwrap_or_default();
                    all.push((file.clone(), into.join("deps").join(name)));
                }
                for part in ["build", NOTES] {
                    let from = folder.join(part).join(&unit.name);
                    files_in(&from, &into.join(part).join(&unit.name), &mut all)
                        .map_err(of_file(&from))?;
                }
            }
        }
        let kept = copy_all(&all).and_then(|done| {
            let list = beside.join(LIST);
            fs::write(&list, json!({ "units": count }).to_string()).map_err(of_file(&list))?;
            // Also one without a list, of which somebody could not take away all.
            let old = place.exists().then(|| self.unfinished());
            if let Some(old) = &old {
                fs::rename(&place, old).map_err(of_file(&place))?;
            }
            let put = fs::rename(&beside, &place).map_err(of_file(&place));
            if let Some(old) = &old {
                forget(old);
            }
            put.map(|()| done)
        });
        if kept.is_err() {
            forget(&beside);
        }
        self.make_room(group);
        kept
    }

    fn place(&self, group: &str, key: &str) -> PathBuf {
        self.0.join(format!("{group}-{key}"))
    }

    fn unfinished(&self) -> PathBuf {
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let since = since.unwrap_or_default().as_nanos();
        self.0
            .join(format!("{UNFINISHED}{}-{since}", std::process::id()))
    }

    /// The whole ones of a group, the newest first.
    fn copies(&self, group: &str) -> Vec<Copy> {
        let start = format!("{group}-");
        let mut copies: Vec<Copy> = entries(&self.0)
            .into_iter()
            .filter(|folder| name_of(folder).starts_with(&start))
            .filter_map(|folder| {
                let written = listed(&folder)?;
                let text = fs::read_to_string(folder.join(LIST)).ok()?;
                let about: Value = serde_json::from_str(&text).ok()?;
                let units = usize::try_from(about["units"].as_u64()?).ok()?;
                Some(Copy {
                    folder,
                    written,
                    units,
                })
            })
            .collect();
        copies.sort_by_key(|copy| std::cmp::Reverse(copy.written));
        copies
    }

    /// Takes away the oldest of a group, what is left of one without a list, and what nobody finished.
    fn make_room(&self, group: &str) {
        let start = format!("{group}-");
        // Read before the whole ones, so that one which comes meanwhile is not in it.
        let folders = entries(&self.0);
        let copies = self.copies(group).into_iter().take(MOST);
        let stay: Vec<PathBuf> = copies.map(|copy| copy.folder).collect();
        for folder in folders {
            let name = name_of(&folder);
            let is_old = || {
                let written = fs::metadata(&folder).and_then(|about| about.modified());
                written.is_ok_and(|written| written.elapsed().unwrap_or_default() > GIVEN_UP)
            };
            let is_spare = name.starts_with(&start) && !stay.contains(&folder);
            if is_spare || name.starts_with(UNFINISHED) && is_old() {
                forget(&folder);
            }
        }
    }
}

struct Copy {
    folder: PathBuf,
    written: SystemTime,
    /// How much was compiled for it.
    units: usize,
}

/// When the list of a copy was written. `None` when it has none.
fn listed(copy: &Path) -> Option<SystemTime> {
    let list = fs::metadata(copy.join(LIST)).ok()?;
    list.modified().ok()
}

/// Copies one into the folders of the profiles. `all` gets each file with where it goes.
fn fill(
    copy: &Copy,
    profiles: &[&str],
    folders: &[PathBuf],
    all: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<Done, ToolError> {
    for (profile, folder) in profiles.iter().zip(folders) {
        let half = folder.join(UNFINISHED);
        if half.exists() {
            fs::remove_dir_all(&half).map_err(of_file(&half))?;
        }
        let from = copy.folder.join(profile);
        for part in ["deps", "build", NOTES] {
            // Under another name first: with half of the notes a build would believe that no more is there.
            let into = if part == NOTES { UNFINISHED } else { part };
            files_in(&from.join(part), &folder.join(into), all).map_err(of_file(&from))?;
        }
    }
    let done = copy_all(all)?;
    // Another worktree can have put a larger one in its place meanwhile, and half of each fits nothing.
    if listed(&copy.folder) != Some(copy.written) {
        let why = "another worktree has just replaced this copy";
        return Err(ToolError::Refused(why.into()));
    }
    for folder in folders {
        let (notes, unfinished) = (folder.join(NOTES), folder.join(UNFINISHED));
        fs::rename(unfinished, &notes).map_err(of_file(&notes))?;
    }
    Ok(done)
}

/// Where a `target` says which key it had before anything was built in it.
fn began_with(target: &Path, group: &str) -> PathBuf {
    target.join(format!("libraries-of-{group}.txt"))
}

fn begin(target: &Path, group: &str, key: &str) -> Result<(), ToolError> {
    fs::create_dir_all(target).map_err(of_file(target))?;
    let file = began_with(target, group);
    fs::write(&file, key).map_err(of_file(&file))
}

/// Its list goes first, so nobody takes a half one.
fn forget(folder: &Path) {
    // What stays because somebody reads it goes the next time.
    let _ = fs::remove_file(folder.join(LIST));
    let _ = fs::remove_dir_all(folder);
}

/// A file that this process has locked.
struct Held(File);

impl Drop for Held {
    /// Closing the file is not enough on Linux and macOS. A process that this one starts just now has a copy of it until it
    /// runs its program, and the next who asks would find it still locked.
    fn drop(&mut self) {
        // Closing the file lets go of it too, a moment later.
        let _ = self.0.unlock();
    }
}

/// The locks that Cargo takes for a build in each of these folders. `None` when a build has one.
fn locked(folders: &[PathBuf]) -> Result<Option<Vec<Held>>, ToolError> {
    let mut locks = Vec::new();
    for folder in folders {
        let path = folder.join(".cargo-lock");
        let mut how = File::options();
        let file = how.write(true).create(true).truncate(false).open(&path);
        let file = file.map_err(of_file(&path))?;
        match file.try_lock() {
            Ok(()) => locks.push(Held(file)),
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => return Err(of_file(&path)(error)),
        }
    }
    Ok(Some(locks))
}

/// One thing that Cargo compiled, or a build script that it ran.
struct Unit {
    /// `<package>-<mark>`
    name: String,
    /// What the compiler wrote for it.
    files: Vec<PathBuf>,
}

/// Those of the outside libraries in the folder of one profile.
fn units(profile: &Path, libraries: &Libraries) -> io::Result<Vec<Unit>> {
    let mut files: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for entry in fs::read_dir(profile.join("deps"))? {
        let path = entry?.path();
        let name = name_of(&path);
        let stem = name.split_once('.').map_or(&*name, |(stem, _)| stem);
        if let Some((_, mark)) = mark_of(stem) {
            files.entry(mark.to_owned()).or_default().push(path);
        }
    }
    let mut found = Vec::new();
    for entry in fs::read_dir(profile.join(NOTES))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let Some((package, mark)) = mark_of(&name) else {
            continue;
        };
        if !libraries.names.contains(package) {
            continue;
        }
        let files = files.remove(mark).unwrap_or_default();
        // A worktree that was there before a library got its new version has both.
        if version_of(&files).is_none_or(|version| libraries.versions.contains(&version)) {
            found.push(Unit { name, files });
        }
    }
    Ok(found)
}

/// `serde-1.0.230`, from the list of its sources that the compiler writes for `make`. A build script and its run have none there.
fn version_of(files: &[PathBuf]) -> Option<String> {
    let list = files
        .iter()
        .find(|file| file.extension().is_some_and(|end| end == "d"))?;
    let text = fs::read_to_string(list).ok()?.replace('\\', "/");
    let (_, source) = text.split_once("/registry/src/")?;
    source.split('/').nth(1).map(str::to_owned)
}

/// The package, and the 16 digits behind the last hyphen, which tell two ways to build it apart.
fn mark_of(name: &str) -> Option<(&str, &str)> {
    let (package, mark) = name.rsplit_once('-')?;
    let is_mark = mark.len() == 16 && mark.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_mark.then_some((package, mark))
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

/// Every file below a folder, with where it goes. A folder that is not there has none.
fn files_in(from: &Path, into: &Path, found: &mut Vec<(PathBuf, PathBuf)>) -> io::Result<()> {
    if !from.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (path, into) = (entry.path(), into.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() || kind.is_symlink() && path.is_dir() {
            files_in(&path, &into, found)?;
        } else {
            found.push((path, into));
        }
    }
    Ok(())
}

/// Copies on all processors, with the times.
fn copy_all(files: &[(PathBuf, PathBuf)]) -> Result<Done, ToolError> {
    let folders: HashSet<&Path> = files.iter().filter_map(|(_, into)| into.parent()).collect();
    for folder in folders {
        fs::create_dir_all(folder).map_err(of_file(folder))?;
    }
    let copied = at_once(files, |part| {
        let copied = part.iter().map(|(from, into)| copy(from, into));
        copied.sum::<Result<u64, ToolError>>()
    });
    Ok(Done::Copied {
        files: files.len(),
        bytes: copied.into_iter().sum::<Result<u64, ToolError>>()?,
    })
}

fn copy(from: &Path, into: &Path) -> Result<u64, ToolError> {
    let bytes = fs::copy(from, into).map_err(of_file(into))?;
    let time = |file: &Path| {
        let about = fs::metadata(file).map_err(of_file(file))?;
        about.modified().map_err(of_file(file))
    };
    let written = time(from)?;
    // Windows copies the time too.
    if time(into)? != written {
        // Elsewhere a file that nobody may write is opened to read, which is enough for its owner to set the time.
        let mut how = File::options();
        let file = how.read(true).write(cfg!(windows)).open(into);
        file.and_then(|file| file.set_modified(written))
            .map_err(of_file(into))?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changes_a_library_asks_for_a_new_copy() {
        let libraries =
            Libraries::of("[[package]]\nname = \"one\"\nversion = \"1.0.0\"\nsource = \"r\"\n");
        let newer =
            Libraries::of("[[package]]\nname = \"one\"\nversion = \"1.0.1\"\nsource = \"r\"\n");
        let key = |compiler: &str, libraries: &Libraries, said: &str| {
            key_from(compiler.as_bytes(), libraries, said)
        };
        let manifest = "one = \"1\"\n[profile.dev]\ndebug = false\n";
        let same = key("rustc 1", &libraries, manifest);
        let with_ours = format!("# a remark\nours = {{ path = \"crates/ours\" }}\r\n{manifest}");
        assert_eq!(key("rustc 1", &libraries, &with_ours), same);
        for other in [
            key("rustc 2", &libraries, manifest),
            key("rustc 1", &newer, manifest),
            key("rustc 1", &libraries, "[profile.dev]\n"),
        ] {
            assert_ne!(other, same);
        }
    }

    /// A library with another feature is another build of it, and the versions stay the same.
    // runs-here: it only asks the compiler for its version, and writes in a folder of its own.
    #[test]
    fn the_features_the_profiles_and_the_settings_of_cargo_are_in_the_key() {
        let folder = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let file = folder.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        SAY_HOW.iter().for_each(|file| write(file, ""));
        let key = || key_of(folder.path(), &Libraries::of("")).unwrap();
        let mut seen = vec![key()];
        for file in SAY_HOW {
            write(file, "features = [\"serde\"]");
            assert!(!seen.contains(&key()), "{file}");
            seen.push(key());
        }
    }

    /// Another worktree replaces it while this one copies. Its list is then another one, or gone.
    // runs-here: it only copies files in a folder of its own.
    #[test]
    fn a_copy_that_was_replaced_meanwhile_gives_no_notes() {
        let folder = tempfile::tempdir().unwrap();
        let (shelf, target) = (folder.path().join("copy"), folder.path().join("debug"));
        for file in ["debug/deps/one.rlib", "debug/.fingerprint/one/lib"] {
            let file = shelf.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        fs::write(shelf.join(LIST), "{}").unwrap();
        let written = listed(&shelf).unwrap();
        let fill_from = |written: SystemTime| {
            let copy = Copy {
                folder: shelf.clone(),
                written,
                units: 1,
            };
            let folders = std::slice::from_ref(&target);
            fill(&copy, &["debug"], folders, &mut Vec::new())
        };
        assert!(fill_from(written - Duration::from_secs(1)).is_err());
        assert!(!target.join(NOTES).exists());
        // What the first one left is no hindrance.
        assert!(fill_from(written).is_ok());
        assert!(target.join(NOTES).join("one/lib").exists());
    }

    /// A process that starts just then has a copy of the file for a moment, and nobody could keep or take meanwhile.
    #[test]
    fn a_copy_of_the_file_does_not_keep_the_lock() {
        let folder = tempfile::tempdir().unwrap();
        let folders = [folder.path().to_owned()];
        let first = locked(&folders).unwrap().unwrap();
        let _copy = first[0].0.try_clone().unwrap();
        assert!(locked(&folders).unwrap().is_none());
        drop(first);
        assert!(locked(&folders).unwrap().is_some());
    }

    #[test]
    fn every_system_has_its_shelf_in_the_folder_of_the_port() {
        let shelf = shelf_of_all().unwrap();
        assert!(shelf.is_absolute() && shelf.ends_with("kangentic-port/ready/libraries"));
    }
}
