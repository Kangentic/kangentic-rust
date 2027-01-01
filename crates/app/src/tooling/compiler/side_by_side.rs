//! Compiles the crates that use an edited one side by side.
//!
//! After a logic edit `dx` 0.7.10 asks for the edited crate and then, one after the other, for each crate that uses it. For an
//! edit in `ui-board` that is 13 more. So the first call compiles all that `dx` will ask for, several at once, and
//! the calls after it find theirs done. As with Cargo, a crate begins when what it uses has its metadata.

use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::SystemTime;

use serde::Deserialize;

use super::Repeat;
use super::unseen::Unseen;
use crate::tooling::left_out;
use kangentic_run_guard::held_file::HeldFile;

/// More would take the processors from whatever else builds on the computer.
const AT_ONCE: usize = 4;

/// What `dx` keeps of the environment for its own calls. It hands none of these on.
const NOT_HANDED_ON: [&str; 5] = [
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTC_WRAPPER",
    "DX_RUSTC",
    "CARGO_MAKEFLAGS",
    "MAKEFLAGS",
];

/// The arguments of one crate, as `dx` wrote them down in its first build.
#[derive(Deserialize)]
struct Kept {
    args: Vec<String>,
    envs: Vec<(String, String)>,
}

pub struct Library {
    pub repeat: Repeat,
    pub arguments: Vec<OsString>,
    /// `None` is the environment of this process.
    environment: Option<Vec<(String, String)>>,
}

impl Library {
    pub fn from_dx(repeat: Repeat, arguments: Vec<OsString>) -> Self {
        Self {
            repeat,
            arguments,
            environment: None,
        }
    }

    /// With the same words as `dx` will ask for it, because a done compile is known by them.
    fn kept(kept: Kept) -> Option<Self> {
        let mut arguments: Vec<OsString> = Vec::with_capacity(kept.args.len());
        let mut words = kept.args.into_iter().skip(1).peekable();
        while let Some(word) = words.next() {
            if word == "-C" && words.peek().is_some_and(|next| next.starts_with("linker=")) {
                words.next();
            } else if !word.starts_with("-Clinker=") {
                arguments.push(word.into());
            }
        }
        arguments.push("-Crelocation-model=pic".into());
        let mut environment = kept.envs;
        environment.retain(|(name, _)| {
            !NOT_HANDED_ON.contains(&name.as_str()) && !name.starts_with("DX_LINK")
        });
        Some(Self {
            repeat: Repeat::from_arguments(&arguments)?,
            arguments,
            environment: Some(environment),
        })
    }

    fn uses(&self, other: &Self) -> bool {
        self.repeat
            .libraries
            .contains(&other.repeat.output("rmeta"))
    }
}

/// Runs the compiler to its end and answers its exit code. Of a crate `dx` has not asked for yet nothing is shown. If it
/// fails, `dx` asks for it next, and gets the reason then.
fn compile_library(library: &Library, real: &Path, has_metadata: &dyn Fn()) -> Option<i32> {
    let started = SystemTime::now();
    let mut command = Command::new(real);
    command.args(&library.arguments).stderr(Stdio::piped());
    if let Some(environment) = &library.environment {
        command.env_clear().envs(environment.iter().cloned());
        command.stdout(Stdio::null());
    }
    let mut child = command
        .spawn()
        .inspect_err(|error| {
            // `eprintln!` would panic when nobody reads this any more.
            let _ = writeln!(io::stderr(), "{} did not start: {error}", real.display());
        })
        .ok()?;
    for line in child
        .stderr
        .take()
        .into_iter()
        .flat_map(|stderr| BufReader::new(stderr).lines())
        .map_while(Result::ok)
    {
        if is_metadata(&line) {
            has_metadata();
        }
        if library.environment.is_none() {
            // `eprintln!` panics when `dx` is gone.
            let _ = writeln!(io::stderr(), "{line}");
        }
    }
    let status = child.wait().ok()?;
    if status.success() {
        library.repeat.remember(started);
    }
    status.code()
}

/// The compiler says each file it has written, in a line of JSON.
fn is_metadata(line: &str) -> bool {
    #[derive(Deserialize)]
    struct Written {
        emit: String,
    }
    line.contains("\"emit\"")
        && serde_json::from_str::<Written>(line).is_ok_and(|written| written.emit == "metadata")
}

/// Every library of the page whose arguments `dx` keeps in `folder`.
fn kept_in(folder: &Path) -> Vec<Library> {
    let files = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok);
    files.filter_map(|file| kept_at(&file.path())).collect()
}

fn kept_at(file: &Path) -> Option<Library> {
    let name = file.file_name()?.to_str()?.strip_suffix(left_out::ENDING)?;
    // `dx` compiles the page's own crate in another way.
    if file.with_file_name(format!("{name}.bin.json")).exists() {
        return None;
    }
    let text = fs::read_to_string(file).ok()?;
    if text.contains(left_out::MARK) {
        return None;
    }
    Library::kept(serde_json::from_str(&text).ok()?)
}

/// The asked one first, and then each that uses it or one that uses it.
fn with_all_that_use_it(asked: Library, mut others: Vec<Library>) -> Vec<Library> {
    let mut found = vec![asked];
    let mut looked_at = 0;
    while let Some(used) = found.get(looked_at) {
        let is_used =
            |other: &mut Library| other.uses(used) && other.repeat.stem != used.repeat.stem;
        let users: Vec<Library> = others.extract_if(.., is_used).collect();
        found.extend(users);
        looked_at += 1;
    }
    found
}

/// Compiles the asked crate and what uses it, and answers the exit code of the asked one.
pub fn run(asked: Library, live_folder: &Path, real: &Path) -> Option<i32> {
    let started = SystemTime::now();
    if let Some(unseen) = Unseen::edit_of(&asked.repeat) {
        let code = compile_library(&asked, real, &|| {});
        // With another save meanwhile it is not known what others see of that one.
        let is_whole = || asked.repeat.inputs_before(started).is_some();
        if code != Some(0) || (is_whole() && unseen.put_back(&asked.repeat).is_ok()) {
            return code;
        }
    }
    let folder = left_out::kept_folder(live_folder);
    let others = folder.map(|folder| kept_in(&folder)).unwrap_or_default();
    let compiles = with_all_that_use_it(asked, others);
    let uses: Vec<Vec<usize>> = compiles
        .iter()
        .map(|one| {
            let used = compiles.iter().enumerate();
            used.filter(|(_, other)| one.uses(other))
                .map(|(at, _)| at)
                .collect()
        })
        .collect();
    // A crate that was saved again meanwhile is asked for again, and all that use it with it.
    let is_wanted = || compiles[0].repeat.inputs_before(started).is_some();
    let codes = in_order(&uses, AT_ONCE, is_wanted, |at, has_metadata| {
        compile_library(&compiles[at], real, has_metadata)
    });
    codes[0]
}

enum Said {
    HasMetadata(usize),
    Ended(usize, Option<i32>),
}

/// Says that a compile has ended, also when its thread panics. Else the wait for it would last for good.
struct Ending {
    says: mpsc::Sender<Said>,
    at: usize,
    code: Option<i32>,
}

impl Drop for Ending {
    fn drop(&mut self) {
        let _ = self.says.send(Said::Ended(self.at, self.code));
    }
}

/// Runs `compile` for each place in `uses`, at most `at_once` at a time and none before those it uses have their metadata.
/// Begins no more after one that failed. Answers the exit code of each one that ended.
fn in_order(
    uses: &[Vec<usize>],
    at_once: usize,
    is_wanted: impl Fn() -> bool,
    compile: impl Fn(usize, &dyn Fn()) -> Option<i32> + Sync,
) -> Vec<Option<i32>> {
    let mut codes = vec![None; uses.len()];
    let mut has_begun = vec![false; uses.len()];
    let mut can_be_used = vec![false; uses.len()];
    let (mut busy, mut goes_on) = (0, true);
    let (says, heard) = mpsc::channel();
    thread::scope(|scope| {
        loop {
            for at in 0..uses.len() {
                let is_next = !has_begun[at] && uses[at].iter().all(|used| can_be_used[*used]);
                if !is_next || busy == at_once || !goes_on {
                    continue;
                }
                // The asked one always runs. The others are work ahead.
                if at > 0 && !is_wanted() {
                    goes_on = false;
                    continue;
                }
                has_begun[at] = true;
                busy += 1;
                let (says, compile) = (says.clone(), &compile);
                scope.spawn(move || {
                    let mut ending = Ending {
                        says,
                        at,
                        code: None,
                    };
                    let code = compile(at, &|| {
                        let _ = ending.says.send(Said::HasMetadata(at));
                    });
                    ending.code = code;
                });
            }
            if busy == 0 {
                break;
            }
            match heard.recv() {
                Ok(Said::HasMetadata(at)) => can_be_used[at] = true,
                Ok(Said::Ended(at, code)) => {
                    busy -= 1;
                    codes[at] = code;
                    can_be_used[at] = code == Some(0);
                    goes_on &= code == Some(0);
                }
                Err(mpsc::RecvError) => break,
            }
        }
    });
    codes
}

/// Held while one call compiles. `dx` begins the next patch while the compiles of the last one still run, and two at once would
/// write the same files. Without a lock there it goes on alone, because no page at all is worse.
pub fn turn(live_folder: &Path) -> Option<HeldFile> {
    let turn = HeldFile::when_free(&live_folder.join("compiling"));
    turn.inspect_err(|error| {
        // `eprintln!` would panic when nobody reads this any more.
        let _ = writeln!(
            io::stderr(),
            "two compiles can meet, because there is no lock: {error}"
        );
    })
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn words(name: &str, uses: &[&str]) -> Vec<String> {
        let mut words = vec![
            "rustc",
            "--crate-name",
            name,
            "--crate-type",
            "lib",
            "--out-dir",
            "out",
        ];
        let ending = format!("extra-filename=-{name}");
        words.extend(["-C", &ending]);
        let uses: Vec<String> = uses
            .iter()
            .map(|used| {
                format!(
                    "{used}={}",
                    Path::new("out")
                        .join(format!("lib{used}-{used}.rmeta"))
                        .display()
                )
            })
            .collect();
        for used in &uses {
            words.extend(["--extern", used]);
        }
        words.into_iter().map(str::to_owned).collect()
    }

    fn keep(folder: &Path, name: &str, uses: &[&str]) {
        let text = serde_json::json!({ "args": words(name, uses), "envs": [["DX_LINK", "1"], ["PATH", "here"]] });
        fs::write(folder.join(format!("{name}.lib.json")), text.to_string()).unwrap();
    }

    fn edited_crate(name: &str) -> Library {
        let arguments: Vec<OsString> = words(name, &[])
            .into_iter()
            .skip(1)
            .map(OsString::from)
            .collect();
        Library::from_dx(Repeat::from_arguments(&arguments).unwrap(), arguments)
    }

    fn crate_names(compiles: &[Library]) -> Vec<String> {
        let name = |one: &Library| {
            one.repeat
                .stem
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        compiles.iter().map(name).collect()
    }

    #[test]
    fn finds_all_that_use_the_edited_crate_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        keep(folder.path(), "kit", &[]);
        keep(folder.path(), "board", &["kit"]);
        keep(folder.path(), "sidebar", &["board", "kit"]);
        keep(folder.path(), "windows", &["sidebar"]);
        keep(folder.path(), "settings", &["kit"]);
        // The page itself, and an empty crate that is not in it.
        keep(folder.path(), "app", &["board"]);
        fs::write(folder.path().join("app.bin.json"), "{}").unwrap();
        fs::write(
            folder.path().join("other.lib.json"),
            format!(r#"{{ "args": ["{}"] }}"#, left_out::MARK),
        )
        .unwrap();

        let compiles = with_all_that_use_it(edited_crate("board"), kept_in(folder.path()));
        assert_eq!(
            crate_names(&compiles),
            ["board-board", "sidebar-sidebar", "windows-windows"]
        );
    }

    #[test]
    fn asks_with_the_words_of_dx() {
        let mut args = words("board", &["kit"]);
        args.extend(["-C", "linker=dx", "-Clinker=dx", "-C", "opt-level=0"].map(str::to_owned));
        let envs = [
            ("DX_LINK_TRIPLE", "a"),
            ("RUSTC_WRAPPER", "b"),
            ("PATH", "c"),
        ];
        let envs = envs
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .to_vec();
        let compile = Library::kept(Kept {
            args: args.clone(),
            envs,
        })
        .unwrap();
        let mut expected = args[1..args.len() - 5].to_vec();
        expected.extend(["-C", "opt-level=0", "-Crelocation-model=pic"].map(str::to_owned));
        assert_eq!(
            compile.arguments,
            expected.into_iter().map(OsString::from).collect::<Vec<_>>()
        );
        assert_eq!(
            compile.environment,
            Some(vec![("PATH".to_owned(), "c".to_owned())])
        );
    }

    // runs-here: what it runs is a closure of the test. It starts threads and no process.
    #[test]
    fn begins_with_the_metadata_of_what_it_uses_and_keeps_to_its_number() {
        // 1 to 5 use 0, and 6 uses all of them.
        let uses: Vec<Vec<usize>> = std::iter::once(vec![])
            .chain((1..6).map(|_| vec![0]))
            .chain([vec![1, 2, 3, 4, 5]])
            .collect();
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let begun = Mutex::new(Vec::new());
        let (first_ends, first_may_end) = mpsc::channel::<()>();
        let first_may_end = Mutex::new(first_may_end);
        let codes = in_order(
            &uses,
            3,
            || true,
            |at, has_metadata| {
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                begun.lock().unwrap().push(at);
                has_metadata();
                if at == 0 {
                    // Ends only after one that uses it has begun.
                    first_may_end.lock().unwrap().recv().unwrap();
                } else {
                    let _ = first_ends.send(());
                }
                now.fetch_sub(1, Ordering::SeqCst);
                Some(0)
            },
        );
        assert_eq!(codes, vec![Some(0); 7]);
        assert!(most.load(Ordering::SeqCst) <= 3);
        let begun = begun.into_inner().unwrap();
        assert_eq!((begun[0], begun[6]), (0, 6));
    }

    // runs-here: what it runs is a closure of the test. It starts threads and no process.
    #[test]
    fn begins_nothing_after_a_failure_or_a_newer_edit() {
        let uses = [vec![], vec![0], vec![1]];
        let codes = in_order(&uses, 4, || true, |at, _| Some(i32::from(at == 1)));
        assert_eq!(codes, [Some(0), Some(1), None]);
        let codes = in_order(&uses, 4, || false, |_, _| Some(0));
        assert_eq!(codes, [Some(0), None, None]);
    }

    // runs-here: what it runs is a closure of the test. It starts threads and no process.
    #[test]
    fn a_compile_that_panics_is_not_waited_for() {
        let (says, heard) = mpsc::channel();
        thread::spawn(move || {
            let _ = std::panic::catch_unwind(|| {
                in_order(
                    &[vec![], vec![0]],
                    4,
                    || true,
                    |_, _| panic!("a closed pipe"),
                )
            });
            says.send(()).unwrap();
        });
        heard
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap();
    }

    #[test]
    fn hears_when_the_metadata_is_written() {
        assert!(is_metadata(
            r#"{"$message_type":"artifact","artifact":"libone.rmeta","emit":"metadata"}"#
        ));
        assert!(!is_metadata(
            r#"{"$message_type":"artifact","artifact":"libone.rlib","emit":"link"}"#
        ));
        assert!(!is_metadata(r#"warning: "emit" in a text"#));
    }
}
