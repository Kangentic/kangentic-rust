//! The page that an earlier preview built, for the next one to open at once.
//!
//! `dx` 0.7.10 builds the whole page again at every start, whether something changed or not. So a finished page is kept with a
//! list of all that it was made from: each source by what is in it, and the tools by their versions. A page is the right one
//! only when all of that is the same. Times of files say nothing here, because a rebase or a new checkout writes them again.
//!
//! An old page is still good to look at while the new one is built. [`Kept::find`] says which of the two it is.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::SystemTime;

use kangentic_core::copy_with_time;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::tooling::page_step;
use kangentic_preview::code::code_of;
use kangentic_preview::front::Page;

const FILES: &str = "files";
const LIST: &str = "made-from.json";
/// What the browser loads first, in the folder of a page.
pub const START: &str = "index.html";
/// The folder of the code in there, as `dx` names it.
const CODE: &str = "wasm";

/// What gets into the page from a crate and stands in no list of the compiler: what `asset!` names, and what decides over the
/// build.
const FOLDERS_OF_ASSETS: [&str; 2] = ["assets", "styles"];
const OF_A_CRATE: [&str; 3] = ["Cargo.toml", "Dioxus.toml", "build.rs"];

/// Written after most saves, by Tailwind.
pub const MADE_BY_A_TOOL: &str = "crates/renderer/kit/styles/built.css";

/// What a build writes itself, although the compiler lists it as a source: texts made from the catalogs, a page for a program
/// without one, and the permissions of Tauri. In a new worktree all of it is newer than the build. What it is made from counts.
const WRITTEN_BY_A_BUILD: [&str; 3] = ["target", "crates/app/screens", "crates/app/permissions"];

/// What decides over the whole build, from the top of the checkout. One that is missing counts as that.
pub const OF_ALL: [&str; 5] = [
    "Cargo.toml",
    "Cargo.lock",
    ".cargo/config.toml",
    "rust-toolchain.toml",
    "rust-toolchain",
];
/// Those of them that a preview reads only when it is opened.
pub const READ_AT_THE_START: [&str; 3] = [
    ".cargo/config.toml",
    "rust-toolchain.toml",
    "rust-toolchain",
];

/// All that a page was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeFrom {
    /// The tools, their versions and what they were told.
    tools: String,
    /// Each file by its path in the checkout, with what is in it. `None` for one that is not there.
    files: BTreeMap<String, Option<String>>,
    /// The same for the code of each Rust file alone. Empty where nobody asked for it, as in what was kept before there was this.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    code: BTreeMap<String, Option<String>>,
}

impl MadeFrom {
    /// Reads all of it. `sources` is what the compiler read for the page.
    pub fn read(contents: &mut Contents<'_>, sources: &[PathBuf], tools: &str) -> Self {
        let checkout = contents.checkout;
        let mut names: BTreeSet<String> = OF_ALL.map(str::to_owned).into();
        let own = sources
            .iter()
            .filter_map(|source| name_in(checkout, source));
        names.extend(own);
        for folder in crates_of(&names) {
            names.extend(OF_A_CRATE.map(|name| format!("{folder}/{name}")));
            for assets in FOLDERS_OF_ASSETS {
                add_all_in(checkout, &checkout.join(&folder).join(assets), &mut names);
            }
        }
        names.retain(|name| {
            !WRITTEN_BY_A_BUILD
                .iter()
                .any(|made| Path::new(name).starts_with(made))
        });
        // A build script names a whole folder, such as that of the catalogs. Its name stays, so a file that is new in it is seen.
        let is_folder =
            |name: &&String| Path::new(name).extension().is_none() && checkout.join(name).is_dir();
        for folder in names.iter().filter(is_folder).cloned().collect::<Vec<_>>() {
            add_all_in(checkout, &checkout.join(folder), &mut names);
        }
        // Tailwind makes it from the others.
        names.remove(MADE_BY_A_TOOL);
        Self {
            tools: tools.to_owned(),
            files: contents.of_all(names),
            code: BTreeMap::new(),
        }
    }

    /// Reads the code of its files too, for [`Self::other_code`].
    pub fn with_code(mut self, checkout: &Path) -> Self {
        let names = self.files.keys().filter(|name| name.ends_with(".rs"));
        let digest = |file: &Path| Ok(hex(&Sha256::digest(code_of(&fs::read(file)?))));
        self.code = read_all(checkout, names.cloned().collect(), &digest);
        self
    }

    pub fn knows_code(&self) -> bool {
        !self.code.is_empty()
    }

    /// What differs for a compiler. A file whose code nobody knows counts as another one.
    pub fn other_code(&self, other: &Self) -> Vec<String> {
        let mut others = self.others(other);
        others.retain(|name| {
            let of = |made_from: &Self| made_from.code.get(name).cloned().flatten();
            of(self).is_none_or(|code| Some(code) != of(other))
        });
        others
    }

    /// The same files as they are now, and the ones that have come since.
    fn now(&self, contents: &mut Contents<'_>, tools: &str) -> Self {
        Self::read(contents, &self.names_in(contents.checkout), tools)
    }

    /// The files themselves.
    pub fn names_in(&self, checkout: &Path) -> Vec<PathBuf> {
        self.files.keys().map(|name| checkout.join(name)).collect()
    }

    /// Whether one of them was saved at or after this moment, so a build that began then may have read either. A source that is
    /// gone was there when the compiler read it.
    pub fn changed_since(&self, checkout: &Path, moment: SystemTime) -> bool {
        self.files.keys().any(|name| {
            let Ok(about) = fs::metadata(checkout.join(name)) else {
                return name.ends_with(".rs") && !name.ends_with("/build.rs");
            };
            // The time of a folder says nothing about the files in it, which are in the list too.
            about.is_file() && about.modified().is_ok_and(|saved| saved >= moment)
        })
    }

    /// Whether this file, by its path in the checkout, is one of them.
    pub fn has(&self, name: &str) -> bool {
        self.files.contains_key(name)
    }

    /// What differs: the files, and before them the tools.
    fn others(&self, other: &Self) -> Vec<String> {
        let tools = (self.tools != other.tools).then(|| "a tool".to_owned());
        let names: BTreeSet<&String> = self.files.keys().chain(other.files.keys()).collect();
        let files = names
            .into_iter()
            .filter(|name| self.files.get(*name) != other.files.get(*name));
        tools.into_iter().chain(files.cloned()).collect()
    }
}

/// With `/`, on every system. `None` for a file outside the checkout.
pub fn name_in(checkout: &Path, file: &Path) -> Option<String> {
    let inside = file.strip_prefix(checkout).ok()?;
    let parts: Vec<_> = inside
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    Some(parts.join("/"))
}

/// The folder of every crate that one of them is a source of.
fn crates_of(names: &BTreeSet<String>) -> BTreeSet<String> {
    let sources = names.iter().filter_map(|name| name.split_once("/src/"));
    sources.map(|(folder, _)| folder.to_owned()).collect()
}

pub fn add_all_in(checkout: &Path, folder: &Path, names: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            add_all_in(checkout, &entry.path(), names);
        } else {
            names.extend(name_in(checkout, &entry.path()));
        }
    }
}

/// What is in the files of a checkout. It reads each of them once, however many pages it is compared with.
pub struct Contents<'a> {
    checkout: &'a Path,
    known: BTreeMap<String, Option<String>>,
}

impl<'a> Contents<'a> {
    pub fn of(checkout: &'a Path) -> Self {
        Self {
            checkout,
            known: BTreeMap::new(),
        }
    }

    fn of_all(&mut self, names: BTreeSet<String>) -> BTreeMap<String, Option<String>> {
        let is_new = |name: &&String| !self.known.contains_key(*name);
        let unknown = names.iter().filter(is_new).cloned().collect();
        self.known.extend(read_contents(self.checkout, unknown));
        let known = |name: String| {
            let text = self.known.get(&name).cloned().flatten();
            (name, text)
        };
        names.into_iter().map(known).collect()
    }
}

pub fn read_contents(checkout: &Path, names: BTreeSet<String>) -> BTreeMap<String, Option<String>> {
    read_all(checkout, names, &digest_of)
}

fn read_all(
    checkout: &Path,
    names: BTreeSet<String>,
    digest: &(impl Fn(&Path) -> io::Result<String> + Sync),
) -> BTreeMap<String, Option<String>> {
    let names: Vec<String> = names.into_iter().collect();
    // Reading them is most of the work, and a disk reads many at once.
    let part = names.len().div_ceil(16).max(1);
    thread::scope(|threads| {
        let parts: Vec<_> = names
            .chunks(part)
            .map(|names| {
                threads.spawn(move || {
                    let read = |name: &String| (name.clone(), digest(&checkout.join(name)).ok());
                    names.iter().map(read).collect::<Vec<_>>()
                })
            })
            .collect();
        parts
            .into_iter()
            .filter_map(|part| part.join().ok())
            .flatten()
            .collect()
    })
}

fn digest_of(file: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut file = File::open(file)?;
    // A page has hundreds of megabytes.
    let mut part = vec![0; 1024 * 1024];
    loop {
        let read = io::Read::read(&mut file, &mut part)?;
        if read == 0 {
            break;
        }
        hash.update(part.get(..read).unwrap_or_default());
    }
    Ok(hex(&hash.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A page or a program that was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    pub folder: PathBuf,
    pub made_from: MadeFrom,
    /// What has changed since it was built. Nothing when a build would make the same now.
    pub differs: Vec<String>,
}

impl Found {
    pub fn is_exact(&self) -> bool {
        self.differs.is_empty()
    }
}

/// One file of what is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub from: PathBuf,
    /// Where it lies in the folder of the whole.
    pub name: PathBuf,
    /// Nobody ever writes into the file, so a second name of it is as good as a copy, and takes no room.
    pub is_final: bool,
}

/// The folder with one page or one program, and what it was made from.
pub struct Kept {
    folder: PathBuf,
    /// The file without which it is none.
    needs: &'static str,
}

impl Kept {
    pub fn new(folder: PathBuf, needs: &'static str) -> Self {
        Self { folder, needs }
    }

    /// The page of `dx`, whose code `dx` replaces and never changes.
    pub fn page(folder: PathBuf) -> Self {
        Self::new(folder, START)
    }

    /// When it was kept. `None` when there is none.
    pub fn written(&self) -> Option<SystemTime> {
        fs::metadata(self.folder.join(LIST)).ok()?.modified().ok()
    }

    /// From now on there is none.
    pub fn forget(&self) {
        // One that stays still counts, and `keep` says so when it cannot remove it.
        let _ = forget(&self.folder.join(LIST));
    }

    /// What is there. `None` when there is nothing.
    pub fn find(&self, contents: &mut Contents<'_>, tools: &str) -> Option<Found> {
        let list: List = serde_json::from_slice(&fs::read(self.folder.join(LIST)).ok()?).ok()?;
        let folder = self.folder.join(FILES);
        if !folder.join(self.needs).is_file() {
            return None;
        }
        let now = list.made_from.now(contents, tools);
        Some(Found {
            id: list.id,
            folder,
            differs: list.made_from.others(&now),
            made_from: list.made_from,
        })
    }

    /// Puts the code of the kept page where `dx` wants it, when a build that began at `since` would make it once more. False when
    /// something has changed.
    pub fn hand_back(
        &self,
        checkout: &Path,
        tools: &str,
        since: SystemTime,
        to: &Path,
    ) -> io::Result<bool> {
        let Some(found) = self.find(&mut Contents::of(checkout), tools) else {
            return Ok(false);
        };
        if !found.is_exact() || found.made_from.changed_since(checkout, since) {
            return Ok(false);
        }
        put(&parts_of(&found.folder.join(CODE), is_code)?, to)?;
        Ok(true)
    }

    /// Keeps it in the place of the last one, and says where. A window that shows the last page has loaded all of it already.
    pub fn keep(&self, id: &str, parts: &[Part], made_from: &MadeFrom) -> io::Result<PathBuf> {
        // First, so one that is half there counts as none.
        forget(&self.folder.join(LIST))?;
        let folder = self.folder.join(FILES);
        if folder.exists() {
            fs::remove_dir_all(&folder)?;
        }
        put(parts, &folder)?;
        let list = List {
            id: id.to_owned(),
            made_from: made_from.clone(),
        };
        fs::write(self.folder.join(LIST), serde_json::to_vec(&list)?)?;
        Ok(folder)
    }
}

#[derive(Serialize, Deserialize)]
struct List {
    id: String,
    made_from: MadeFrom,
}

/// Gives each of them a second place in this folder. One that is there already is replaced as a whole.
pub fn put(parts: &[Part], folder: &Path) -> io::Result<()> {
    for part in parts {
        let to = folder.join(&part.name);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut unfinished = to.clone().into_os_string();
        unfinished.push(format!(".part-{}", std::process::id()));
        if !part.is_final || fs::hard_link(&part.from, &unfinished).is_err() {
            copy_with_time(&part.from, Path::new(&unfinished))?;
        }
        fs::rename(&unfinished, &to).inspect_err(|_| drop(fs::remove_file(&unfinished)))?;
    }
    Ok(())
}

/// All files of a folder.
pub fn parts_of(folder: &Path, is_final: impl Fn(&Path) -> bool) -> io::Result<Vec<Part>> {
    let parts = files_of(folder)?.into_iter().map(|name| Part {
        from: folder.join(&name),
        is_final: is_final(&name),
        name,
    });
    Ok(parts.collect())
}

/// `dx` takes these away before it writes new ones.
pub fn is_code(name: &Path) -> bool {
    name.extension().is_some_and(|end| end == "wasm")
}

fn forget(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The page in a folder that `dx` has just written. Its code has a name from the last step of the build, which gives an
/// unchanged page the one it had. What loads the code names the styles.
pub fn built_page(folder: &Path) -> io::Result<Page> {
    let code = page_step::id_in(&folder.join(CODE))?;
    let start = digest_of(&folder.join(START))?;
    Ok(Page {
        id: format!("{code}-{}", start.get(..8).unwrap_or(&start)),
        folder: folder.to_owned(),
    })
}

/// Names the code that `dx` has just written, when the last step of the build did not. On the first page of a computer `dx` fetches
/// its tools itself, and that step is not ours.
pub fn name_code(folder: &Path) -> io::Result<()> {
    let code = folder.join(CODE);
    match page_step::id_in(&code) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => page_step::name(&code),
        named => named.map(drop),
    }
}

/// The files that make the page, in their order. The patches of an earlier build lie beside them.
fn files_of(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(inside) = folders.pop() {
        for entry in fs::read_dir(folder.join(&inside))? {
            let entry = entry?;
            let name = inside.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                folders.push(name);
            } else if !entry.file_name().to_string_lossy().contains("-patch-") {
                found.push(name);
            }
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const TOOLS: &str = "dx 1, features devtools";

    /// A checkout with a screen, its style, a core and a page that was built from the first two.
    struct Checkout(tempfile::TempDir);

    impl Checkout {
        fn new() -> Self {
            let checkout = Self(tempfile::tempdir().unwrap());
            for (name, text) in [
                ("Cargo.toml", "[workspace]"),
                ("Cargo.lock", "one"),
                ("crates/screen/Cargo.toml", "screen"),
                ("crates/screen/src/lib.rs", "mod part;"),
                ("crates/screen/src/part.rs", "part"),
                ("crates/screen/src/core.rs", "of the core"),
                ("crates/screen/styles/app.css", "red"),
                ("crates/screen/check.mjs", "a script"),
                ("crates/other/src/lib.rs", "of no page"),
                ("built/index.html", "the page"),
                ("built/wasm/app.wasm", "the code"),
                ("built/wasm/page.id", "first"),
                ("built/wasm/app-patch-1.wasm", "a patch"),
            ] {
                checkout.write(name, text);
            }
            checkout
        }

        fn at(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn write(&self, name: &str, text: &str) {
            fs::create_dir_all(self.at(name).parent().unwrap()).unwrap();
            fs::write(self.at(name), text).unwrap();
        }

        fn sources(&self) -> Vec<PathBuf> {
            ["lib.rs", "part.rs"]
                .map(|name| self.at("crates/screen/src").join(name))
                .into()
        }

        fn kept(&self) -> Kept {
            Kept::page(self.at("kept"))
        }

        fn keep(&self) -> Page {
            let made_from =
                MadeFrom::read(&mut Contents::of(self.0.path()), &self.sources(), TOOLS);
            let built = built_page(&self.at("built")).unwrap();
            let parts = parts_of(&built.folder, is_code).unwrap();
            let folder = self.kept().keep(&built.id, &parts, &made_from).unwrap();
            Page {
                id: built.id,
                folder,
            }
        }

        fn find(&self, tools: &str) -> Option<Found> {
            self.kept().find(&mut Contents::of(self.0.path()), tools)
        }

        fn differs(&self, tools: &str) -> Vec<String> {
            self.find(tools).unwrap().differs
        }
    }

    #[test]
    fn a_page_is_the_right_one_while_all_it_was_made_from_is_the_same() {
        let checkout = Checkout::new();
        assert!(checkout.find(TOOLS).is_none(), "none was kept");
        let kept = checkout.keep();
        assert_eq!(
            fs::read_to_string(kept.folder.join("wasm/app.wasm")).unwrap(),
            "the code"
        );
        assert!(!kept.folder.join("wasm/app-patch-1.wasm").exists());
        let found = checkout.find(TOOLS).unwrap();
        assert!(found.is_exact());
        assert_eq!((found.id, found.folder), (kept.id, kept.folder));
        assert!(found.made_from.has("crates/screen/src/part.rs"));
        assert!(!found.made_from.has("crates/screen/src/core.rs"));
        // Saved again as it was, as a rebase does.
        checkout.write("crates/screen/src/part.rs", "part");
        // None of these gets into the page.
        checkout.write("crates/screen/src/core.rs", "changed");
        checkout.write("crates/screen/check.mjs", "changed");
        checkout.write("crates/other/src/lib.rs", "changed");
        assert!(checkout.differs(TOOLS).is_empty());
    }

    #[test]
    fn each_part_of_it_makes_the_page_an_old_one() {
        for name in [
            "Cargo.toml",
            "Cargo.lock",
            // These two were not there before.
            ".cargo/config.toml",
            "crates/screen/assets/deep/new.png",
            "crates/screen/Cargo.toml",
            "crates/screen/src/lib.rs",
            "crates/screen/src/part.rs",
            "crates/screen/styles/app.css",
        ] {
            let checkout = Checkout::new();
            checkout.keep();
            checkout.write(name, "changed");
            assert_eq!(checkout.differs(TOOLS), [name]);
        }
        let checkout = Checkout::new();
        checkout.keep();
        fs::remove_file(checkout.at("crates/screen/src/part.rs")).unwrap();
        assert_eq!(checkout.differs(TOOLS), ["crates/screen/src/part.rs"]);
        let with_both = checkout.differs("dx 2, features devtools");
        assert_eq!(with_both, ["a tool", "crates/screen/src/part.rs"]);
    }

    #[test]
    fn a_page_that_is_half_there_is_none() {
        let checkout = Checkout::new();
        checkout.keep();
        fs::remove_file(checkout.at("kept/files/index.html")).unwrap();
        assert!(checkout.find(TOOLS).is_none());
        checkout.keep();
        fs::write(checkout.at("kept").join(LIST), "{").unwrap();
        assert!(checkout.find(TOOLS).is_none());
    }

    #[test]
    // runs-here: it only reads files of a temporary folder.
    fn a_page_goes_by_the_name_of_its_code_and_by_what_loads_it() {
        let checkout = Checkout::new();
        let first = built_page(&checkout.at("built")).unwrap();
        checkout.write("built/wasm/app-patch-2.wasm", "another patch");
        assert_eq!(built_page(&checkout.at("built")).unwrap(), first);
        checkout.write("built/index.html", "with other styles");
        let second = built_page(&checkout.at("built")).unwrap();
        assert_ne!(second.id, first.id);
        checkout.write("built/wasm/page.id", "second");
        assert_ne!(built_page(&checkout.at("built")).unwrap().id, second.id);
        fs::remove_file(checkout.at("built/wasm/page.id")).unwrap();
        assert!(
            built_page(&checkout.at("built")).is_err(),
            "nobody could tell it from another one"
        );
        name_code(&checkout.at("built")).unwrap();
        let named = built_page(&checkout.at("built")).unwrap();
        name_code(&checkout.at("built")).unwrap();
        assert_eq!(built_page(&checkout.at("built")).unwrap(), named);
        assert!(name_code(&checkout.at("no page")).is_err());
    }

    #[test]
    fn the_code_comes_back_only_while_nothing_has_changed() {
        let checkout = Checkout::new();
        let to = checkout.at("next/wasm");
        let hand_back = |since| {
            checkout
                .kept()
                .hand_back(checkout.0.path(), TOOLS, since, &to)
                .unwrap()
        };
        let later = SystemTime::now() + Duration::from_secs(60);
        assert!(!hand_back(later), "none was kept");
        checkout.keep();
        assert!(
            !hand_back(SystemTime::UNIX_EPOCH),
            "a source was saved while the page was built"
        );
        assert!(!to.exists());
        assert!(hand_back(later));
        assert_eq!(fs::read_to_string(to.join("app.wasm")).unwrap(), "the code");
        assert_eq!(fs::read_to_string(to.join("page.id")).unwrap(), "first");
        fs::remove_dir_all(&to).unwrap();
        checkout.write("crates/screen/src/part.rs", "changed");
        assert!(!hand_back(later));
        assert!(!to.exists());
    }

    #[test]
    fn the_next_build_leaves_a_kept_page_as_it_is() {
        let checkout = Checkout::new();
        let kept = checkout.keep();
        // As `dx` does it.
        fs::remove_dir_all(checkout.at("built/wasm")).unwrap();
        checkout.write("built/wasm/app.wasm", "the next code");
        checkout.write("built/wasm/page.id", "next");
        checkout.write("built/index.html", "the next page");
        assert_eq!(
            fs::read_to_string(kept.folder.join("wasm/app.wasm")).unwrap(),
            "the code"
        );
        assert_eq!(
            fs::read_to_string(kept.folder.join("index.html")).unwrap(),
            "the page"
        );
        assert_ne!(checkout.keep().id, kept.id);
    }

    /// Else `--live` starts no program that was kept, and a changed comment can ask for a restart.
    /// `scripts/port-preview.mjs` reads the list by these names too.
    #[test]
    // runs-here: it only reads and writes files of a temporary folder.
    fn the_code_of_the_sources_is_kept_with_the_list() {
        const PART: &str = "crates/screen/src/part.rs";
        let checkout = Checkout::new();
        checkout.write(PART, "fn part() {}");
        let made_from = || {
            let mut contents = Contents::of(checkout.0.path());
            MadeFrom::read(&mut contents, &checkout.sources(), TOOLS).with_code(checkout.0.path())
        };
        let built = built_page(&checkout.at("built")).unwrap();
        let parts = parts_of(&built.folder, is_code).unwrap();
        checkout
            .kept()
            .keep(&built.id, &parts, &made_from())
            .unwrap();
        let list = fs::read(checkout.at("kept").join(LIST)).unwrap();
        let list: serde_json::Value = serde_json::from_slice(&list).unwrap();
        let code = list
            .pointer("/made_from/code")
            .and_then(|code| code.get(PART));
        assert!(code.is_some_and(serde_json::Value::is_string), "{list}");

        let kept = checkout.find(TOOLS).unwrap().made_from;
        assert!(kept.knows_code());
        checkout.write(PART, "// More.\nfn part() {}");
        assert!(kept.other_code(&made_from()).is_empty());
        checkout.write(PART, "fn part() { 1 }");
        assert_eq!(kept.other_code(&made_from()), [PART]);
    }

    /// Else a new worktree keeps nothing of its first build, and finds nothing of another one right.
    #[test]
    fn what_the_build_writes_itself_is_no_source() {
        let checkout = Checkout::new();
        let written = [
            "target/debug/build/texts-0a1b/out/catalog.rs",
            "crates/app/screens/index.html",
            "crates/app/permissions/made/one.toml",
        ];
        for name in written {
            checkout.write(name, "made");
        }
        let mut sources = checkout.sources();
        sources.extend(written.map(|name| checkout.at(name)));
        sources.push(checkout.at("crates/app/permissions"));
        let made_from = MadeFrom::read(&mut Contents::of(checkout.0.path()), &sources, TOOLS);
        let without = MadeFrom::read(
            &mut Contents::of(checkout.0.path()),
            &checkout.sources(),
            TOOLS,
        );
        assert_eq!(made_from, without);
    }

    #[test]
    fn a_folder_that_is_a_source_counts_with_every_file_in_it() {
        let checkout = Checkout::new();
        checkout.write("src/locales/de/board.po", "eins");
        let mut sources = checkout.sources();
        sources.push(checkout.at("src/locales"));
        let made_from = MadeFrom::read(&mut Contents::of(checkout.0.path()), &sources, TOOLS);
        let differs =
            || made_from.others(&made_from.now(&mut Contents::of(checkout.0.path()), TOOLS));
        assert!(differs().is_empty());
        let minute = Duration::from_secs(60);
        assert!(made_from.changed_since(checkout.0.path(), SystemTime::now() - minute));
        checkout.write("src/locales/de/board.po", "zwei");
        assert_eq!(differs(), ["src/locales/de/board.po"]);
        checkout.write("src/locales/de/board.po", "eins");
        checkout.write("src/locales/fr/board.po", "un");
        assert_eq!(differs(), ["src/locales/fr/board.po"]);
    }

    #[test]
    fn a_source_that_was_saved_during_the_build_counts_as_changed() {
        let checkout = Checkout::new();
        let made_from = MadeFrom::read(
            &mut Contents::of(checkout.0.path()),
            &checkout.sources(),
            TOOLS,
        );
        let minute = Duration::from_secs(60);
        let later = SystemTime::now() + minute;
        assert!(!made_from.changed_since(checkout.0.path(), later));
        assert!(made_from.changed_since(checkout.0.path(), SystemTime::now() - minute));
        fs::remove_file(checkout.at("crates/screen/src/part.rs")).unwrap();
        assert!(
            made_from.changed_since(checkout.0.path(), later),
            "the build had it"
        );
    }
}
