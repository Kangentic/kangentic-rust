//! The program under the name `rustc`, as the live command puts it in front of the real one.
//!
//! For each logic edit `dx` compiles every crate that changed since it started, whether the last edit
//! touched it or not. That is 2.5 s for a large screen crate. This passes every call on, and skips a
//! repeat whose sources, libraries and arguments are the ones of the last time. It compiles the others
//! `side_by_side`, when they can see the edit at all (`unseen`), and writes down what `left_out` says.
//!
//! Cargo goes by the times of files alone. After an edit and its undo it compiles the crate and all that use it once more at the
//! next start, up to a minute, and those repeats are skipped too.

mod side_by_side;
mod unseen;

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::tooling::left_out;
use crate::tooling::page_step;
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
    // Cargo hands every compiler it starts a job server.
    let from_cargo = env::var_os("CARGO_MAKEFLAGS").is_some();
    let repeat = Repeat::from_arguments(&arguments);
    let real = PathBuf::from(env::var_os(REAL).unwrap_or_default());
    let code = match (repeat, live_folder) {
        (Some(repeat), Some(live_folder)) if !from_cargo => {
            let _turn = side_by_side::turn(&live_folder);
            if repeat.is_done() {
                return ExitCode::SUCCESS;
            }
            side_by_side::run(Library::from_dx(repeat, arguments), &live_folder, &real)
        }
        (repeat, _) => {
            if from_cargo && repeat.as_ref().is_some_and(Repeat::comes_back) {
                return ExitCode::SUCCESS;
            }
            let started = SystemTime::now();
            let code = pass_on(&real, &arguments);
            if from_cargo && code == Some(0) {
                // So that the first edit does not compile again what Cargo just did.
                if let Some(repeat) = repeat.filter(|repeat| repeat.is_ours) {
                    repeat.remember(started);
                }
                if page_step::follows(&arguments) {
                    page_step::begin_turn();
                }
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
pub fn live_folder() -> Option<PathBuf> {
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
    /// One of the workspace. Cargo names the source of a library by its whole path.
    is_ours: bool,
}

/// The words that decide over what comes out. Cargo names a linker, which a library has no use for, and `dx` says once more that
/// the code can lie anywhere.
fn that_count<'a>(arguments: &[&'a str]) -> Vec<&'a str> {
    let mut count = Vec::with_capacity(arguments.len());
    let mut words = arguments.iter().copied().peekable();
    while let Some(word) = words.next() {
        if word == "-C" && words.peek().is_some_and(|next| next.starts_with("linker=")) {
            words.next();
        } else if !word.starts_with("-Clinker=") && word != "-Crelocation-model=pic" {
            count.push(word);
        }
    }
    count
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
        let is_source = |argument: &&&str| {
            Path::new(argument)
                .extension()
                .is_some_and(|end| end == "rs")
        };
        let source = arguments.iter().find(is_source);
        Some(Self {
            stem: Path::new(after("--out-dir")?).join(format!("{name}{hash}")),
            libraries: libraries.collect(),
            arguments: that_count(&arguments).join("\n"),
            is_ours: source.is_some_and(|source| Path::new(source).is_relative()),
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

    /// A second name of the last result. Cargo takes the first one away before it asks for a compile.
    fn kept_library(&self) -> PathBuf {
        PathBuf::from(format!("{}.library", self.stem.display()))
    }

    /// Size and time of every source and every library. `None` when one of them is gone, or when the compiler read a variable
    /// that has another value now.
    fn inputs(&self) -> Option<Vec<(PathBuf, u64, SystemTime)>> {
        let listed = fs::read_to_string(format!("{}.d", self.stem.display())).ok()?;
        if !variables_in(&listed).all(|(name, value)| env::var(name).ok() == value) {
            return None;
        }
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
        self.output("rlib").exists() && self.has_same_inputs()
    }

    fn has_same_inputs(&self) -> bool {
        self.output("rmeta").exists()
            && match (fs::read_to_string(self.note()), self.inputs()) {
                (Ok(before), Some(now)) => before == self.text(&now),
                _ => false,
            }
    }

    /// Gives the last result again when a compile would make the same.
    fn comes_back(&self) -> bool {
        let library = self.output("rlib");
        self.is_ours
            && self.has_same_inputs()
            && name_it_too(&self.kept_library(), &library).is_ok()
    }

    /// A file saved while the compiler ran may not be in the result, so then nothing is written down.
    fn remember(&self, started: SystemTime) {
        // Without the note the crate is compiled again the next time, which is slow and never wrong. An old note that stays
        // names other inputs, so it does not count for these.
        let _ = match self.inputs_before(started) {
            Some(inputs) => {
                unseen::write_note(self);
                if self.inputs_before(started).is_none() {
                    // Saved while the note was written, which can be of that one.
                    unseen::forget_note(self);
                }
                name_it_too(&self.output("rlib"), &self.kept_library())
                    .and_then(|()| fs::write(self.note(), self.text(&inputs)))
            }
            None => {
                unseen::forget_note(self);
                fs::remove_file(self.note())
            }
        };
    }
}

/// Gives a file a second name, in place of what had that name.
fn name_it_too(file: &Path, second: &Path) -> io::Result<()> {
    if file.exists() && second.exists() {
        fs::remove_file(second)?;
    }
    fs::hard_link(file, second)
}

/// The variables that a crate reads with `env!`, and what they were. `# env-dep:<name>=<value>`, without the value for one that
/// was not set.
fn variables_in(listed: &str) -> impl Iterator<Item = (&str, Option<String>)> {
    let named = listed
        .lines()
        .filter_map(|line| line.strip_prefix("# env-dep:"));
    named.map(|line| match line.split_once('=') {
        Some((name, value)) => (name, Some(without_escapes(value))),
        None => (line, None),
    })
}

fn without_escapes(value: &str) -> String {
    let mut plain = String::with_capacity(value.len());
    let mut letters = value.chars();
    while let Some(letter) = letters.next() {
        plain.push(match letter {
            '\\' => match letters.next() {
                Some('n') => '\n',
                Some('r') => '\r',
                Some(other) => other,
                None => letter,
            },
            _ => letter,
        });
    }
    plain
}

/// The files a dep-info file names. Each has a line of its own, `<path>:`, with `\ ` for a space.
fn sources_in(listed: &str) -> impl Iterator<Item = PathBuf> {
    let files = listed.lines().filter_map(|line| line.strip_suffix(':'));
    files.map(|file| PathBuf::from(file.replace("\\ ", " ")))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::time::Duration;

    pub(super) struct Compile {
        pub(super) folder: tempfile::TempDir,
        pub(super) repeat: Repeat,
    }

    /// The files a compile of one source and one library leaves behind.
    pub(super) fn one_compile() -> Compile {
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

    /// As Cargo does it: it takes the library away, asks, and looks for it.
    #[test]
    fn a_library_comes_back_while_nothing_changed() {
        let Compile { folder, mut repeat } = one_compile();
        repeat.is_ours = true;
        let library = folder.path().join("libscreen-1.rlib");
        assert!(!repeat.comes_back(), "nothing was written down yet");
        repeat.remember(later());
        for _ in 0..2 {
            fs::remove_file(&library).unwrap();
            assert!(repeat.comes_back());
            assert_eq!(fs::read_to_string(&library).unwrap(), "one");
        }
        assert!(repeat.is_done());
        repeat.is_ours = false;
        assert!(
            !repeat.comes_back(),
            "Cargo knows best for a library of others"
        );
        repeat.is_ours = true;
        fs::remove_file(&library).unwrap();
        fs::write(folder.path().join("my screen.rs"), "another").unwrap();
        assert!(!repeat.comes_back());
        assert!(!library.exists());
    }

    #[test]
    fn a_variable_with_another_value_changes_a_crate() {
        let listed = "# env-dep:FOLDER=C:\\\\my\\nfolder\n# env-dep:NOT_SET\nout: one.rs\n";
        let named: Vec<_> = variables_in(listed).collect();
        assert_eq!(
            named,
            [
                ("FOLDER", Some("C:\\my\nfolder".to_owned())),
                ("NOT_SET", None)
            ]
        );
        let Compile { folder, repeat } = one_compile();
        let list = folder.path().join("screen-1.d");
        let before = fs::read_to_string(&list).unwrap();
        for (line, is_same) in [
            ("# env-dep:KANGENTIC_NEVER_SET", true),
            ("# env-dep:KANGENTIC_NEVER_SET=1", false),
        ] {
            fs::write(&list, format!("{before}\n{line}\n")).unwrap();
            assert_eq!(repeat.inputs().is_some(), is_same, "{line}");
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
    fn knows_the_compile_of_cargo_again_when_dx_asks_for_it() {
        let words = |line: &str| -> Vec<OsString> { line.split(' ').map(OsString::from).collect() };
        let line = "--crate-name board --crate-type lib crates/board/src/lib.rs -C extra-filename=-1 --out-dir out";
        let of_cargo = Repeat::from_arguments(&words(&format!(
            "{line} -C linker=dx -Clinker=dx -Crelocation-model=pic"
        )))
        .unwrap();
        let twice = format!("{line} -Crelocation-model=pic -Crelocation-model=pic");
        let of_dx = Repeat::from_arguments(&words(&twice)).unwrap();
        assert_eq!(of_cargo.arguments, of_dx.arguments);
        assert!(of_dx.is_ours);
        let library = if cfg!(windows) {
            "C:/registry/serde/src/lib.rs"
        } else {
            "/registry/serde/src/lib.rs"
        };
        let library =
            Repeat::from_arguments(&words(&line.replace("crates/board/src/lib.rs", library)))
                .unwrap();
        assert!(!library.is_ours);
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
