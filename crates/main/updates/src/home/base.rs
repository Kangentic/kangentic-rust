//! What a Linux package says of itself: which package manager installed it, and what it can start from the home folder.

use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{Value, json};

use super::record::{Base, PackageKind};
use crate::KIND_FILE;

/// Where the manifest lies, from the folder of the program. A package that is older than this file has none.
pub const MANIFEST: [&str; 2] = ["resources", "linux-base.json"];

/// Goes up when a release needs something that only the package manager can put in place: a library of the system, a script of the
/// install, another entry. A version with a higher number than its package never runs from the home folder.
///
/// The Electron app has 1. Its package starts another program than ours does, so neither starts a version of the other.
pub const REVISION: u64 = 2;

/// The manifest that a package of this version carries. `glibc` is the oldest C library that it runs on.
#[must_use]
pub fn manifest(version: &str, glibc: &str) -> String {
    let manifest = json!({ "version": version, "revision": REVISION, "glibc": glibc });
    format!("{manifest}\n")
}

/// The oldest C library that the release in this folder runs on. `None` for one that does not say so, which nobody refuses for it.
pub(super) fn needs_glibc(folder: &Path) -> Option<String> {
    let manifest = read(folder)?;
    manifest["glibc"].as_str().map(str::to_owned)
}

fn read(folder: &Path) -> Option<Value> {
    let [inside, name] = MANIFEST;
    // A release that has none goes through the package manager.
    let text = fs::read(folder.join(inside).join(name)).ok()?;
    serde_json::from_slice(&text).ok()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Manifest {
    pub version: String,
    pub revision: u64,
}

impl Manifest {
    /// `None` for a build that cannot be a version in the home folder.
    pub(super) fn read(folder: &Path) -> Option<Self> {
        let manifest = read(folder)?;
        Some(Self {
            version: manifest["version"].as_str()?.to_owned(),
            revision: manifest["revision"].as_u64()?,
        })
    }
}

/// The package that this program belongs to. `None` when it cannot start a version from the home folder.
pub(super) fn base_of(program: &Path) -> Option<Base> {
    let folder = program.parent()?;
    let manifest = Manifest::read(folder)?;
    let kind = PackageKind::read(fs::read_to_string(folder.join(KIND_FILE)).ok()?.trim())?;
    // A package that was removed while its version runs is none any more.
    let written = fs::metadata(program).ok()?.modified().ok()?;
    let written = written.duration_since(UNIX_EPOCH).ok()?;
    Some(Base::new(
        program.to_str()?.to_owned(),
        manifest.version,
        node_milliseconds(written),
        kind,
        manifest.revision,
    ))
}

/// `mtimeMs` of Node, with its parts of a millisecond. The launcher compares the number, so it has to be the same to the last bit.
#[expect(
    clippy::cast_precision_loss,
    reason = "seconds since 1970 are far below 2^53"
)]
fn node_milliseconds(time: Duration) -> f64 {
    time.as_secs() as f64 * 1000.0 + f64::from(time.subsec_nanos()) / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manifest of this version stands in every package, and whoever reads it is older or newer than it.
    #[test]
    fn a_package_is_a_base_only_when_it_says_so_itself() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("app");
        let [inside, name] = MANIFEST;
        fs::create_dir(folder.path().join(inside)).unwrap();
        let manifest_file = folder.path().join(inside).join(name);
        let kind_file = folder.path().join(KIND_FILE);
        fs::write(&program, "app").unwrap();
        assert_eq!(base_of(&program), None);
        fs::write(&manifest_file, manifest("1.2.3", "2.35")).unwrap();
        assert_eq!(base_of(&program), None, "no package manager installed it");
        fs::write(&kind_file, "rpm\n").unwrap();
        let base = base_of(&program).unwrap();
        assert_eq!((&*base.version, base.revision), ("1.2.3", REVISION));
        assert_eq!(base.kind, PackageKind::Rpm);
        assert_eq!(Some(&*base.program), program.to_str());
        assert!(base.is_same(&base_of(&program).unwrap()));
        // What `fs.statSync` of Node says of this time. Windows keeps no finer one.
        let written = UNIX_EPOCH + Duration::new(1_798_000_000, 123_456_700);
        let file = fs::File::options().write(true).open(&program).unwrap();
        file.set_modified(written).unwrap();
        drop(file);
        let written = serde_json::to_value(base_of(&program).unwrap().modified_ms).unwrap();
        assert_eq!(written.to_string(), "1798000000123.4568");
        for (file, text) in [
            (&kind_file, "pacman"),
            (&manifest_file, "{}"),
            (&manifest_file, "{\"version\":\"1.2.3\",\"revision\":\"2\"}"),
            (&manifest_file, "[]"),
        ] {
            let before = fs::read(file).unwrap();
            fs::write(file, text).unwrap();
            assert_eq!(base_of(&program), None, "{text}");
            fs::write(file, before).unwrap();
        }
        fs::remove_file(&program).unwrap();
        assert_eq!(base_of(&program), None);
    }
}
