//! What this computer knows of each version in the home folder: whether it ever opened, whether it is broken, and which package
//! starts it.
//!
//! The installed package and the versions it starts both read `state.json`, and the package can be many releases older. So a member
//! only ever comes to it and none changes its meaning, and one that this code does not know is written back as it was read.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_domain::release::compare_versions;
use serde_json::{Map, Value};
use thiserror::Error;

use super::is_version;

/// This many starts in a row without a window, and a version counts as broken.
const START_LIMIT: u64 = 3;

/// An empty file that `npx kangentic` leaves to drop every version, for somebody who goes back.
pub(super) const DISCARD_NOTE: &str = "discard";

const STATE_FILE: &str = "state.json";

/// Which package manager installed the package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageKind {
    Deb,
    Rpm,
}

impl PackageKind {
    pub(super) fn read(text: &str) -> Option<Self> {
        match text {
            "deb" => Some(Self::Deb),
            "rpm" => Some(Self::Rpm),
            _ => None,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Deb => "deb",
            Self::Rpm => "rpm",
        }
    }
}

/// The installed package that starts every version in the home folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Base {
    /// Its program, without any link.
    pub program: String,
    pub version: String,
    /// When the program's file was written, which changes when the package is replaced.
    pub modified_ms: f64,
    pub kind: PackageKind,
    /// What the package can start ([`super::base`]).
    pub revision: u64,
    /// What a later release wrote beside these.
    rest: Map<String, Value>,
}

impl Base {
    pub(super) fn new(
        program: String,
        version: String,
        modified_ms: f64,
        kind: PackageKind,
        revision: u64,
    ) -> Self {
        Self {
            program,
            version,
            modified_ms,
            kind,
            revision,
            rest: Map::new(),
        }
    }

    fn read(value: Value) -> Option<Self> {
        let Value::Object(mut rest) = value else {
            return None;
        };
        let text = |value: Option<Value>| value?.as_str().map(str::to_owned);
        Some(Self {
            program: text(rest.shift_remove("executable"))?,
            version: text(rest.shift_remove("version"))?,
            modified_ms: rest.shift_remove("modifiedMs")?.as_f64()?,
            kind: PackageKind::read(&text(rest.shift_remove("packageType"))?)?,
            revision: rest.shift_remove("revision")?.as_u64()?,
            rest,
        })
    }

    fn written(&self) -> Value {
        let mut members = self.rest.clone();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number is written as the original writes it"
        )]
        let modified = if self.modified_ms.fract() == 0.0 {
            Value::from(self.modified_ms as i64)
        } else {
            Value::from(self.modified_ms)
        };
        for (name, value) in [
            ("executable", Value::from(&*self.program)),
            ("version", Value::from(&*self.version)),
            ("modifiedMs", modified),
            ("packageType", Value::from(self.kind.as_str())),
            ("revision", Value::from(self.revision)),
        ] {
            members.insert(name.to_owned(), value);
        }
        Value::Object(members)
    }

    /// Whether this is the same package, and nobody replaced it.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.program == other.program
            && self.version == other.version
            && self.modified_ms.to_bits() == other.modified_ms.to_bits()
    }
}

/// What is known of one version. A folder without it is never started, and is deleted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VersionState {
    /// Starts in a row that showed no window.
    pub unconfirmed_starts: Option<u64>,
    /// It has shown a window here.
    pub confirmed: bool,
    /// It did not start, so it never does again.
    pub failed: bool,
    /// It cannot run from the home folder, so the package manager installs it.
    pub needs_package: bool,
    /// It has run here, and its last start crashed. The rest of that launch leaves it out, and the next one tries it again.
    pub crashed_last_start: bool,
    rest: Map<String, Value>,
}

impl VersionState {
    fn read(value: Value) -> Self {
        let Value::Object(mut rest) = value else {
            return Self::default();
        };
        let mut is_set = |name: &str| rest.shift_remove(name) == Some(Value::Bool(true));
        let (confirmed, failed) = (is_set("confirmed"), is_set("failed"));
        let (needs_package, crashed_last_start) =
            (is_set("needsPackage"), is_set("crashedLastStart"));
        Self {
            unconfirmed_starts: rest
                .shift_remove("unconfirmedStarts")
                .and_then(|starts| starts.as_u64()),
            confirmed,
            failed,
            needs_package,
            crashed_last_start,
            rest,
        }
    }

    fn written(&self) -> Value {
        let mut members = self.rest.clone();
        if let Some(starts) = self.unconfirmed_starts {
            members.insert("unconfirmedStarts".to_owned(), starts.into());
        }
        for (name, is_set) in [
            ("confirmed", self.confirmed),
            ("failed", self.failed),
            ("needsPackage", self.needs_package),
            ("crashedLastStart", self.crashed_last_start),
        ] {
            if is_set {
                members.insert(name.to_owned(), true.into());
            }
        }
        Value::Object(members)
    }

    fn starts(&self) -> u64 {
        self.unconfirmed_starts.unwrap_or_default()
    }

    /// Broken here, or used up without a window. Only the package manager can install it.
    fn cannot_run(&self) -> bool {
        self.failed || self.needs_package || self.starts() >= START_LIMIT
    }
}

/// Why the record cannot be read.
#[derive(Debug, Error)]
pub enum RecordError {
    /// A write was cut off, or somebody else wrote it.
    #[error("The record of the versions is torn")]
    Torn,
    #[error(transparent)]
    Unreadable(io::Error),
}

/// See the module.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    pub base: Option<Base>,
    /// The switch "Automatic updates", so that the package reads no settings. Without it they are on.
    pub auto_update: Option<bool>,
    /// The version that Restart to update chose.
    pub selected: Option<String>,
    versions: Map<String, Value>,
    rest: Map<String, Value>,
}

impl Record {
    /// An empty one before the first update. Whoever writes or deletes by the record reads it here, because one that cannot be read
    /// does not say that there are no versions.
    pub(super) fn load(root: &Path) -> Result<Self, RecordError> {
        let text = match fs::read(root.join(STATE_FILE)) {
            Err(error) if is_not_found(&error) => return Ok(Self::default()),
            text => text.map_err(RecordError::Unreadable)?,
        };
        let Ok(Value::Object(mut rest)) = serde_json::from_slice(&text) else {
            return Err(RecordError::Torn);
        };
        let versions = match rest.shift_remove("versions") {
            Some(Value::Object(versions)) => versions,
            _ => Map::new(),
        };
        Ok(Self {
            base: rest.shift_remove("base").and_then(Base::read),
            auto_update: rest
                .shift_remove("autoUpdate")
                .and_then(|setting| setting.as_bool()),
            selected: rest
                .shift_remove("selectedVersion")
                .and_then(|version| version.as_str().map(str::to_owned)),
            versions: versions
                .into_iter()
                .map(|(version, state)| (version, VersionState::read(state).written()))
                .collect(),
            rest,
        })
    }

    /// For somebody who only asks. One that cannot be read has no version, which starts nothing.
    pub(super) fn read(root: &Path) -> Self {
        // The answer only opens the package, and whoever writes takes `load`.
        Self::load(root).unwrap_or_default()
    }

    /// Writes it whole, in one rename.
    pub(super) fn save(&self, root: &Path) -> io::Result<()> {
        let mut members = self.rest.clone();
        if let Some(base) = &self.base {
            members.insert("base".to_owned(), base.written());
        }
        if let Some(setting) = self.auto_update {
            members.insert("autoUpdate".to_owned(), setting.into());
        }
        if let Some(version) = &self.selected {
            members.insert("selectedVersion".to_owned(), (&**version).into());
        }
        members.insert("versions".to_owned(), self.versions.clone().into());
        let mut text = serde_json::to_vec_pretty(&members)?;
        text.push(b'\n');
        let file = root.join(STATE_FILE);
        let part = root.join(format!("{STATE_FILE}.tmp.{}", std::process::id()));
        fs::create_dir_all(root)?;
        fs::write(&part, text)?;
        fs::rename(part, file)
    }

    pub(super) fn state(&self, version: &str) -> Option<VersionState> {
        self.versions.get(version).cloned().map(VersionState::read)
    }

    pub(super) fn listed(&self) -> impl Iterator<Item = &str> {
        self.versions.keys().map(String::as_str)
    }

    /// Lists a version that was just unpacked, with nothing known of it.
    pub(super) fn list(&mut self, version: &str) {
        self.change(version, |state| *state = VersionState::default());
    }

    /// Changes what is known of one version, which is listed from now on.
    pub(super) fn change(&mut self, version: &str, change: impl FnOnce(&mut VersionState)) {
        let mut state = self.state(version).unwrap_or_default();
        change(&mut state);
        self.versions.insert(version.to_owned(), state.written());
    }

    pub(super) fn keep_only(&mut self, is_kept: impl Fn(&Self, &str) -> bool) {
        let before = self.clone();
        self.versions
            .retain(|version, _| is_kept(&before, version.as_str()));
    }

    /// The package changed, or somebody went back to it: every version is forgotten.
    pub(super) fn forget_versions(&mut self, base: Base) {
        self.base = Some(base);
        self.selected = None;
        self.versions.clear();
    }

    pub(super) fn is_of(&self, base: &Base) -> bool {
        self.base.as_ref().is_some_and(|saved| saved.is_same(base))
    }

    pub(super) fn cannot_run(&self, version: &str) -> bool {
        self.state(version).is_some_and(|state| state.cannot_run())
    }

    /// The version to start, or `None` for the package itself.
    ///
    /// With Automatic updates on it is the newest that is not broken, and else only one that has run here or that Restart to update
    /// chose. An older one comes before the package, which may be many releases behind the databases that it wrote.
    pub(super) fn choose(&self, unpacked: &BTreeSet<String>, base_version: &str) -> Option<String> {
        let may_start = |version: &&String| {
            let Some(state) = self.state(version) else {
                return false;
            };
            let is_newer = compare_versions(version, base_version).is_gt();
            let is_wanted = self.auto_update != Some(false)
                || state.confirmed
                || self.selected.as_ref() == Some(*version);
            !state.crashed_last_start && !state.cannot_run() && is_newer && is_wanted
        };
        newest(unpacked.iter().filter(may_start)).cloned()
    }

    /// Has to be on the disk before the version starts.
    pub(super) fn note_start(&mut self, version: &str) {
        self.change(version, |state| {
            state.unconfirmed_starts = Some(state.starts() + 1);
        });
    }

    /// Lets every version that crashed start again. Says whether there was one.
    pub(super) fn forget_crashes(&mut self) -> bool {
        let crashed: Vec<_> = self
            .listed()
            .filter(|version| {
                self.state(version)
                    .is_some_and(|state| state.crashed_last_start)
            })
            .map(str::to_owned)
            .collect();
        for version in &crashed {
            self.change(version, |state| state.crashed_last_start = false);
        }
        !crashed.is_empty()
    }

    /// The version has shown its window. This launch is over, so the next may try one that it left out.
    pub(super) fn note_window(&mut self, version: &str) {
        self.forget_crashes();
        self.change(version, |state| {
            state.unconfirmed_starts = Some(0);
            state.confirmed = true;
            state.failed = false;
        });
    }

    /// The version ended by itself before its window and without an error, as a second start does. It takes back its own start
    /// only: another one may still wait for the window, and 0 would say that it is there.
    pub(super) fn note_ended(&mut self, version: &str) {
        self.change(version, |state| {
            state.unconfirmed_starts = Some(state.starts().saturating_sub(1));
        });
    }

    /// The version crashed before its window. That is the end of one that never ran here. One that has is left out for this launch
    /// only, because the computer may be what changed, and an older one would open databases that are newer than itself. Its starts
    /// still count.
    pub(super) fn note_crash(&mut self, version: &str) {
        self.change(version, |state| {
            if state.confirmed {
                state.crashed_last_start = true;
            } else {
                state.failed = true;
            }
        });
    }

    /// The folders to delete once `running` works, which is `None` for the package itself. Kept are the version that runs, the
    /// newest older one that has run, and of the newer ones the newest, each that has run, and the one that Restart to update chose.
    pub(super) fn to_prune(
        &self,
        unpacked: &BTreeSet<String>,
        running: Option<&str>,
    ) -> BTreeSet<String> {
        let is_older = |version: &str| {
            running.is_some_and(|running| compare_versions(version, running).is_lt())
        };
        let can_run = |version: &str| self.state(version).is_some_and(|state| !state.cannot_run());
        let has_run = |version: &str| self.state(version).is_some_and(|state| state.confirmed);
        let of = |is: &dyn Fn(&str) -> bool| newest(unpacked.iter().filter(|version| is(version)));
        let previous = of(&|version| is_older(version) && has_run(version) && can_run(version));
        let latest = of(&can_run);
        let goes = |version: &&String| {
            if running == Some(version.as_str()) || previous == Some(*version) {
                return false;
            }
            if is_older(version) || !can_run(version) {
                return true;
            }
            latest != Some(*version)
                && self.selected.as_ref() != Some(*version)
                && !has_run(version)
        };
        unpacked.iter().filter(goes).cloned().collect()
    }
}

fn newest<'a>(versions: impl Iterator<Item = &'a String>) -> Option<&'a String> {
    versions.max_by(|first, second| compare_versions(first, second))
}

/// Every version that lies unpacked. A folder takes its name only once it is whole.
pub(super) fn unpacked_versions(root: &Path) -> BTreeSet<String> {
    // There is no folder before the first update, and nothing starts from one that cannot be read.
    let entries = fs::read_dir(root).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_version(name))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn record(state: &Value) -> (tempfile::TempDir, Record) {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(STATE_FILE), state.to_string()).unwrap();
        let record = Record::load(folder.path()).unwrap();
        (folder, record)
    }

    fn saved(root: &Path, record: &Record) -> Value {
        record.save(root).unwrap();
        serde_json::from_slice(&fs::read(root.join(STATE_FILE)).unwrap()).unwrap()
    }

    fn names(versions: &[&str]) -> BTreeSet<String> {
        versions.iter().map(|&version| version.to_owned()).collect()
    }

    fn base() -> Value {
        json!({
            "laterBase": "kept", "executable": "/usr/lib/App/app", "version": "1.0.0",
            "modifiedMs": 1_798_000_000_123_i64, "packageType": "deb", "revision": 2,
        })
    }

    /// The file belongs to later releases too.
    #[test]
    fn what_it_does_not_know_is_written_back_and_a_member_of_another_kind_is_dropped() {
        let (folder, mut record) = record(&json!({
            "laterTop": { "nested": 1 }, "autoUpdate": "no", "selectedVersion": 7, "base": base(),
            "versions": { "1.1.0": {
                "laterVersion": true, "confirmed": "yes", "unconfirmedStarts": "2", "failed": 1,
            }, "1.2.0": 7 },
        }));
        record.note_start("1.1.0");
        let expected = json!({
            "laterTop": { "nested": 1 }, "base": base(),
            "versions": {
                "1.1.0": { "laterVersion": true, "unconfirmedStarts": 1 }, "1.2.0": {},
            },
        });
        assert_eq!(saved(folder.path(), &record), expected);
        // One of an rpm, with a time that the Electron app wrote in parts of a millisecond.
        let mut of_rpm = base();
        of_rpm["packageType"] = "rpm".into();
        of_rpm["modifiedMs"] = 1_798_000_000_123.5.into();
        assert_eq!(Base::read(of_rpm.clone()).unwrap().written(), of_rpm);
        // A base that lacks something is none.
        assert_eq!(Base::read(json!("/usr/lib/App/app")), None);
        for member in [
            "executable",
            "version",
            "modifiedMs",
            "packageType",
            "revision",
        ] {
            let mut base = base();
            base.as_object_mut().unwrap().remove(member);
            assert_eq!(Base::read(base), None, "{member}");
        }
    }

    #[test]
    fn the_switch_stays_when_the_versions_are_forgotten() {
        let (folder, mut record) = record(&json!({
            "laterTop": "kept", "autoUpdate": false, "selectedVersion": "1.1.0",
            "versions": { "1.1.0": {} },
        }));
        record.forget_versions(Base::read(base()).unwrap());
        let expected =
            json!({ "laterTop": "kept", "autoUpdate": false, "base": base(), "versions": {} });
        assert_eq!(saved(folder.path(), &record), expected);
    }

    #[test]
    fn one_that_is_torn_or_cannot_be_read_is_not_an_empty_one() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        assert_eq!(Record::load(root).unwrap(), Record::default());
        for text in ["{\"versions\": {\"1.1", "[]", "null", ""] {
            fs::write(root.join(STATE_FILE), text).unwrap();
            assert!(
                matches!(Record::load(root), Err(RecordError::Torn)),
                "{text}"
            );
        }
        fs::remove_file(root.join(STATE_FILE)).unwrap();
        fs::create_dir(root.join(STATE_FILE)).unwrap();
        let unreadable = Record::load(root);
        assert!(matches!(unreadable, Err(RecordError::Unreadable(_))));
        assert_eq!(Record::read(root), Record::default());
    }

    #[test]
    fn every_version_that_crashed_may_start_again_once_one_opens() {
        let (_folder, mut record) = record(&json!({ "versions": {
            "1.1.0": { "confirmed": true, "crashedLastStart": true },
            "1.2.0": { "confirmed": true, "crashedLastStart": true },
            "1.3.0": { "failed": true, "unconfirmedStarts": 2 },
        } }));
        record.note_window("1.3.0");
        let opened = VersionState {
            unconfirmed_starts: Some(0),
            confirmed: true,
            ..VersionState::default()
        };
        assert_eq!(record.state("1.3.0"), Some(opened));
        for version in ["1.1.0", "1.2.0"] {
            assert!(!record.state(version).unwrap().crashed_last_start);
        }
        assert!(!record.forget_crashes());
    }

    #[test]
    fn what_is_pruned_leaves_the_running_one_the_last_that_worked_and_one_that_waits() {
        let (_folder, mut record) = record(&json!({ "versions": {
            "1.0.1": { "confirmed": true }, "1.1.0": { "confirmed": true }, "1.2.0": {},
            "1.3.0": { "confirmed": true }, "1.4.0": {}, "1.5.0": { "failed": true },
        } }));
        let unpacked = names(&[
            "1.0.1", "1.1.0", "1.2.0", "1.3.0", "1.4.0", "1.5.0", "1.6.0",
        ]);
        // 1.2.0 never ran, 1.5.0 is broken and 1.6.0 is not listed.
        let from_copy = record.to_prune(&unpacked, Some("1.3.0"));
        assert_eq!(from_copy, names(&["1.0.1", "1.2.0", "1.5.0", "1.6.0"]));
        // For the package 1.2.0 is a release that later ones replaced before it ran.
        let from_package = record.to_prune(&unpacked, None);
        assert_eq!(from_package, names(&["1.2.0", "1.5.0", "1.6.0"]));
        record.selected = Some("1.2.0".to_owned());
        assert_eq!(record.to_prune(&unpacked, None), names(&["1.5.0", "1.6.0"]));
        // One that has run and is broken now is no way back, so the one before it stays.
        record.change("1.1.0", |state| state.failed = true);
        let from_copy = record.to_prune(&unpacked, Some("1.3.0"));
        assert_eq!(from_copy, names(&["1.1.0", "1.2.0", "1.5.0", "1.6.0"]));
    }

    #[test]
    fn a_start_that_was_never_counted_is_not_taken_back() {
        let (_folder, mut record) = record(&json!({ "versions": { "1.1.0": {} } }));
        record.note_ended("1.1.0");
        let state = record.state("1.1.0").unwrap();
        assert_eq!(state.unconfirmed_starts, Some(0));
    }
}
