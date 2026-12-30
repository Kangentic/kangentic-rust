//! The processes of the app itself, in the place of Electron's `app.getAppMetrics()`: the core, the window's program,
//! the terminals, the two workers, and the browser that the window's program starts.
//!
//! A program that runs from the core's own file counts as the app's. A second copy of the app with a data folder of its
//! own does too, which only a developer has.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use kangentic_diagnostics::process_metrics::AppProcesses;
use kangentic_shared_types::{
    Number, ProcessMetricsProcess, ProcessMetricsProcessCpu, ProcessMetricsProcessMemory,
};
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// The program of the browser that draws the app, on Windows and on Linux. All its processes run from the one file, but for
/// the last one here, which stands between the browser and its pages where Linux needs it to shut them in.
const BROWSER_PROGRAMS: [&str; 3] = ["msedgewebview2", OWN_BROWSER, "chrome-sandbox"];
const OWN_BROWSER: &str = "kangentic-chromium";

/// Remembers the last look, because the use of the processor is counted from there.
#[derive(Default)]
pub struct ProcessesOfTheApp(Mutex<System>);

/// What a process is told by.
struct Row {
    pid: u32,
    parent: Option<u32>,
    program: Option<PathBuf>,
}

impl Row {
    fn is_browser(&self) -> bool {
        let name = self.program.as_deref().and_then(Path::file_stem);
        name.is_some_and(|name| BROWSER_PROGRAMS.iter().any(|program| name == *program))
    }
}

/// The program of a process. Linux tells nobody which file a page of Chromium runs from, because the page is shut in. Its
/// words are open, and begin with the file. They are asked for a browser alone: a program can write anything there.
fn program_of(file: Option<&Path>, words: &[OsString]) -> Option<PathBuf> {
    if let Some(file) = file {
        return Some(file.to_path_buf());
    }
    // Chromium writes the words of a page's process anew, as one text with spaces in it.
    let first = words.first()?.to_str()?;
    let named = Path::new(first.split(" --").next()?);
    // So Chromium starts itself once more, and says what as.
    if named == Path::new("/proc/self/exe") {
        let mut all = words.iter().filter_map(|word| word.to_str());
        let says_what_as = all.any(|word| word.split(' ').any(|one| one.starts_with("--type=")));
        return says_what_as.then(|| PathBuf::from(OWN_BROWSER));
    }
    let name = named.file_stem()?;
    let is_browser = BROWSER_PROGRAMS.iter().any(|program| name == *program);
    is_browser.then(|| named.to_path_buf())
}

/// The app's own of all the processes.
fn of_the_app(rows: &[Row], own_program: &Path) -> HashSet<u32> {
    let mut found: HashSet<u32> = rows
        .iter()
        .filter(|row| row.program.as_deref() == Some(own_program))
        .map(|row| row.pid)
        .collect();
    // A browser starts its helpers itself, so each look finds those of the last one.
    loop {
        let more: Vec<u32> = rows
            .iter()
            .filter(|row| !found.contains(&row.pid) && row.is_browser())
            .filter(|row| row.parent.is_some_and(|parent| found.contains(&parent)))
            .map(|row| row.pid)
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

/// Electron's word for a kind of process, and what names it closer.
fn kind_of(
    is_core: bool,
    program: Option<&str>,
    arguments: &[String],
) -> (&'static str, Option<String>) {
    // Chromium writes the words of a page's process anew on Linux, as one text with spaces in it.
    let value_of = |name: &str| {
        arguments
            .iter()
            .flat_map(|argument| argument.split(' '))
            .find_map(|argument| argument.strip_prefix(name).map(str::to_owned))
    };
    if is_core {
        return ("Browser", None);
    }
    match program {
        Some(program) if BROWSER_PROGRAMS.contains(&program) => {
            match value_of("--type=").as_deref() {
                Some("renderer") => ("Tab", None),
                Some("gpu-process") => ("GPU", None),
                Some("utility") => ("Utility", value_of("--utility-sub-type=")),
                other => ("Utility", Some(other.unwrap_or("browser").to_owned())),
            }
        }
        // A program of the app's own. The window's has no word after its name, or an option.
        _ => {
            let word = arguments.get(1).filter(|word| !word.starts_with('-'));
            (
                "Utility",
                Some(word.map_or("window", String::as_str).to_owned()),
            )
        }
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a size or a time of this computer is far below 2^53"
)]
fn number(count: u64) -> Number {
    Number::new(count as f64)
}

fn entry_of(process: &Process, processors: f64) -> ProcessMetricsProcess {
    let arguments: Vec<String> = process
        .cmd()
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let pid = process.pid().as_u32();
    let program = program_of(process.exe(), process.cmd());
    let program = program.as_deref().and_then(Path::file_stem);
    let program = program.and_then(|name| name.to_str());
    let (kind, name) = kind_of(pid == std::process::id(), program, &arguments);
    let working_set = number(process.memory() / 1024);
    ProcessMetricsProcess {
        pid: pid.into(),
        r#type: kind.to_owned(),
        name,
        cpu: ProcessMetricsProcessCpu {
            percent_cpu_usage: Number::new(f64::from(process.cpu_usage()) / processors),
        },
        memory: ProcessMetricsProcessMemory {
            working_set_size: working_set,
            // The library does not know the highest one.
            peak_working_set_size: working_set,
            private_bytes: cfg!(windows).then(|| number(process.virtual_memory() / 1024)),
        },
        creation_time: Some(number(process.start_time() * 1000)),
    }
}

/// `process.ppid`
#[cfg(feature = "devtools")]
pub fn parent_of_the_core() -> Option<u32> {
    let own = Pid::from_u32(std::process::id());
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[own]),
        false,
        ProcessRefreshKind::nothing(),
    );
    system.process(own)?.parent().map(Pid::as_u32)
}

#[cfg(feature = "devtools")]
impl ProcessesOfTheApp {
    /// The seconds that each process has used since it started, by what it is told by in the original.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a time in milliseconds is far below 2^53"
    )]
    pub fn processor_times(&self) -> indexmap::IndexMap<String, f64> {
        let listed = self.list();
        let system = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let seconds = |entry: &ProcessMetricsProcess| {
            let pid = entry.pid.get();
            let process = system
                .processes()
                .values()
                .find(|process| f64::from(process.pid().as_u32()) == pid)?;
            Some(process.accumulated_cpu_time() as f64 / 1000.0)
        };
        let named = listed.iter().filter_map(|entry| {
            let name = entry.name.clone().unwrap_or_else(|| entry.pid.to_string());
            Some((format!("{}:{name}", entry.r#type), seconds(entry)?))
        });
        named.collect()
    }
}

/// `program_of` needs the words of each process whose file Linux tells nobody. A page writes its own anew, so they are read each time.
#[cfg(target_os = "linux")]
fn read_words_of_no_file(system: &mut System) {
    let all = system.processes().values();
    let of_no_file = all.filter(|one| one.exe().is_none() && one.thread_kind().is_none());
    let of_no_file: Vec<Pid> = of_no_file.map(Process::pid).collect();
    let words = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&of_no_file), false, words);
}

impl AppProcesses for ProcessesOfTheApp {
    fn list(&self) -> Vec<ProcessMetricsProcess> {
        let mut system = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // First which there are, and then the numbers of the app's own alone.
        let names = ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet);
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, names);
        #[cfg(target_os = "linux")]
        read_words_of_no_file(&mut system);
        let rows: Vec<Row> = system
            .processes()
            .values()
            .filter(|process| process.thread_kind().is_none())
            .map(|process| Row {
                pid: process.pid().as_u32(),
                parent: process.parent().map(Pid::as_u32),
                program: program_of(process.exe(), process.cmd()),
            })
            .collect();
        // Behind a link `current_exe` spells the path in another way than the list does.
        let own_row = rows.iter().find(|row| row.pid == std::process::id());
        let listed = own_row.and_then(|row| row.program.clone());
        let Some(own_program) = listed.or_else(|| std::env::current_exe().ok()) else {
            return Vec::new();
        };
        let mut own: Vec<Pid> = of_the_app(&rows, &own_program)
            .into_iter()
            .map(Pid::from_u32)
            .collect();
        own.sort_unstable();
        let numbers = ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_cmd(UpdateKind::OnlyIfNotSet);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&own), false, numbers);
        let processors = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let processors = number(processors as u64).get();
        own.iter()
            .filter_map(|pid| system.process(*pid))
            .map(|process| entry_of(process, processors))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pid: u32, parent: u32, program: &str) -> Row {
        Row {
            pid,
            parent: Some(parent),
            program: Some(PathBuf::from(program)),
        }
    }

    #[test]
    fn a_browser_counts_only_below_the_app() {
        let rows = [
            row(9, 8, "msedgewebview2.exe"),
            row(8, 2, "msedgewebview2.exe"),
            row(1, 0, "app/kangentic.exe"),
            row(2, 0, "app/kangentic.exe"),
            row(3, 1, "bash.exe"),
            row(4, 3, "msedgewebview2.exe"),
            row(5, 0, "msedgewebview2.exe"),
            row(6, 0, "other/kangentic.exe"),
        ];
        let found = of_the_app(&rows, Path::new("app/kangentic.exe"));
        assert_eq!(found, HashSet::from([1, 2, 8, 9]));
    }

    // runs-here: it only compares texts.
    #[test]
    fn a_page_that_is_shut_in_is_known_by_its_words() {
        let program = |file: Option<&str>, words: &[&str]| {
            let words: Vec<OsString> = words.iter().map(OsString::from).collect();
            program_of(file.map(Path::new), &words)
        };
        let browser = Some(PathBuf::from("/my app/kangentic-chromium"));
        let of_page = "/my app/kangentic-chromium --type=renderer --lang=en";
        assert_eq!(program(None, &[of_page]), browser);
        assert_eq!(
            program(None, &["/my app/kangentic-chromium", "--type=zygote"]),
            browser
        );
        // The file counts where it is known, and no other program can name itself the app.
        assert_eq!(
            program(Some("/bin/one"), &[of_page]),
            Some(PathBuf::from("/bin/one"))
        );
        assert_eq!(program(None, &["/usr/bin/kangentic-app"]), None);
        let itself = Some(PathBuf::from("kangentic-chromium"));
        assert_eq!(program(None, &["/proc/self/exe --type=renderer"]), itself);
        assert_eq!(program(None, &["/proc/self/exe", "--type=zygote"]), itself);
        assert_eq!(program(None, &["/proc/self/exe", "--help"]), None);
        assert_eq!(program(None, &[]), None);

        let page = Row {
            program: browser,
            ..row(4, 3, "")
        };
        let rows = [
            row(1, 0, "/bin/app"),
            row(2, 1, "/lib/kangentic-chromium"),
            row(3, 2, "/lib/chrome-sandbox"),
            page,
        ];
        let found = of_the_app(&rows, Path::new("/bin/app"));
        assert_eq!(found, HashSet::from([1, 2, 3, 4]));
    }

    // runs-here: it only compares texts.
    #[test]
    fn each_kind_has_the_word_of_electron() {
        let kind = |program: &str, arguments: &[&str]| {
            let arguments: Vec<String> = arguments
                .iter()
                .map(|&argument| argument.to_owned())
                .collect();
            kind_of(false, Some(program), &arguments)
        };
        assert_eq!(kind_of(true, Some("app"), &[]), ("Browser", None));
        for browser in BROWSER_PROGRAMS {
            assert_eq!(kind(browser, &["x", "--type=renderer"]), ("Tab", None));
            assert_eq!(
                kind(browser, &["/my app/x --type=renderer --lang=en"]),
                ("Tab", None)
            );
            assert_eq!(kind(browser, &["x", "--type=gpu-process"]), ("GPU", None));
            let network = kind(
                browser,
                &["x", "--type=utility", "--utility-sub-type=network"],
            );
            assert_eq!(network, ("Utility", Some("network".to_owned())));
            assert_eq!(
                kind(browser, &["x"]),
                ("Utility", Some("browser".to_owned()))
            );
        }
        assert_eq!(
            kind("app", &["app", "terminals"]).1.as_deref(),
            Some("terminals")
        );
        assert_eq!(
            kind("app", &["app", "--unfocused"]).1.as_deref(),
            Some("window")
        );
    }

    // runs-here: it only reads which processes there are.
    #[test]
    fn this_program_is_in_its_own_list() {
        let listed = ProcessesOfTheApp::default().list();
        let own = listed
            .iter()
            .find(|process| process.pid.get() == f64::from(std::process::id()))
            .unwrap();
        assert_eq!(own.r#type, "Browser");
        assert!(own.memory.working_set_size.get() > 0.0);
        assert_eq!(own.memory.private_bytes.is_some(), cfg!(windows));
    }
}
