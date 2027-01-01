//! The program under the name `wasm-bindgen`, as the live command puts it in front of the real one.
//!
//! That is the last step of a page, and the one with the most memory: 11.6 GB for the whole app. Just before it `dx` links
//! the page and prepares it for patches, which takes 9.4 GB. So pages take turns with both on one computer, and wait until
//! there is room. What this step wrote is split for the browser and `dx`, which then keeps far less of it.

mod two_pages;
mod unchanged;

use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, SystemTime};

use kangentic_agent_claude::Machine;
use kangentic_diagnostics::memory::host_memory::{
    HostMemorySource, MacPressure, MemoryHeadroom, SystemHostMemory, memory_headroom,
    sample_host_memory,
};
use kangentic_diagnostics::memory::process_metrics::AppProcesses;
use kangentic_shared_types::ProcessMetricsProcess;

use crate::tooling::compiler;
use crate::tooling::preview::{is_alive, shared_folder};
use kangentic_run_guard::held_file::HeldFile;

pub use unchanged::{KEPT, KeptFor, id_in, name};

/// Holds the path of the real one.
pub const REAL: &str = "KANGENTIC_LIVE_BINDGEN";

/// Holds the path of the file that hears of a wait. `dx` shows what this says only when it fails.
pub const LOG: &str = "KANGENTIC_LIVE_LOG";

/// Holds the process id of the live command or the preview that the page is for.
pub const OWNER: &str = "KANGENTIC_LIVE_OWNER";

/// The program's file name while it stands in for the real one.
pub const NAME: &str = if cfg!(windows) {
    "wasm-bindgen.exe"
} else {
    "wasm-bindgen"
};

/// `dx` 0.7.10 always asks for it. The page has no debug information, so it only costs time and 2.3 GB: the page that
/// comes out is the same to the byte.
const NOT_NEEDED: &str = "--keep-debug";

/// What the step needs, in sizes of the page it reads: 14 GB for the whole app. It takes 31, and `dx` reads the page again
/// right after it.
const TIMES_THE_PAGE: f64 = 40.0;

/// What has to be free for the turn that begins before the page of the whole app is there. That is more than its last step
/// needs, because the builds of other checkouts go on meanwhile and take from the same memory.
const WHOLE_APP: f64 = 20.0 * GIGABYTE;

const GIGABYTE: f64 = 1024.0 * 1024.0 * 1024.0;

const LOOK: Duration = Duration::from_secs(1);

/// How much of its memory a computer can have left while a preview runs on it. A page that needs more would always wait for
/// as long as it can, so it does not wait at all.
const MOST_THAT_IS_LEFT: f64 = 0.75;

/// A page is built in the end, whatever else takes the memory. That is 10 minutes, not counting those of its turn.
const MOST_LOOKS: u32 = 600;

/// The word by which `dx` has a page linked that it can patch.
const FOR_PATCHES: &str = "-Clink-dead-code";

/// For a patch `dx` repeats all words of the page's compile, and says this one a second time.
const LINKER: &str = "-Clinker=";

/// `dx` takes one to two minutes from the compiler to this step. After this long it does not come any more.
const LONGEST_BEFORE_STEP: Duration = Duration::from_secs(5 * 60);

pub fn is_called() -> bool {
    env::var_os(REAL).is_some() && env::current_exe().is_ok_and(|program| program.ends_with(NAME))
}

pub fn run() -> ExitCode {
    let arguments: Vec<OsString> = env::args_os().skip(1).collect();
    let real = PathBuf::from(env::var_os(REAL).unwrap_or_default());
    // `dx` also asks for the version, which needs nothing.
    let Some(page) = page_in(&arguments) else {
        return exit_code(compiler::pass_on(&real, &arguments));
    };
    let turns = Turns::here();
    if let Some((folder, name)) = place_of(&arguments)
        && unchanged::hand_back(folder, name)
    {
        say("Nothing has changed since the last page, so that one is it.");
        if let Some(turns) = &turns {
            turns.give_back();
        }
        return ExitCode::SUCCESS;
    }
    let bytes = fs::metadata(page).map_or(0, |about| about.len());
    let _turn = turns
        .as_ref()
        .and_then(|turns| turns.wait(bytes as f64 * TIMES_THE_PAGE, room, say, pause));
    let lean: Vec<&OsString> = arguments
        .iter()
        .filter(|word| *word != NOT_NEEDED)
        .collect();
    let code = compiler::pass_on(&real, &lean);
    if let Some(turns) = &turns {
        turns.give_back();
    }
    if code == Some(0)
        && let Some((folder, name)) = place_of(&arguments)
        && let Err(error) = two_pages::split(folder, name).and_then(|_| unchanged::name(folder))
    {
        eprintln!("the page could not be split for the browser and dx: {error}");
        return ExitCode::FAILURE;
    }
    exit_code(code)
}

pub fn exit_code(code: Option<i32>) -> ExitCode {
    let code = code.and_then(|code| u8::try_from(code).ok());
    code.map_or(ExitCode::FAILURE, ExitCode::from)
}

/// The folder it writes to, and the name of what it writes.
fn place_of(arguments: &[OsString]) -> Option<(&Path, &str)> {
    let after = |flag: &str| {
        let at = arguments.iter().position(|word| word == flag)?;
        arguments.get(at + 1)
    };
    Some((
        Path::new(after("--out-dir")?),
        after("--out-name")?.to_str()?,
    ))
}

/// The page it is to work on.
fn page_in(arguments: &[OsString]) -> Option<&Path> {
    let page = Path::new(arguments.last()?);
    page.extension()
        .is_some_and(|end| end == "wasm")
        .then_some(page)
}

/// Whether the compiler makes the app's page, which `dx` links and prepares right after it. A patch must never wait for a
/// turn, and has the same variables and nearly the same words. Example pages are far smaller and wait only at this step.
pub fn follows(arguments: &[OsString]) -> bool {
    let is_there = |name: &str, value: &str| {
        arguments
            .windows(2)
            .any(|words| words[0] == name && words[1] == value)
    };
    let linkers = arguments
        .iter()
        .filter(|word| word.to_string_lossy().starts_with(LINKER));
    is_there("--crate-name", "kangentic_app")
        && is_there("--crate-type", "bin")
        && arguments.iter().any(|word| word == FOR_PATCHES)
        && linkers.count() == 1
}

/// Waits for the turn that lasts from the end of that compile to the end of this step.
pub fn begin_turn() {
    if let Some(turns) = Turns::here()
        && let Some(_held) = turns.wait(WHOLE_APP, room, say, pause)
    {
        turns.keep();
    }
}

fn pause() {
    thread::sleep(LOOK);
}

/// The turns of all pages on this computer, as one of them sees them.
struct Turns {
    /// Held by the page that is at this step, and by one that looks whether it may begin.
    lock: PathBuf,
    /// Holds the owner of the page that `dx` links and prepares. No process of ours runs all that time, so the turn ends
    /// at this step, or with its owner.
    next: PathBuf,
    owner: u32,
}

impl Turns {
    fn here() -> Option<Self> {
        let owner = env::var(OWNER).ok()?.parse().ok()?;
        Self::new(Path::new(&Machine::system("").temp_directory), owner)
    }

    /// None when the folder cannot be made. Then nobody can take a turn.
    fn new(temp: &Path, owner: u32) -> Option<Self> {
        let folder = shared_folder(temp);
        fs::create_dir_all(&folder).ok()?;
        Some(Self {
            lock: folder.join("page.lock"),
            next: folder.join("page.next"),
            owner,
        })
    }

    /// Waits until no other page has the turn and there is room for this one. It holds the lock only when it goes on, so a
    /// page that needs less can go first. However long memory is short, no two pages ever go on together.
    fn wait(
        &self,
        needs: f64,
        room: impl Fn() -> Option<MemoryHeadroom>,
        say: impl Fn(&str),
        pause: impl Fn(),
    ) -> Option<HeldFile> {
        let (mut said, mut looks) = (String::new(), 0);
        loop {
            let held = HeldFile::if_free(&self.lock).ok()?;
            let why = if held.is_none() || self.is_another_next() {
                "another page is at its last step".to_owned()
            } else {
                let short = match room() {
                    Some(MemoryHeadroom::Bytes { remaining, limit })
                        if remaining < needs && needs < limit * MOST_THAT_IS_LEFT =>
                    {
                        Some(format!("it needs {:.0} GB of memory", needs / GIGABYTE))
                    }
                    Some(MemoryHeadroom::Level { is_low: true }) => {
                        Some("memory is short".to_owned())
                    }
                    _ => None,
                };
                looks += 1;
                match short {
                    Some(why) if looks <= MOST_LOOKS => why,
                    still => {
                        if still.is_some() {
                            say("Memory is still short. The page goes on.");
                        } else if !said.is_empty() {
                            say("The page goes on.");
                        }
                        return held;
                    }
                }
            };
            drop(held);
            if why != said {
                say(&format!("The page waits: {why}."));
                said = why;
            }
            if self.next_owner() == Some(self.owner) {
                // It would be too old before a long wait is over.
                self.keep();
            }
            pause();
        }
    }

    fn is_another_next(&self) -> bool {
        let age = fs::metadata(&self.next).and_then(|about| about.modified());
        // A time in the future is as good as now.
        let age = age.map(|written| {
            SystemTime::now()
                .duration_since(written)
                .unwrap_or_default()
        });
        age.is_ok_and(|age| age < LONGEST_BEFORE_STEP)
            && self
                .next_owner()
                .is_some_and(|owner| owner != self.owner && is_alive(owner))
    }

    fn next_owner(&self) -> Option<u32> {
        fs::read_to_string(&self.next).ok()?.parse().ok()
    }

    /// Keeps the turn after this process, until [`Self::give_back`]. A file that cannot be written keeps nothing.
    fn keep(&self) {
        // Without the file the turn is not kept, and another build may take it.
        let _ = fs::write(&self.next, self.owner.to_string());
    }

    fn give_back(&self) {
        if self.next_owner() == Some(self.owner) {
            // One that stays is too old soon.
            let _ = fs::remove_file(&self.next);
        }
    }
}

/// `None` when the system does not say, and then nobody waits for it.
fn room() -> Option<MemoryHeadroom> {
    let source = SystemHostMemory;
    let pressure = MacPressure {
        level: source.pressure_level(),
        free_percent: source.free_percent(),
    };
    memory_headroom(&sample_host_memory(&source, pressure, 0, &NoProcesses, None).ok()?)
}

/// The reading can also say what an app takes. This is none.
struct NoProcesses;

impl AppProcesses for NoProcesses {
    fn list(&self) -> Vec<ProcessMetricsProcess> {
        Vec::new()
    }
}

/// A line that cannot be written is no reason to have no page.
pub fn say(line: &str) {
    if let Some(log) = env::var_os(LOG)
        && let Ok(mut log) = OpenOptions::new().create(true).append(true).open(log)
    {
        // Nobody else hears of the log.
        let _ = writeln!(log, "[page] {line}");
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// Plays the readings one after the other, the last one for good, while another page holds the turn for `taken_for`
    /// looks. Gives what was said. The page always has the turn in the end.
    fn play(readings: &[Option<MemoryHeadroom>], needs: f64, taken_for: usize) -> Vec<String> {
        let temp = tempfile::tempdir().unwrap();
        let turns = Turns::new(temp.path(), std::process::id()).unwrap();
        let other =
            RefCell::new((taken_for > 0).then(|| HeldFile::when_free(&turns.lock).unwrap()));
        let (looks, lines) = (Cell::new(0), RefCell::new(Vec::new()));
        let held = turns.wait(
            needs,
            || readings[looks.get().min(readings.len() - 1)],
            |line| lines.borrow_mut().push(line.to_owned()),
            || {
                looks.set(looks.get() + 1);
                if looks.get() >= taken_for {
                    other.replace(None);
                }
            },
        );
        assert!(looks.get() >= taken_for, "it began beside another page");
        assert!(held.is_some() && HeldFile::if_free(&turns.lock).unwrap().is_none());
        lines.into_inner()
    }

    fn bytes(remaining: f64) -> Option<MemoryHeadroom> {
        let limit = 64.0 * GIGABYTE;
        let remaining = remaining * GIGABYTE;
        Some(MemoryHeadroom::Bytes { remaining, limit })
    }

    const NEEDS: f64 = 14.0 * GIGABYTE;

    #[test]
    fn a_page_begins_at_once_when_there_is_room() {
        for reading in [
            bytes(15.0),
            Some(MemoryHeadroom::Level { is_low: false }),
            None,
        ] {
            assert!(play(&[reading], NEEDS, 0).is_empty(), "{reading:?}");
        }
    }

    #[test]
    fn a_page_waits_for_memory_and_says_so_once() {
        let said = play(&[bytes(3.0), bytes(9.0), bytes(20.0)], NEEDS, 0);
        assert_eq!(
            said,
            [
                "The page waits: it needs 14 GB of memory.",
                "The page goes on."
            ]
        );
        let low = Some(MemoryHeadroom::Level { is_low: true });
        let said = play(&[low, None], NEEDS, 0);
        assert_eq!(
            said,
            ["The page waits: memory is short.", "The page goes on."]
        );
    }

    #[test]
    fn a_page_waits_for_its_turn_however_long_that_takes() {
        let said = play(&[bytes(20.0)], NEEDS, 5000);
        assert_eq!(
            said,
            [
                "The page waits: another page is at its last step.",
                "The page goes on."
            ]
        );
    }

    /// Several pages that wait together run out of patience together, and still go one after the other.
    #[test]
    fn a_page_without_enough_memory_goes_on_in_the_end_and_has_the_turn() {
        for taken_for in [0, 5000] {
            let said = play(&[bytes(3.0)], NEEDS, taken_for);
            assert_eq!(
                said.last().unwrap(),
                "Memory is still short. The page goes on."
            );
        }
    }

    #[test]
    fn a_computer_that_never_has_that_much_does_not_wait() {
        for needs in [100.0, 50.0] {
            assert!(play(&[bytes(3.0)], needs * GIGABYTE, 0).is_empty());
        }
    }

    /// No system gives a process this number.
    const NOBODY: u32 = i32::MAX.cast_unsigned();

    #[test]
    fn a_page_keeps_its_turn_while_dx_links_it() {
        let temp = tempfile::tempdir().unwrap();
        let [own, other] =
            [std::process::id(), NOBODY].map(|owner| Turns::new(temp.path(), owner).unwrap());
        drop(own.wait(NEEDS, || None, |_| (), || ()));
        own.keep();
        assert!(!own.is_another_next() && other.is_another_next());
        other.give_back();
        assert!(
            other.is_another_next(),
            "only the page itself gives it back"
        );
        let looks = Cell::new(0);
        let held = other.wait(
            NEEDS,
            || None,
            |_| (),
            || {
                looks.set(looks.get() + 1);
                if looks.get() == 3 {
                    own.give_back();
                }
            },
        );
        assert!(held.is_some() && looks.get() == 3);
    }

    #[test]
    fn a_page_that_never_came_to_this_step_holds_nobody_for_long() {
        let temp = tempfile::tempdir().unwrap();
        let [own, other] =
            [std::process::id(), NOBODY].map(|owner| Turns::new(temp.path(), owner).unwrap());
        own.keep();
        assert!(other.is_another_next());
        let kept = OpenOptions::new().write(true).open(&own.next).unwrap();
        kept.set_modified(SystemTime::now() - LONGEST_BEFORE_STEP)
            .unwrap();
        assert!(!other.is_another_next());
    }

    #[test]
    fn a_page_that_waits_for_memory_keeps_its_turn() {
        let temp = tempfile::tempdir().unwrap();
        let [own, other] =
            [std::process::id(), NOBODY].map(|owner| Turns::new(temp.path(), owner).unwrap());
        own.keep();
        let looks = Cell::new(0);
        own.wait(
            NEEDS,
            || bytes(if looks.get() == 0 { 3.0 } else { 20.0 }),
            |_| (),
            || {
                looks.set(looks.get() + 1);
                assert!(other.is_another_next(), "the wait is no age of its turn");
            },
        );
        let old = OpenOptions::new().write(true).open(&own.next).unwrap();
        old.set_modified(SystemTime::now() - LONGEST_BEFORE_STEP)
            .unwrap();
        looks.set(0);
        own.wait(
            NEEDS,
            || bytes(if looks.get() == 0 { 3.0 } else { 20.0 }),
            |_| (),
            || looks.set(1),
        );
        assert!(other.is_another_next());
    }

    #[test]
    fn a_turn_ends_with_the_command_it_was_for() {
        let temp = tempfile::tempdir().unwrap();
        let [gone, other] =
            [NOBODY, std::process::id()].map(|owner| Turns::new(temp.path(), owner).unwrap());
        gone.keep();
        assert!(!other.is_another_next());
    }

    #[test]
    fn a_turn_begins_with_the_compile_of_a_page_that_can_be_patched() {
        let words = |line: &str| line.split(' ').map(OsString::from).collect::<Vec<_>>();
        let page = "--crate-name kangentic_app --crate-type bin -Clinker=dx.exe -Csave-temps=true -Clink-dead-code";
        assert!(follows(&words(page)));
        let patch = format!("{page} -Clinker=dx.exe -Crelocation-model=pic");
        assert!(!follows(&words(&patch)), "an edit would wait for a turn");
        let packaged = "--crate-name kangentic_app --crate-type bin -Copt-level=s";
        assert!(!follows(&words(packaged)));
        assert!(!follows(&words(&page.replace("bin", "lib"))));
        assert!(!follows(&words(&page.replace("kangentic_app", "pages"))));
    }

    #[test]
    fn only_a_page_needs_room() {
        let words = |line: &str| line.split(' ').map(OsString::from).collect::<Vec<_>>();
        assert_eq!(page_in(&words("--version")), None);
        let page = words("--target web --out-name app --out-dir there app.wasm");
        assert_eq!(page_in(&page), Some(Path::new("app.wasm")));
        assert_eq!(place_of(&page), Some((Path::new("there"), "app")));
        // The page of the whole app, not optimized.
        let gigabytes = 379_711_247.0 * TIMES_THE_PAGE / GIGABYTE;
        assert!((14.0..15.0).contains(&gigabytes), "{gigabytes}");
    }
}
