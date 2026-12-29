//! The folder where records wait for the core to send them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::record::{Build, Kind, ProgramName, Record, now};

/// The folder in the app's data folder.
const FOLDER: &str = "crash-records";
const RECORD: &str = "json";
const DUMP: &str = "dmp";
/// How the name of a record ends that only counts how often an earlier one came again.
const COUNT: &str = "-count";
/// A program that fails over and over fills no disk.
const MOST_RECORDS: usize = 100;
/// More would fill the disk of somebody whose app crashes again and again.
const MOST_DUMPS: usize = 10;
/// Ctrl+C, and the end of the user's session.
const ENDED_BY_USER: [i64; 2] = [0xc000_013a, 0xc000_0142];
/// In milliseconds. So long after a panic the end of a program still belongs to it.
const RIGHT_BEFORE: i64 = 5000;

/// Whether Windows ended a program with this code for an error.
///
/// It ends one that asks for it, or whose memory is broken, without letting any of its code run (`__fastfail`). Then only
/// the code tells. Any other code is left to whoever started the program. The code comes as a signed number of 32 bits, or
/// as the same without its sign. On another system a program can always tell of its crash itself.
#[must_use]
pub fn is_crash(code: i64) -> bool {
    let code = code & 0xffff_ffff;
    cfg!(windows) && (0xc000_0000..=0xc000_ffff).contains(&code) && !ENDED_BY_USER.contains(&code)
}

/// A copy is the same folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spool {
    folder: PathBuf,
}

/// A record that waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub record: Record,
    pub dump: Option<Vec<u8>>,
    /// It counts how often an earlier failure came again. While that program runs, the number can still grow.
    pub is_count: bool,
    name: String,
}

impl Spool {
    /// The folder is made with the first record.
    #[must_use]
    pub fn in_data_folder(data_dir: &Path) -> Self {
        Self::at(data_dir.join(FOLDER))
    }

    #[must_use]
    pub const fn at(folder: PathBuf) -> Self {
        Self { folder }
    }

    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// # Errors
    /// When the disk refuses, or enough records wait already.
    pub fn keep(&self, record: &Record) -> io::Result<()> {
        self.has_room(RECORD, MOST_RECORDS)?;
        self.write(&name_of(record), RECORD, &serde_json::to_vec(record)?)
    }

    /// Writes how often a failure came again, over the number from before.
    ///
    /// # Errors
    /// When the disk refuses, or enough records wait already.
    pub fn keep_count(&self, record: &Record) -> io::Result<()> {
        let name = format!("{}{COUNT}", name_of(record));
        if !self.path(&name, RECORD).exists() {
            self.has_room(RECORD, MOST_RECORDS)?;
        }
        self.write(&name, RECORD, &serde_json::to_vec(record)?)
    }

    /// Whether another dump may be written.
    #[must_use]
    pub fn takes_a_dump(&self) -> bool {
        self.has_room(DUMP, MOST_DUMPS).is_ok()
    }

    /// The dump goes first, so that a record never promises one that is not there.
    ///
    /// # Errors
    /// When the disk refuses, or enough records wait already.
    pub fn keep_with_dump(&self, record: &Record, dump: &[u8]) -> io::Result<()> {
        self.write(&name_of(record), DUMP, dump)?;
        self.keep(record)
    }

    /// All that waits, the oldest first. One that cannot be read is taken away.
    #[must_use]
    pub fn waiting(&self) -> Vec<Kept> {
        let mut names = self.names(RECORD);
        names.sort();
        names
            .into_iter()
            .filter_map(|name| self.read(name))
            .collect()
    }

    /// Whether anything waits. It reads no record.
    #[must_use]
    pub fn has_any(&self) -> bool {
        !self.names(RECORD).is_empty()
    }

    fn read(&self, name: String) -> Option<Kept> {
        let bytes = fs::read(self.path(&name, RECORD)).ok()?;
        let Ok(record) = serde_json::from_slice(&bytes) else {
            self.take_away(&name);
            return None;
        };
        Some(Kept {
            record,
            dump: fs::read(self.path(&name, DUMP)).ok(),
            is_count: name.ends_with(COUNT),
            name,
        })
    }

    /// Writes down that a program ended with this code, unless it has just told of its end itself. Says whether it wrote.
    ///
    /// # Errors
    /// When the disk refuses, or enough records wait already.
    pub fn keep_end(&self, program: ProgramName, build: Build, code: i64) -> io::Result<bool> {
        let since = now() - RIGHT_BEFORE;
        let told = |kept: &Kept| kept.record.program == program && kept.record.at >= since;
        if self.waiting().iter().any(told) {
            return Ok(false);
        }
        self.keep(&Record::new(program, build, Kind::Exit { code }))?;
        Ok(true)
    }

    /// Notes on the last panic of a program that it ended the program too. Says whether there was one right before now.
    #[must_use]
    pub fn ended_by_panic(&self, process_id: u32) -> bool {
        let since = now() - RIGHT_BEFORE;
        let is_it = |kept: &Kept| {
            !kept.is_count
                && kept.record.process_id == process_id
                && kept.record.at >= since
                && matches!(kept.record.kind, Kind::Panic { .. })
        };
        let Some(mut kept) = self.waiting().into_iter().rfind(is_it) else {
            return false;
        };
        if let Kind::Panic { ended_program, .. } = &mut kept.record.kind {
            *ended_program = true;
        }
        let bytes = serde_json::to_vec(&kept.record).unwrap_or_default();
        // The record from before stays when the disk refuses, and it says nearly the same.
        let _ = self.write(&kept.name, RECORD, &bytes);
        true
    }

    /// The server has it.
    pub fn sent(&self, kept: &Kept) {
        self.take_away(&kept.name);
    }

    /// Takes the whole folder away, for a user who turned reports off.
    pub fn forget_all(&self) {
        // Mostly it is not there.
        let _ = fs::remove_dir_all(&self.folder);
    }

    fn take_away(&self, name: &str) {
        for kind in [RECORD, DUMP] {
            let _ = fs::remove_file(self.path(name, kind));
        }
    }

    fn path(&self, name: &str, kind: &str) -> PathBuf {
        self.folder.join(format!("{name}.{kind}"))
    }

    fn names(&self, kind: &str) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let paths = entries.filter_map(|entry| Some(entry.ok()?.path()));
        paths
            .filter(|path| path.extension().is_some_and(|extension| extension == kind))
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
            .collect()
    }

    fn has_room(&self, kind: &str, most: usize) -> io::Result<()> {
        if self.names(kind).len() >= most {
            return Err(io::Error::other("enough crash records wait already"));
        }
        Ok(())
    }

    /// Under another name first, so that nobody reads half of it.
    fn write(&self, name: &str, kind: &str, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let unfinished = self.path(name, "part");
        fs::write(&unfinished, bytes)?;
        fs::rename(&unfinished, self.path(name, kind))
    }
}

/// The time comes first, so names stand in the order of the failures.
fn name_of(record: &Record) -> String {
    format!("{:015}-{}", record.at, record.id.simple())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Build, ProgramName};

    fn record(at: i64) -> Record {
        let build = Build {
            version: "0.74.0".to_owned(),
            commit: None,
        };
        let mut record = Record::new(
            ProgramName::Core,
            build,
            Kind::Native {
                code: 1,
                has_dump: false,
            },
        );
        record.at = at;
        record
    }

    fn spool() -> (tempfile::TempDir, Spool) {
        let folder = tempfile::tempdir().unwrap();
        let spool = Spool::in_data_folder(folder.path());
        (folder, spool)
    }

    #[test]
    fn gives_the_oldest_first_until_it_was_sent() {
        let (_folder, spool) = spool();
        assert!(!spool.has_any() && spool.waiting().is_empty());
        let (late, early) = (record(2000), record(30));
        spool.keep(&late).unwrap();
        spool.keep_with_dump(&early, b"dump").unwrap();
        let waiting = spool.waiting();
        assert_eq!(
            waiting.iter().map(|kept| &kept.record).collect::<Vec<_>>(),
            [&early, &late]
        );
        assert_eq!(waiting[0].dump.as_deref(), Some(&b"dump"[..]));
        assert_eq!(waiting[1].dump, None);
        spool.sent(&waiting[0]);
        assert_eq!(spool.waiting().len(), 1);
        assert_eq!(
            fs::read_dir(spool.folder()).unwrap().count(),
            1,
            "the dump is gone too"
        );
        spool.forget_all();
        assert!(!spool.folder().exists());
    }

    #[test]
    fn a_count_replaces_the_one_from_before_and_stands_beside_the_first_record() {
        let (_folder, spool) = spool();
        let mut again = record(5);
        spool.keep(&again).unwrap();
        for count in [2, 4, 900] {
            again.count = count;
            spool.keep_count(&again).unwrap();
        }
        let waiting = spool.waiting();
        let seen: Vec<_> = waiting
            .iter()
            .map(|kept| (kept.is_count, kept.record.count))
            .collect();
        assert_eq!(seen, [(false, 1), (true, 900)]);
    }

    #[test]
    fn takes_no_more_than_so_many() {
        let (_folder, spool) = spool();
        for at in 0..100 {
            spool.keep(&record(at)).unwrap();
        }
        assert!(spool.keep(&record(100)).is_err());
        assert!(spool.keep_count(&record(100)).is_err());
        assert_eq!(spool.waiting().len(), 100);
        for at in 0..10 {
            assert!(spool.takes_a_dump());
            fs::write(spool.folder().join(format!("{at}.dmp")), "").unwrap();
        }
        assert!(!spool.takes_a_dump());
    }

    #[test]
    fn throws_away_what_is_no_record() {
        let (_folder, spool) = spool();
        spool.keep(&record(1)).unwrap();
        fs::write(spool.folder().join("1-broken.json"), "{").unwrap();
        fs::write(spool.folder().join("2-half.part"), "{").unwrap();
        assert_eq!(spool.waiting().len(), 1);
        assert!(!spool.folder().join("1-broken.json").exists());
    }

    #[test]
    fn a_panic_that_ended_its_program_says_so() {
        let (_folder, spool) = spool();
        let panic = |ended_program| Kind::Panic {
            place: None,
            ended_program,
        };
        let mut kept = record(now());
        assert!(!spool.ended_by_panic(kept.process_id));
        kept.kind = panic(false);
        spool.keep(&kept).unwrap();
        assert!(!spool.ended_by_panic(kept.process_id + 1));
        assert!(spool.ended_by_panic(kept.process_id));
        let waiting = spool.waiting();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].record.kind, panic(true));
        spool.sent(&waiting[0]);
        kept.at -= 6000;
        spool.keep(&kept).unwrap();
        assert!(
            !spool.ended_by_panic(kept.process_id),
            "that was another one"
        );
    }

    #[test]
    fn an_end_without_a_word_is_written_down_by_its_code() {
        const FAIL_FAST: i64 = 0xc000_0409;
        let (_folder, spool) = spool();
        let build = || record(0).build;
        let end = |program, code| spool.keep_end(program, build(), code).unwrap();
        assert!(end(ProgramName::Terminals, FAIL_FAST));
        assert!(!end(ProgramName::Terminals, FAIL_FAST), "it was just told");
        assert!(end(ProgramName::SearchWorker, FAIL_FAST));
        // One that failed long ago says nothing about this end.
        let mut earlier = record(now() - RIGHT_BEFORE - 1000);
        earlier.program = ProgramName::Core;
        spool.keep(&earlier).unwrap();
        assert!(end(ProgramName::Core, FAIL_FAST));
    }

    #[test]
    fn a_crash_is_told_from_an_end_by_its_code() {
        for code in [0, 1, 101, -1, 0x4001_0004, 0xc000_013a, 0xc000_0142] {
            assert!(!is_crash(code), "{code:#x}");
        }
        // As `ExitStatus::code` gives it, too.
        for code in [0xc000_0409, 0xc000_0409 - (1 << 32), 0xc000_0005] {
            assert_eq!(is_crash(code), cfg!(windows), "{code:#x}");
        }
    }
}
