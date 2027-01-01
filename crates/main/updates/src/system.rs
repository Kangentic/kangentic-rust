//! The real computer. Nothing is decided here but where a program lies.

use std::ffi::OsString;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_core_link::start_detached;

use crate::download::is_busy;
use crate::install::{Ended, NoSigner, Programs};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use self::linux as platform;
#[cfg(target_os = "macos")]
use self::mac as platform;
#[cfg(windows)]
use self::windows as platform;

/// Whether the user may write into a folder.
#[must_use]
pub fn can_write(folder: &Path) -> bool {
    platform::can_write(folder)
}

/// The version of the system's kernel, which is what a release names as the oldest one it runs on.
#[must_use]
pub fn kernel_version() -> String {
    let version = sysinfo::System::kernel_version().unwrap_or_default();
    in_three_parts(version, cfg!(windows))
}

/// Windows gives the number of its build alone.
fn in_three_parts(version: String, is_build: bool) -> String {
    if is_build {
        format!("10.0.{version}")
    } else {
        version
    }
}

/// How often a program is asked whether it has ended.
const LOOKS_EVERY: Duration = Duration::from_millis(20);

/// The processor of this computer, as Rust calls it. A program for Intel can run on a Mac that has another one, and the
/// update is for that one.
#[must_use]
pub fn processor() -> &'static str {
    if platform::is_translated() {
        "aarch64"
    } else {
        std::env::consts::ARCH
    }
}

/// See the module.
#[derive(Debug, Clone, Copy, Default)]
pub struct InstallPrograms;

impl Programs for InstallPrograms {
    fn run(&self, name: &str, arguments: &[String]) -> io::Result<Ended> {
        let program = found(name, &search_path()).ok_or(io::ErrorKind::NotFound)?;
        let ended = Command::new(program)
            .args(arguments)
            .env("PATH", joined(&search_path()))
            .stdin(Stdio::null())
            .output()?;
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        Ok(Ended {
            code: ended.status.code(),
            output: text(&ended.stdout),
            errors: text(&ended.stderr),
        })
    }

    fn run_within(&self, name: &str, arguments: &[String], limit: Duration) -> io::Result<Ended> {
        let program = found(name, &search_path()).ok_or(io::ErrorKind::NotFound)?;
        let mut child = Command::new(program)
            .args(arguments)
            .env("PATH", joined(&search_path()))
            // A full disk is known by the words of a program.
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let errors = child.stderr.take();
        // On a thread of its own, because a program waits once nobody reads what it prints.
        let errors = thread::spawn(move || {
            let mut text = Vec::new();
            // What was read until then still says something.
            let _ = errors.map(|mut errors| errors.read_to_end(&mut text));
            String::from_utf8_lossy(&text).into_owned()
        });
        let started = Instant::now();
        let ended = loop {
            if let Some(ended) = child.try_wait()? {
                break ended;
            }
            if started.elapsed() >= limit {
                child.kill()?;
                child.wait()?;
                return Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(LOOKS_EVERY);
        };
        Ok(Ended {
            code: ended.code(),
            output: String::new(),
            // It reads, and cannot panic.
            errors: errors.join().unwrap_or_default(),
        })
    }

    fn free_space(&self, folder: &Path) -> Option<u64> {
        platform::free_space(folder)
    }

    fn glibc(&self) -> Option<String> {
        platform::glibc()
    }

    fn can_start(&self, program: &Path) -> bool {
        platform::is_program(program)
    }

    fn start(&self, program: &Path, arguments: &[String]) -> io::Result<u32> {
        // Not in a folder that the installer replaces.
        let mut command = Command::new(program);
        command.args(arguments).current_dir(std::env::temp_dir());
        let started = start_detached(&mut command)?;
        if !started.free_of_job {
            tracing::warn!("[UPDATER] The installer may end with the app");
        }
        Ok(started.pid)
    }

    fn is_running(&self, process: u32) -> bool {
        is_process_alive(&SystemProcesses, process)
    }

    fn is_held(&self, file: &Path) -> bool {
        let opened = std::fs::OpenOptions::new().write(true).open(file);
        opened.is_err_and(|error| is_busy(&error))
    }

    fn has(&self, name: &str) -> bool {
        found(name, &search_path()).is_some()
    }

    fn signer_of(&self, program: &Path) -> Result<String, NoSigner> {
        platform::signer_of(program)
    }

    fn can_write(&self, folder: &Path) -> bool {
        can_write(folder)
    }

    fn is_read_only(&self, place: &Path) -> bool {
        platform::is_read_only(place)
    }

    fn user(&self) -> u32 {
        platform::user()
    }

    fn variable(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn running_programs(&self) -> io::Result<Vec<PathBuf>> {
        running_programs()
    }
}

/// Linux alone asks for it, and has it below `/proc`.
fn running_programs() -> io::Result<Vec<PathBuf>> {
    let mut programs = Vec::new();
    for process in std::fs::read_dir("/proc")? {
        let process = process?;
        let name = process.file_name();
        let is_process = name.as_encoded_bytes().iter().all(u8::is_ascii_digit);
        // One of somebody else, one that has ended, or a page of the browser that is shut in. The program around that page can be
        // read, and lies in the same folder.
        if is_process && let Ok(program) = std::fs::read_link(process.path().join("exe")) {
            programs.push(program);
        }
    }
    Ok(programs)
}

/// The folders of `PATH`. One that depends on the folder of the app could hold another program under a known name.
fn search_path() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|folder| folder.is_absolute())
        .collect()
}

fn joined(folders: &[PathBuf]) -> OsString {
    // It fails only for a folder with the sign between two in its name, and none of these has it.
    std::env::join_paths(folders).unwrap_or_default()
}

/// A name with a path in it is that program.
fn found(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    if Path::new(name).is_absolute() {
        return Some(PathBuf::from(name));
    }
    let mut places = folders.iter().map(|folder| folder.join(name));
    places.find(|place| platform::is_program(place))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_looked_for_in_whole_folders_alone() {
        assert!(search_path().iter().all(|folder| folder.is_absolute()));
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("one");
        std::fs::write(&program, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let folders = [folder.path().to_owned()];
            assert_eq!(found("one", &folders), None, "nobody may run it");
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let folders = [folder.path().join("none"), folder.path().to_owned()];
        assert_eq!(found("one", &folders), Some(program.clone()));
        assert_eq!(found("two", &folders), None);
        assert_eq!(found(&program.to_string_lossy(), &[]), Some(program));
    }

    #[test]
    // runs-here: it asks what may be written, and starts nothing.
    fn a_folder_of_the_user_can_be_written_and_a_missing_one_cannot() {
        let folder = tempfile::tempdir().unwrap();
        assert!(can_write(folder.path()));
        assert!(!can_write(&folder.path().join("none")));
        assert!(!InstallPrograms.is_read_only(folder.path()));
    }

    /// A program of the system that only prints, and the words it needs for that.
    fn prints(text: &str) -> (&'static str, Vec<String>) {
        if cfg!(windows) {
            ("cmd.exe", vec!["/c".to_owned(), format!("echo {text}")])
        } else {
            ("sh", vec!["-c".to_owned(), format!("echo '{text}'")])
        }
    }

    // runs-here: a shell of the system prints one word, and ends by itself.
    #[test]
    fn a_program_of_the_system_runs_to_its_end_and_a_missing_one_is_told() {
        let (shell, words) = prints("hello");
        assert!(InstallPrograms.has(shell));
        let ended = InstallPrograms.run(shell, &words).unwrap();
        assert_eq!((ended.code, ended.output.trim()), (Some(0), "hello"));
        assert_eq!(ended.errors, "");
        assert!(!InstallPrograms.has("no-program-has-this-name"));
        let missing = InstallPrograms.run("no-program-has-this-name", &[]);
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    // runs-here: a shell of the system prints one word as an error, and ends by itself.
    #[test]
    fn a_program_with_a_limit_says_how_it_ended_and_what_went_wrong() {
        let limit = Duration::from_secs(60);
        let (shell, words) = if cfg!(windows) {
            ("cmd.exe", ["/c", "echo no room>&2& exit 3"])
        } else {
            ("sh", ["-c", "echo \"$LC_ALL room\" >&2; exit 3"])
        };
        let ended = InstallPrograms.run_within(shell, &words.map(str::to_owned), limit);
        let ended = ended.unwrap();
        let said = if cfg!(windows) { "no room" } else { "C room" };
        assert_eq!((ended.code, ended.errors.trim()), (Some(3), said));
        let missing = InstallPrograms.run_within("no-program-has-this-name", &[], limit);
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "needs the VM"]
    fn a_program_that_never_ends_is_ended_after_its_time() {
        let started = Instant::now();
        let limit = Duration::from_millis(100);
        let ended = InstallPrograms.run_within("sleep", &["600".to_owned()], limit);
        assert_eq!(ended.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(60));
    }

    // runs-here: it asks how much room there is, and starts nothing.
    #[test]
    fn a_disk_says_how_much_room_it_has() {
        let folder = tempfile::tempdir().unwrap();
        let free = InstallPrograms.free_space(folder.path());
        assert_eq!(free.is_some_and(|free| free > 0), cfg!(unix));
        let missing = InstallPrograms.free_space(&folder.path().join("none"));
        assert_eq!(missing, None);
    }

    // runs-here: it asks whether this program could be started, and starts nothing.
    #[test]
    fn a_program_can_start_and_a_folder_cannot() {
        let own = std::env::current_exe().unwrap();
        assert!(InstallPrograms.can_start(&own));
        assert!(!InstallPrograms.can_start(own.parent().unwrap()));
    }

    // runs-here: it asks the C library for its version, and starts nothing.
    #[test]
    fn this_linux_says_which_c_library_it_has() {
        let version = InstallPrograms.glibc();
        if cfg!(all(target_os = "linux", target_env = "gnu")) {
            let version = version.unwrap();
            let (major, minor) = version.split_once('.').unwrap();
            assert!(major.parse::<u32>().is_ok(), "{version}");
            assert!(minor.starts_with(|first: char| first.is_ascii_digit()));
        } else {
            assert_eq!(version, None);
        }
    }

    // runs-here: a shell of the system writes one file, and ends by itself.
    #[test]
    fn an_installer_goes_on_by_itself() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("done");
        let (shell, mut words) = prints("done");
        let last = words.last_mut().unwrap();
        *last = if cfg!(windows) {
            // Without quotes, which this shell and Rust write in two ways. So each character that means something to the shell gets
            // its sign, a space too.
            let place = file.display().to_string();
            let quoted = place
                .replace('^', "^^")
                .replace('&', "^&")
                .replace(' ', "^ ");
            format!("{last}>{quoted}")
        } else {
            format!("{last} > '{}'", file.display())
        };
        let shell = found(shell, &search_path()).unwrap();
        InstallPrograms.start(&shell, &words).unwrap();
        for _ in 0..1000 {
            if std::fs::read_to_string(&file).is_ok_and(|text| text.trim() == "done") {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("it wrote nothing");
    }

    // runs-here: it asks the system about a file and a variable, and starts nothing.
    #[test]
    fn the_computer_says_who_uses_it_and_who_signed_a_program() {
        let folder = tempfile::tempdir().unwrap();
        assert!(InstallPrograms.can_write(folder.path()));
        let nobodys = folder.path().join("program");
        std::fs::write(&nobodys, "text").unwrap();
        assert!(InstallPrograms.signer_of(&nobodys).is_err());
        let path = InstallPrograms.variable("PATH").unwrap();
        assert!(!path.is_empty());
        assert_eq!(InstallPrograms.variable("NO_VARIABLE_HAS_THIS_NAME"), None);
        assert_eq!(InstallPrograms.user(), platform::user());
    }

    // runs-here: it asks whether this test runs, and holds a file of its own.
    #[test]
    fn an_installer_that_runs_is_seen_by_its_process_and_by_its_file() {
        assert!(InstallPrograms.is_running(std::process::id()));
        assert!(!InstallPrograms.is_running(0));
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("setup.exe");
        assert!(!InstallPrograms.is_held(&file), "there is none");
        std::fs::write(&file, "text").unwrap();
        assert!(!InstallPrograms.is_held(&file));
        assert_eq!(std::fs::read(&file).unwrap(), b"text");
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            // Windows holds a program that runs in this way: others may read it, and nobody may write.
            const SHARES_READING: u32 = 1;
            let mut options = std::fs::OpenOptions::new();
            let held = options.read(true).share_mode(SHARES_READING).open(&file);
            assert!(held.is_ok() && InstallPrograms.is_held(&file));
        }
    }

    // runs-here: it reads which programs run, and ends none.
    #[cfg(target_os = "linux")]
    #[test]
    fn this_program_is_among_those_that_run() {
        let own = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert!(InstallPrograms.running_programs().unwrap().contains(&own));
    }

    #[test]
    fn the_kernel_has_a_version_that_can_be_compared() {
        let version = kernel_version();
        assert!(version.split('.').count() >= 3, "{version}");
        assert_eq!(in_three_parts("26100".to_owned(), true), "10.0.26100");
        assert_eq!(in_three_parts("6.8.0-1".to_owned(), false), "6.8.0-1");
        assert!(["x86_64", "aarch64"].contains(&processor()));
    }
}
