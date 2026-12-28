//! What runs now, so nothing is taken from under it. Cargo's lock says that a build compiles, and is free again when it
//! starts the tests. Live updates compile past the lock. Both are found here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::place::{checkout_around, comparable};

/// A program, and the folder it works in.
#[derive(Debug, Clone)]
struct RunsFrom {
    file: PathBuf,
    /// `None` when this program may not know.
    folder: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct RunsNow(Vec<RunsFrom>);

impl RunsNow {
    /// All of this computer but this one and those that started it, such as the `cargo run` around it.
    pub fn now() -> Self {
        let mut system = System::new();
        // On Linux each thread would be listed as a program of its own.
        let asked = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_exe(UpdateKind::Always)
            .with_cwd(UpdateKind::Always);
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, asked);
        let mut own = HashSet::new();
        let mut next = system.process(Pid::from_u32(std::process::id()));
        while let Some(process) = next.filter(|process| own.insert(process.pid())) {
            let parent = process.parent().and_then(|pid| system.process(pid));
            // The number of a parent that is gone can be another program's by now. That one began later.
            next = parent.filter(|parent| parent.start_time() <= process.start_time());
        }
        let others = system
            .processes()
            .values()
            .filter(|process| !own.contains(&process.pid()));
        let programs = others.map(|process| RunsFrom {
            // Its name says at least whether it is a build.
            file: process
                .exe()
                .unwrap_or(Path::new(process.name()))
                .to_owned(),
            folder: process.cwd().map(Path::to_owned),
        });
        Self(programs.collect())
    }

    #[cfg(test)]
    pub fn made_up(file: &Path, folder: Option<&Path>) -> Self {
        Self(vec![RunsFrom {
            file: file.to_owned(),
            folder: folder.map(Path::to_owned),
        }])
    }

    /// Who uses the build folders of the checkout, in words.
    pub fn uses(&self, checkout: &Path) -> Option<&'static str> {
        let builds = checkout.join("target");
        self.0.iter().find_map(|program| {
            let name = program.file.file_stem()?.to_str()?;
            let who = match name {
                // `cargo test --doc` can have been started elsewhere. The one below it works in the folder of the crate.
                "cargo" | "rustdoc" => "a build or a test runs there",
                "dx" => "a preview or live updates run there",
                // Tests and examples. The app itself runs from the folder above these.
                _ if is_below(&program.file, &builds)
                    && is_in(&program.file, &["deps", "examples"]) =>
                {
                    return Some("a test runs there");
                }
                _ => return None,
            };
            // The innermost one, because a worktree lies in its project. One that hides its folder can be anywhere.
            let works_here = program.folder.as_deref().is_none_or(|folder| {
                checkout_around(&folder.join("here"))
                    .is_some_and(|around| is_same(&around, checkout))
            });
            works_here.then_some(who)
        })
    }

    /// Whether a program runs from this file, or from one in this folder.
    pub fn runs_from(&self, path: &Path) -> bool {
        self.0.iter().any(|program| is_below(&program.file, path))
    }
}

fn is_in(file: &Path, folders: &[&str]) -> bool {
    let folder = file.parent().and_then(Path::file_name);
    folder.is_some_and(|folder| folders.iter().any(|name| folder == *name))
}

fn is_same(one: &Path, other: &Path) -> bool {
    comparable(one) == comparable(other)
}

/// The system names a program by its place behind all links, as macOS does in Temp.
fn is_below(file: &Path, folder: &Path) -> bool {
    let file = comparable(file);
    file.starts_with(comparable(folder))
        || folder
            .canonicalize()
            .is_ok_and(|folder| file.starts_with(comparable(&folder)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    use RunsNow as Runs;

    fn made_up(file: &Path, folder: Option<&Path>) -> Runs {
        Runs::made_up(file, folder)
    }

    // runs-here: it reads the list of processes, and starts and ends none.
    #[test]
    fn this_program_and_those_that_started_it_do_not_count() {
        let here = std::env::current_exe().unwrap();
        assert!(!RunsNow::now().runs_from(&here));
    }

    fn checkout(at: &Path) -> PathBuf {
        let app = at.join("crates").join("app");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("Cargo.toml"), "").unwrap();
        at.to_owned()
    }

    #[test]
    fn a_build_belongs_to_the_innermost_checkout_it_works_in() {
        let home = tempfile::tempdir().unwrap();
        let project = checkout(&home.path().join("project"));
        let worktree = checkout(&project.join(".kangentic").join("worktrees").join("7"));
        let cargo = home.path().join("cargo.exe");
        let in_worktree = made_up(&cargo, Some(&worktree.join("crates")));
        assert!(in_worktree.uses(&worktree).is_some());
        assert_eq!(in_worktree.uses(&project), None);
        assert_eq!(made_up(&cargo, Some(home.path())).uses(&project), None);
        let of_docs = home.path().join("rustdoc.exe");
        assert!(made_up(&of_docs, Some(&project)).uses(&project).is_some());
        assert!(
            made_up(&cargo, None).uses(&project).is_some(),
            "it can be there"
        );
        assert!(
            made_up(&home.path().join("dx"), Some(&project))
                .uses(&project)
                .is_some()
        );
        assert_eq!(
            made_up(&home.path().join("git"), Some(&project)).uses(&project),
            None
        );
    }

    #[test]
    fn a_test_that_runs_uses_the_folder_and_the_app_does_not() {
        let home = tempfile::tempdir().unwrap();
        let project = checkout(home.path());
        let debug = project.join("target").join("debug");
        let elsewhere = Some(Path::new("elsewhere"));
        assert!(
            made_up(&debug.join("deps").join("rules-1.exe"), elsewhere)
                .uses(&project)
                .is_some()
        );
        assert_eq!(
            made_up(&debug.join("kangentic-app.exe"), elsewhere).uses(&project),
            None
        );
    }
}
