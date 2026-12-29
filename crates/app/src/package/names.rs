//! Keeps the files that turn the addresses of a crash report into names, beside the build and never in the installer.
//!
//! `crates/port-tools/symbols` does the work, and `scripts/port-symbols.mjs` is for whoever reads a report with them.

use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use serde_json::{Value, json};

use super::PROFILE;
use crate::error::AppError;
use crate::live::{PAGE_NAMES, PAGE_NUMBER, SYMBOLS_TOOL, cargo, finish, plain};

/// `crash-reports/src/release.rs` puts it into every report.
const COMMIT: &str = "KANGENTIC_BUILD_COMMIT";

/// `build.rs` hands it to the linker.
const LINKER_MAP: &str = "KANGENTIC_LINKER_MAP";

/// The app's program, which the bundler builds.
const APP: &str = "kangentic-app";

/// One build that people install, and where its names are kept.
pub struct Release {
    checkout: PathBuf,
    target: PathBuf,
    tool: PathBuf,
    /// None in a folder that is no repository.
    commit: Option<String>,
    pub folder: PathBuf,
}

impl Release {
    /// Empties the folder of this version and commit.
    pub fn begin(checkout: &Path, target: &Path) -> Result<Self, AppError> {
        let mut build = cargo(checkout);
        build.args(["build", "-p", SYMBOLS_TOOL]);
        finish(build, "cargo")?;
        let commit = commit_of(checkout);
        let version = env!("CARGO_PKG_VERSION");
        let name = format!("{version}-{}", commit.as_deref().unwrap_or("unknown"));
        let release = Self {
            checkout: checkout.to_path_buf(),
            target: target.to_path_buf(),
            tool: target
                .join("debug")
                .join(format!("{SYMBOLS_TOOL}{EXE_SUFFIX}")),
            folder: target.join(PROFILE).join("symbols").join(name),
            commit,
        };
        let commit = release.commit.as_deref().unwrap_or("-").to_owned();
        let mut begin = release.command("begin");
        begin.arg(&release.folder).args([version, &commit]);
        finish(begin, SYMBOLS_TOOL)?;
        Ok(release)
    }

    fn command(&self, word: &str) -> Command {
        let mut command = plain(&self.tool, &self.checkout);
        command.arg(word);
        command
    }

    /// What Cargo has to know to build a program of a release.
    pub fn tell(&self, command: &mut Command) {
        if let Some(commit) = &self.commit {
            command.env(COMMIT, commit);
        }
        if cfg!(target_os = "macos") {
            // Its names are in the parts the program is made of, and those are gone after the build.
            command.env("CARGO_PROFILE_SHIP_SPLIT_DEBUGINFO", "packed");
        }
        command.env("CARGO_ENCODED_RUSTFLAGS", without_folders(&self.checkout));
    }

    /// Where the linker lists the functions of a program with their addresses, beside the program. A release has no debug info,
    /// because the build then needs more memory than most computers have. On Linux and macOS the program itself has that list.
    fn linker_map(&self, name: &str) -> Option<PathBuf> {
        cfg!(windows).then(|| self.built(name).with_extension("map"))
    }

    /// The same as [`Release::tell`], for the bundler.
    pub fn tell_bundler(&self, bundler: &mut Command) {
        self.tell(bundler);
        bundler.envs(self.linker_map(APP).map(|map| (LINKER_MAP, map)));
    }

    /// The same as [`Release::tell`], for the build of a small program. Its last words go to the compiler.
    pub fn tell_compiler(&self, compiler: &mut Command, name: &str) {
        self.tell(compiler);
        if let Some(map) = self.linker_map(name) {
            compiler.args(["-C", &format!("link-arg=/MAP:{}", map.display())]);
        }
    }

    /// Where Cargo puts a program of this name.
    pub fn built(&self, name: &str) -> PathBuf {
        let folder = self.target.join(PROFILE);
        folder.join(format!("{name}{EXE_SUFFIX}"))
    }

    /// `shipped` gets the program without names.
    pub fn take(&self, program: &Path, shipped: Option<&Path>) -> Result<(), AppError> {
        let mut take = self.command("take");
        take.arg(program).arg(&self.folder).args(shipped);
        finish(take, SYMBOLS_TOOL)
    }

    /// What the bundler has to run between its build and its packing. Windows has the names in a file of their own.
    pub fn before_bundling(&self) -> Option<Value> {
        let program = self.built(APP);
        let words = [
            &self.tool,
            Path::new("take"),
            &program,
            &self.folder,
            &program,
        ];
        let words = words.map(|word| format!("\"{}\"", word.display()));
        cfg!(unix).then(|| json!({ "script": words.join(" "), "cwd": self.checkout }))
    }

    /// Takes the rest, and fails unless every program of this system has its names.
    pub fn finish(&self) -> Result<(), AppError> {
        if cfg!(windows) {
            self.take(&self.built(APP), None)?;
        }
        let screens = self.checkout.join("crates").join("app").join("screens");
        let Ok(number) = fs::read_to_string(screens.join(PAGE_NUMBER)) else {
            println!(
                "NOT FOR OTHER COMPUTERS: nobody can read a report of these screens. Build them with --small."
            );
            return Ok(());
        };
        let page = self.target.join(PAGE_NAMES).join(format!("{number}.wasm"));
        self.take(&page, None)?;
        let mut check = plain(Path::new("node"), &self.checkout);
        check
            .args(["scripts/port-symbols.mjs", "check"])
            .arg(&self.folder);
        finish(check, "port-symbols")
    }
}

/// The commit a release is made of. Changes that are in none are told, because the names of that commit alone would lie.
fn commit_of(checkout: &Path) -> Option<String> {
    let ask = |words: &[&str]| {
        let answer = plain(Path::new("git"), checkout)
            .args(words)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&answer.stdout).trim().to_owned();
        answer.status.success().then_some(text)
    };
    let commit = ask(&["rev-parse", "--short=12", "HEAD"])?;
    let changes = ask(&["status", "--porcelain", "--untracked-files=no"])?;
    Some(if changes.is_empty() {
        commit
    } else {
        format!("{commit}-changed")
    })
}

/// Takes the folders of the computer that builds out of the program and its names. The flags stand one after another with
/// this letter in between.
fn without_folders(checkout: &Path) -> String {
    const BETWEEN: &str = "\u{1f}";
    let libraries = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(env::home_dir()?.join(".cargo")));
    let mut flags = vec![format!("--remap-path-prefix={}=.", checkout.display())];
    flags.extend(libraries.map(|folder| format!("--remap-path-prefix={}=cargo", folder.display())));
    flags.join(BETWEEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    // runs-here: it asks git which commit this is, and git changes nothing.
    #[test]
    fn a_release_says_its_commit_and_no_folder_of_its_builder() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let commit = commit_of(&checkout).unwrap();
        let number = commit.strip_suffix("-changed").unwrap_or(&commit);
        assert!(number.len() >= 12 && number.chars().all(|letter| letter.is_ascii_hexdigit()));
        assert_eq!(commit_of(&env::temp_dir()), None);
        let flags = without_folders(Path::new("/work/checkout"));
        let flags: Vec<&str> = flags.split('\u{1f}').collect();
        assert_eq!(flags[0], "--remap-path-prefix=/work/checkout=.");
        assert!(flags[1].ends_with("=cargo"), "{flags:?}");
    }
}
