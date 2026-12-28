//! The program under the name `rustc`, as the live command puts it in front of the real one.
//!
//! For each logic edit `dx` compiles every crate that changed since it started, whether the last edit
//! touched it or not. That is 2.5 s for a large screen crate. This passes every call on, and skips a
//! repeat whose sources, libraries and arguments are the ones of the last time. It compiles the others
//! `side_by_side`, and writes down what `left_out` says.

mod side_by_side;

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::left_out;
use crate::page_step;
use side_by_side::Library;

/// Holds the path of the real compiler.
pub const REAL: &str = "KANGENTIC_LIVE_RUSTC";

/// The program's file name while it stands in for the compiler.
pub const NAME: &str = if cfg!(windows) { "rustc.exe" } else { "rustc" };

pub fn is_called_as_compiler() -> bool {
    env::var_os(REAL).is_some() && env::current_exe().is_ok_and(|program| program.ends_with(NAME))
}

pub fn run() -> ExitCode {
    let arguments: Vec<OsString> = env::args_os().skip(1).collect();
    let live_folder = live_folder();
    if let Some(Err(error)) = live_folder
        .as_deref()
        .map(|folder| left_out::write_down(&arguments, folder))
    {
        eprintln!("some logic edits will not show, because a file could not be written: {error}");
    }
    // Cargo hands every compiler it starts a job server, and decides itself what is out of date.
    let from_cargo = env::var_os("CARGO_MAKEFLAGS").is_some();
    let repeat = Repeat::from_arguments(&arguments).filter(|_| !from_cargo);
    let real = PathBuf::from(env::var_os(REAL).unwrap_or_default());
    let code = match (repeat, live_folder) {
        (Some(repeat), Some(live_folder)) => {
            let _turn = side_by_side::turn(&live_folder);
            if repeat.is_done() {
                return ExitCode::SUCCESS;
            }
            side_by_side::run(Library::from_dx(repeat, arguments), &live_folder, &real)
        }
        _ => {
            let code = pass_on(&real, &arguments);
            if from_cargo && code == Some(0) && page_step::follows(&arguments) {
                page_step::begin_turn();
            }
            code
        }
    };
    let code = code.and_then(|code| u8::try_from(code).ok());
    code.map_or(ExitCode::FAILURE, ExitCode::from)
}

/// Runs it with these words, and gives its exit code.
pub fn pass_on(real: &Path, arguments: &[impl AsRef<OsStr>]) -> Option<i32> {
    match Command::new(real).args(arguments).status() {
        Ok(status) => status.code(),
        Err(error) => {
            eprintln!("{} did not start: {error}", real.display());
            None
        }
    }
}

/// This program is in `<live folder>/bin`.
fn live_folder() -> Option<PathBuf> {
    let program = env::current_exe().ok()?;
    program.parent().and_then(Path::parent).map(Path::to_owned)
}

/// A library compile that may come again.
#[derive(Debug)]
struct Repeat {
    /// The output files without their extension: `<folder>/<crate>-<hash>`.
    stem: PathBuf,
    libraries: Vec<PathBuf>,
    arguments: String,
}

impl Repeat {
    fn from_arguments(arguments: &[OsString]) -> Option<Self> {
        let arguments: Option<Vec<&str>> =
            arguments.iter().map(|argument| argument.to_str()).collect();
        let arguments = arguments?;
        let after = |flag: &str| {
            let at = arguments.iter().position(|argument| *argument == flag)?;
            arguments.get(at + 1).copied()
        };
        if after("--crate-type") != Some("lib") {
            return None;
        }
        let name = after("--crate-name")?;
        let hash = arguments
            .iter()
            .find_map(|argument| argument.strip_prefix("extra-filename="))?;
        // `--extern name=<path>`
        let libraries = arguments
            .iter()
            .filter_map(|argument| Some(PathBuf::from(argument.split_once('=')?.1)))
            .filter(|file| {
                file.extension()
                    .is_some_and(|end| end == "rmeta" || end == "rlib")
            });
        Some(Self {
            stem: Path::new(after("--out-dir")?).join(format!("{name}{hash}")),
            libraries: libraries.collect(),
            arguments: arguments.join("\n"),
        })
    }

    fn output(&self, end: &str) -> PathBuf {
        let name = self.stem.file_name().unwrap_or_default().to_string_lossy();
        self.stem.with_file_name(format!("lib{name}.{end}"))
    }

    /// Where the inputs of the last compile are written down.
    fn note(&self) -> PathBuf {
        PathBuf::from(format!("{}.live", self.stem.display()))
    }

    /// Size and time of every source and every library. `None` when one of them is gone.
    fn inputs(&self) -> Option<Vec<(PathBuf, u64, SystemTime)>> {
        let listed = fs::read_to_string(format!("{}.d", self.stem.display())).ok()?;
        let read = |file: PathBuf| {
            let about = fs::metadata(&file).ok()?;
            Some((file, about.len(), about.modified().ok()?))
        };
        let libraries = self.libraries.iter().cloned();
        sources_in(&listed).chain(libraries).map(read).collect()
    }

    /// The inputs, when none was saved since `moment`.
    fn inputs_before(&self, moment: SystemTime) -> Option<Vec<(PathBuf, u64, SystemTime)>> {
        let inputs = self.inputs()?;
        inputs
            .iter()
            .all(|(_, _, changed)| *changed < moment)
            .then_some(inputs)
    }

    fn text(&self, inputs: &[(PathBuf, u64, SystemTime)]) -> String {
        let lines = inputs.iter().map(|(file, length, changed)| {
            let changed = changed.duration_since(UNIX_EPOCH).unwrap_or_default();
            format!("\n{} {length} {}", file.display(), changed.as_nanos())
        });
        self.arguments.clone() + &lines.collect::<String>()
    }

    fn is_done(&self) -> bool {
        let has_outputs = self.output("rlib").exists() && self.output("rmeta").exists();
        has_outputs
            && match (fs::read_to_string(self.note()), self.inputs()) {
                (Ok(before), Some(now)) => before == self.text(&now),
                _ => false,
            }
    }

    /// A file saved while the compiler ran may not be in the result, so then nothing is written down.
    fn remember(&self, started: SystemTime) {
        // Without the note the crate is compiled again the next time, which is slow and never wrong.
        let _ = match self.inputs_before(started) {
            Some(inputs) => fs::write(self.note(), self.text(&inputs)),
            None => fs::remove_file(self.note()),
        };
    }
}

/// The files a dep-info file names. Each has a line of its own, `<path>:`, with `\ ` for a space.
fn sources_in(listed: &str) -> impl Iterator<Item = PathBuf> {
    let files = listed.lines().filter_map(|line| line.strip_suffix(':'));
    files.map(|file| PathBuf::from(file.replace("\\ ", " ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct Compile {
        folder: tempfile::TempDir,
        repeat: Repeat,
    }

    /// The files a compile of one source and one library leaves behind.
    fn one_compile() -> Compile {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        let (source, library) = (at("my screen.rs"), at("libother-2.rmeta"));
        for file in [
            &source,
            &library,
            &at("libscreen-1.rlib"),
            &at("libscreen-1.rmeta"),
        ] {
            fs::write(file, "one").unwrap();
        }
        let listed = source.display().to_string().replace(' ', "\\ ");
        fs::write(at("screen-1.d"), format!("out: {listed}\n\n{listed}:\n")).unwrap();
        let external = format!("other={}", library.display());
        let out = folder.path().display().to_string();
        let line = [
            "--crate-name",
            "screen",
            "--crate-type",
            "lib",
            "-C",
            "extra-filename=-1",
            "--out-dir",
            &out,
            "--extern",
            &external,
        ];
        let repeat = Repeat::from_arguments(&line.map(OsString::from)).unwrap();
        Compile { folder, repeat }
    }

    fn later() -> SystemTime {
        SystemTime::now() + Duration::from_secs(60)
    }

    #[test]
    fn skips_a_compile_only_while_nothing_changed() {
        for changed in ["my screen.rs", "libother-2.rmeta"] {
            let Compile { folder, repeat } = one_compile();
            assert!(!repeat.is_done(), "nothing was written down yet");
            repeat.remember(later());
            assert!(repeat.is_done());
            fs::write(folder.path().join(changed), "another").unwrap();
            assert!(!repeat.is_done(), "{changed} changed");
        }
    }

    #[test]
    fn compiles_again_when_an_output_is_gone() {
        let Compile { folder, repeat } = one_compile();
        repeat.remember(later());
        fs::remove_file(folder.path().join("libscreen-1.rlib")).unwrap();
        assert!(!repeat.is_done());
    }

    #[test]
    fn a_file_saved_during_the_compile_is_not_taken_for_compiled() {
        let Compile {
            folder: _folder,
            repeat,
        } = one_compile();
        repeat.remember(later());
        repeat.remember(SystemTime::now() - Duration::from_secs(60));
        assert!(!repeat.is_done());
    }

    #[test]
    fn leaves_everything_but_libraries_alone() {
        for line in [
            "--print sysroot",
            "--crate-name app --crate-type bin --out-dir x -C extra-filename=-1",
        ] {
            let arguments: Vec<OsString> = line.split(' ').map(OsString::from).collect();
            assert!(Repeat::from_arguments(&arguments).is_none(), "{line}");
        }
    }
}
