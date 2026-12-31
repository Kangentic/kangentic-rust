//! The only way for the core to start a program on this computer.
//!
//! Git alone starts, and only inside the test projects: its folder, the repository it finds there, the folder of that
//! repository's files and every path it is given are checked with their links resolved. The one path elsewhere is a file
//! with a commit's text, which the core writes in a folder of its own. Agents, shells, `gh` and PowerShell are refused, and
//! a caller sees that as a program that could not start.
//!
//! A remote that is a folder works only inside the test projects. Elsewhere Git itself refuses it, by
//! `GIT_ALLOW_PROTOCOL`, which wins over every setting. So a remote that the guard does not see is refused too.
//!
//! A preview's core may also copy the worktree that the preview is of, by the one command that the original does it with.
//! The copy goes in the test projects, and Git only reads the worktree.
//!
//! Not looked at: the paths that a caller writes to Git's input, the value of a short option in the same argument
//! (`-F/path`), and the hooks and settings of a test project that name a program or a file, such as `core.sshCommand`,
//! `core.fsmonitor`, `credential.helper` and a filter.
//!
//! Nothing is ended either. The original ends a Git that takes too long. Here its caller hears that it was ended, and
//! Git runs on to its own end.
//!
//! In a preview that its launcher has put in a job, a Git that takes too long is ended, because the fence sees to it that
//! nothing else is.
//!
//! Agents and their terminals do not come here. The core starts those (`pty/session_side.rs` there), and only where its `may_start.rs`
//! lets it.

use std::env;
use std::ffi::OsStr;
use std::fmt::Display;
use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ExitStatus, NodeError, Processes, Signal, SignalError,
    SignalTarget, SpawnOptions,
};
use kangentic_git_core::repository_config::{RepositoryConfig, address_of_file, local_folder};
use kangentic_program::place::plain_path as plain;
use kangentic_run_guard::{RunGuard, RunRefused};
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::sparse_exclusion::WORKTREE_SPARSE_PATTERNS;

/// The folders Git does not look for a repository in, nor above.
const CEILING: &str = "GIT_CEILING_DIRECTORIES";

/// The variables of Git that the port sets. Any other one can name a repository, a setting or a program, so none reaches
/// it.
const OWN_VARIABLES: [&str; 4] = [
    CEILING,
    "GIT_TERMINAL_PROMPT",
    // The commits that a preview fills itself with are some days old.
    "GIT_AUTHOR_DATE",
    "GIT_COMMITTER_DATE",
];

/// The kinds of remote that Git may talk to, whatever its settings say.
const PROTOCOLS: &str = "GIT_ALLOW_PROTOCOL";

/// The options that name a program to start, or a setting that can.
const PROGRAM_OPTIONS: [&str; 5] = [
    "upload-pack",
    "receive-pack",
    "exec",
    "exec-path",
    "config-env",
];

/// The options before the command that point Git at another repository than the one of its folder, or whose value is the
/// next argument. The previews name the folder by `-C`, which is taken for it when it comes first.
const PLACE_OPTIONS: [&str; 6] = [
    "-C",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--attr-source",
    "--shallow-file",
];

/// The settings that the port hands to Git for one run.
const OWN_SETTINGS: [&str; 5] = [
    "core.quotepath",
    "core.longpaths",
    "checkout.workers",
    // Who the commits are by that a preview fills itself with.
    "user.name",
    "user.email",
];

#[derive(Debug, thiserror::Error)]
enum Refused {
    #[error("only Git starts outside the test container, and this is {0}")]
    NotGit(String),
    #[error("Git starts only in the folder of a project")]
    NoFolder,
    #[error("Git may not change the settings of the whole computer")]
    ComputerSettings,
    #[error("Git may start no program and take no setting by {0}")]
    Program(String),
    #[error("the repository of {} is outside the test projects", .0.display())]
    Repository(PathBuf),
    #[error("the settings of the repository of {} may have its files outside the test projects", .0.display())]
    WorkTree(PathBuf),
    #[error(transparent)]
    Outside(#[from] RunRefused),
}

/// See the module.
pub struct OnlyGit {
    guard: RunGuard,
    /// The program itself. A `git` in a project's folder would be found first on Windows.
    git: Option<PathBuf>,
    /// The core's own folder for the texts it hands to Git.
    texts: PathBuf,
    start: Arc<dyn Processes>,
    /// The worktree that this core shows a preview of.
    previewed: Option<String>,
    may_be_ended: bool,
}

impl OnlyGit {
    pub fn new(guard: RunGuard, texts: PathBuf, start: Arc<dyn Processes>) -> Self {
        let search = env::var_os("PATH").unwrap_or_default();
        Self {
            guard,
            git: find_git(&search),
            texts,
            start,
            previewed: None,
            may_be_ended: false,
        }
    }

    /// Lets Git copy this worktree into the test projects.
    pub fn previews(self, worktree: Option<String>) -> Self {
        Self {
            previewed: worktree,
            ..self
        }
    }

    /// Lets whoever started a Git end it too.
    pub fn may_be_ended(self) -> Self {
        Self {
            may_be_ended: true,
            ..self
        }
    }

    pub fn is_git(&self, command: &str) -> bool {
        command == "git" || self.git().is_some_and(|git| git == Path::new(command))
    }

    /// Where Git is, for whoever asks without starting it.
    pub fn git(&self) -> Option<&Path> {
        self.git.as_deref()
    }

    /// What to start in place of what was asked for.
    fn allowed(
        &self,
        command: &str,
        args: &[String],
        options: &SpawnOptions,
    ) -> Result<SpawnOptions, Refused> {
        if !self.is_git(command) || options.shell || options.windows_verbatim_arguments {
            return Err(Refused::NotGit(command.to_owned()));
        }
        let mut options = options.clone();
        options.env.retain(|key, _| {
            let is_gits = key
                .get(..4)
                .is_some_and(|start| start.eq_ignore_ascii_case("GIT_"));
            !is_gits || OWN_VARIABLES.contains(&key.as_str())
        });
        if let Some(copy) = self.copy_of_the_previewed(&options, args) {
            self.guard.check_project(Path::new(copy))?;
            options.env.insert(PROTOCOLS.to_owned(), "file".to_owned());
            return Ok(options);
        }
        let (folder, args) = match (options.cwd.clone(), args) {
            (Some(folder), args) => (folder, args),
            (None, [option, folder, rest @ ..]) if option == "-C" => (folder.clone(), rest),
            // It touches no repository.
            (None, [option]) if option == "--version" => return Ok(options),
            (None, _) => return Err(Refused::NoFolder),
        };
        let folder = self.guard.check_project(Path::new(&folder))?;
        let has_local_remote = self.check_repository(&folder)?;
        self.check_arguments(&folder, args)?;
        if let Some(file) = &options.stdin_file {
            self.guard.check_project(&folder.join(file))?;
        }

        // Without it, a project that has no repository would be answered from one around the test projects.
        let mut ceilings = vec![plain(self.guard.test_projects_dir())];
        let own = options.env.get(CEILING).map(env::split_paths);
        ceilings.extend(own.into_iter().flatten());
        let joined = env::join_paths(ceilings).map_err(|_| Refused::NoFolder)?;
        options
            .env
            .insert(CEILING.to_owned(), joined.to_string_lossy().into_owned());
        let protocols = if has_local_remote {
            "file:git:http:https:ssh"
        } else {
            "git:http:https:ssh"
        };
        options
            .env
            .insert(PROTOCOLS.to_owned(), protocols.to_owned());
        Ok(options)
    }

    /// Where the worktree of this preview is copied to, when that is what is asked for.
    fn copy_of_the_previewed<'a>(
        &self,
        options: &SpawnOptions,
        args: &'a [String],
    ) -> Option<&'a str> {
        let previewed = self.previewed.as_ref()?;
        let [clone, no_checkout, local, from, to] = args else {
            return None;
        };
        let is_copy = [clone, no_checkout, local] == ["clone", "--no-checkout", "--local"]
            && from == previewed;
        // Both folders are named in full, so Git writes nothing in the one that it starts in.
        let is_there = options
            .cwd
            .as_ref()
            .is_none_or(|folder| folder == previewed);
        (is_copy && is_there).then_some(to)
    }

    /// Every path among the arguments has to be inside the test projects, and none starts a program.
    fn check_arguments(&self, folder: &Path, args: &[String]) -> Result<(), Refused> {
        let is_config = args.iter().any(|arg| arg == "config");
        let is_sparse = args.iter().any(|arg| arg == "sparse-checkout");
        let mut is_before_command = true;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            is_before_command &= arg.starts_with('-');
            if is_config && ["global", "system"].iter().any(|name| means(arg, name)) {
                return Err(Refused::ComputerSettings);
            }
            if PROGRAM_OPTIONS.iter().any(|name| means(arg, name)) {
                return Err(Refused::Program(arg.clone()));
            }
            let name = arg.split('=').next().unwrap_or_default();
            if is_before_command && PLACE_OPTIONS.contains(&name) {
                return Err(Refused::NoFolder);
            }
            // Later it is an option of the command, such as the new branch of `switch`.
            if is_before_command && arg == "-c" {
                let setting = args.next().map_or("", String::as_str);
                let name = setting.split('=').next().unwrap_or_default();
                if !OWN_SETTINGS.contains(&name) {
                    return Err(Refused::Program(format!("-c {setting}")));
                }
                continue;
            }
            // What a worktree is checked out with starts at its own folder, and not at the disk's.
            if is_sparse && WORKTREE_SPARSE_PATTERNS.contains(&arg.as_str()) {
                continue;
            }
            // A person's text, which may look like a path.
            if arg == "-m" {
                args.next();
                continue;
            }
            match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => self.check_path(folder, value)?,
                _ if arg.starts_with('-') => {}
                _ => self.check_path(folder, arg)?,
            }
        }
        Ok(())
    }

    /// `value` may be a path or anything else, such as a branch or `main:src/file`.
    fn check_path(&self, folder: &Path, value: &str) -> Result<(), Refused> {
        if matches!(value, "/dev/null" | "NUL") {
            return Ok(());
        }
        if address_of_file(value).is_some() {
            let named = local_folder(value).unwrap_or_default();
            self.guard.check_project(&climbed(&folder.join(named)))?;
            return Ok(());
        }
        let mut path = Path::new(value);
        let mut parts = path.components();
        if let Some(Component::Prefix(drive)) = parts.next()
            && !path.has_root()
        {
            // `C:name` is in the folder that is open on that drive. A branch with a name of one letter looks the same.
            if drive_of(path) != drive_of(folder) {
                let root = PathBuf::from(format!(r"{}\", drive.as_os_str().display()));
                if root.exists() {
                    self.guard.check_project(&root)?;
                }
                return Ok(());
            }
            path = parts.as_path();
        }
        if path.is_absolute() && self.is_own_text(path) {
            return Ok(());
        }
        let named = climbed(&folder.join(path));
        let climbs = path.components().any(|part| part == Component::ParentDir);
        if path.has_root() || climbs {
            self.guard.check_project(&named)?;
            return Ok(());
        }
        // A part of it can be a link. What is no path at all is found nowhere.
        let mut on_the_way = named.ancestors().take_while(|&above| above != folder);
        if let Some(there) = on_the_way.find(|above| above.symlink_metadata().is_ok()) {
            self.guard.check_project(there)?;
        }
        Ok(())
    }

    /// Whether it is a file in the core's own folder, with its links resolved.
    fn is_own_text(&self, path: &Path) -> bool {
        let (Ok(file), Ok(texts)) = (fs::canonicalize(path), fs::canonicalize(&self.texts)) else {
            return false;
        };
        file.is_file() && file.starts_with(texts)
    }

    /// Checks each repository that Git can find from `folder` on. A worktree has a file `.git` that names a folder
    /// elsewhere. A folder with that name need not be a repository, and then Git goes on above it.
    ///
    /// Whether they have a remote that is a folder, and each such remote is in the test projects.
    fn check_repository(&self, folder: &Path) -> Result<bool, Refused> {
        let inside = folder
            .ancestors()
            .take_while(|&above| above != self.guard.test_projects_dir());
        let (mut has_local_remote, mut are_all_inside) = (false, true);
        for above in inside {
            let git = above.join(".git");
            let outside = || Refused::Repository(above.to_path_buf());
            let repository = match fs::metadata(&git) {
                Ok(about) if about.is_file() => {
                    let text = fs::read_to_string(&git).map_err(|_| outside())?;
                    let named = text.trim().strip_prefix("gitdir:").ok_or_else(outside)?;
                    climbed(&above.join(named.trim()))
                }
                Ok(_) => git,
                // One without files of its own is the folder itself.
                Err(_) if above.join("HEAD").is_file() && above.join("objects").is_dir() => {
                    above.to_path_buf()
                }
                Err(_) => continue,
            };
            let repository = self
                .guard
                .check_project(&repository)
                .map_err(|_| outside())?;
            let common = fs::read_to_string(repository.join("commondir")).ok();
            let common = common.map(|common| climbed(&repository.join(common.trim())));
            let common = common.map(|common| self.guard.check_project(&common));
            let common = common.transpose().map_err(|_| outside())?;
            for place in [Some(repository), common].into_iter().flatten() {
                for file in ["config", "config.worktree"] {
                    let config = RepositoryConfig::read(&place.join(file));
                    // Its files are named from the settings on, and a remote from the files on.
                    if config.hides_work_tree || !self.are_inside(&place, &config.work_trees) {
                        return Err(Refused::WorkTree(above.to_path_buf()));
                    }
                    has_local_remote |= !config.local_remotes.is_empty();
                    are_all_inside &=
                        !config.hides_remotes && self.are_inside(above, &config.local_remotes);
                }
            }
        }
        Ok(has_local_remote && are_all_inside)
    }

    fn are_inside(&self, base: &Path, named: &[String]) -> bool {
        let mut named = named.iter().map(|named| climbed(&base.join(named)));
        named.all(|path| self.guard.check_project(&path).is_ok())
    }
}

impl Processes for OnlyGit {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let options = match self.allowed(command, args, options) {
            Ok(options) => options,
            Err(refused) => return never_started(not_permitted(command, &refused)),
        };
        let Some(git) = &self.git else {
            return never_started(NodeError {
                message: "spawn git ENOENT".to_owned(),
                code: Some("ENOENT".to_owned()),
            });
        };
        let child = self.start.spawn(&git.to_string_lossy(), args, &options);
        if self.may_be_ended {
            child
        } else {
            left_alone(child)
        }
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        match signal {
            // Only asks whether it is there.
            None => self.start.signal(target, None),
            Some(_) => Err(SignalError::NotPermitted),
        }
    }

    fn end_tree(&self, _pid: u32) -> Child {
        never_started(NodeError {
            message: "kill EPERM".to_owned(),
            code: Some("EPERM".to_owned()),
        })
    }
}

/// The `git` of the search path. Its own folder never counts, nor does one that starts wherever this program does.
fn find_git(search: &OsStr) -> Option<PathBuf> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    env::split_paths(search)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
}

/// `path` without its `..`, which the guard refuses in a folder that is not there yet.
fn climbed(path: &Path) -> PathBuf {
    let mut climbed = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            climbed.pop();
        } else {
            climbed.push(part);
        }
    }
    climbed
}

/// Whether Git takes `arg` for the option `name`. It takes the start of a name for the whole.
fn means(arg: &str, name: &str) -> bool {
    let Some(option) = arg.strip_prefix("--") else {
        return false;
    };
    let option = option.split('=').next().unwrap_or_default();
    !option.is_empty() && name.starts_with(option)
}

/// The letter of a path's drive on Windows.
fn drive_of(path: &Path) -> Option<u8> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(letter.to_ascii_uppercase()),
        _ => None,
    }
}

pub fn not_permitted(command: &str, why: &dyn Display) -> NodeError {
    NodeError {
        message: format!("spawn {command} EPERM: {why}"),
        code: Some("EPERM".to_owned()),
    }
}

/// A child that is over before it began.
pub fn never_started(error: NodeError) -> Child {
    let (events, receiver) = mpsc::unbounded_channel();
    let status = ExitStatus {
        code: Some(-1),
        signal: None,
    };
    // The receiver is right here, so both arrive.
    let _ = events.send(ChildEvent::Failed(error));
    let _ = events.send(ChildEvent::Close(status.clone()));
    Child {
        handle: Arc::new(NeverStarted(status)),
        events: receiver,
    }
}

struct NeverStarted(ExitStatus);

impl ChildHandle for NeverStarted {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        self.0.clone()
    }

    fn write_stdin(&self, _chunk: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        false
    }
}

/// A child that nothing here can end.
struct LeftAlone {
    child: Arc<dyn ChildHandle>,
    events: UnboundedSender<ChildEvent>,
    /// What its caller was told when it wanted the end.
    given_up: Arc<Mutex<Option<ExitStatus>>>,
}

fn left_alone(mut child: Child) -> Child {
    let (events, receiver) = mpsc::unbounded_channel();
    let given_up = Arc::new(Mutex::new(None::<ExitStatus>));
    let (telling, is_given_up) = (events.clone(), Arc::clone(&given_up));
    tokio::spawn(async move {
        while let Some(event) = child.events.recv().await {
            let given_up = is_given_up.lock().unwrap_or_else(PoisonError::into_inner);
            // Its output is still read then, or it would wait for a reader for good.
            if given_up.is_none() {
                // Fails when the caller stopped listening, which ends nothing.
                let _ = telling.send(event);
            }
        }
    });
    Child {
        handle: Arc::new(LeftAlone {
            child: child.handle,
            events,
            given_up,
        }),
        events: receiver,
    }
}

impl ChildHandle for LeftAlone {
    /// None, so that nobody goes and ends it by its number.
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        let given_up = self.given_up.lock().unwrap_or_else(PoisonError::into_inner);
        given_up.clone().unwrap_or_else(|| self.child.exit_status())
    }

    fn write_stdin(&self, chunk: &[u8]) {
        self.child.write_stdin(chunk);
    }

    fn end_stdin(&self) {
        self.child.end_stdin();
    }

    fn kill(&self, _signal: Signal) -> bool {
        let mut given_up = self.given_up.lock().unwrap_or_else(PoisonError::into_inner);
        let ended = self.child.exit_status();
        if given_up.is_some() || ended.code.is_some() || ended.signal.is_some() {
            return false;
        }
        let status = ExitStatus {
            code: None,
            signal: Some("SIGTERM".to_owned()),
        };
        *given_up = Some(status.clone());
        // Nobody may be listening any more.
        let _ = self.events.send(ChildEvent::Exit(status.clone()));
        let _ = self.events.send(ChildEvent::Close(status));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    use crate::disk::{LinkKind, WorktreeDisk as _};

    /// Notes what would start.
    #[derive(Default)]
    struct Started {
        asked: Mutex<Vec<(Vec<String>, SpawnOptions)>>,
        events: Mutex<Vec<UnboundedSender<ChildEvent>>>,
        signals: Mutex<Vec<Option<Signal>>>,
    }

    struct Running;

    impl ChildHandle for Running {
        fn pid(&self) -> Option<u32> {
            Some(4)
        }

        fn exit_status(&self) -> ExitStatus {
            ExitStatus {
                code: None,
                signal: None,
            }
        }

        fn write_stdin(&self, _chunk: &[u8]) {}

        fn end_stdin(&self) {}

        fn kill(&self, _signal: Signal) -> bool {
            panic!("nothing ends a process")
        }
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap()
    }

    impl Processes for Started {
        fn spawn(&self, _command: &str, args: &[String], options: &SpawnOptions) -> Child {
            lock(&self.asked).push((args.to_vec(), options.clone()));
            let (events, receiver) = mpsc::unbounded_channel();
            lock(&self.events).push(events);
            Child {
                handle: Arc::new(Running),
                events: receiver,
            }
        }

        fn signal(&self, _target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
            lock(&self.signals).push(signal);
            Ok(())
        }
    }

    struct Bench {
        folder: tempfile::TempDir,
        project: PathBuf,
        started: Arc<Started>,
        programs: OnlyGit,
    }

    fn bench() -> Bench {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let project = plain(&guard.test_projects_dir().join("sample"));
        fs::create_dir_all(&project).unwrap();
        let started = Arc::new(Started::default());
        let mut programs = OnlyGit::new(guard, folder.path().join("texts"), started.clone());
        programs.git = Some(folder.path().join("git"));
        Bench {
            folder,
            project,
            started,
            programs,
        }
    }

    impl Bench {
        /// Whether it started.
        fn runs(&self, command: &str, folder: Option<&Path>, args: &[&str]) -> bool {
            let options = SpawnOptions {
                cwd: folder.map(|folder| folder.display().to_string()),
                ..SpawnOptions::default()
            };
            let before = lock(&self.started.asked).len();
            let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
            let mut child = self.programs.spawn(command, &args, &options);
            let is_started = lock(&self.started.asked).len() > before;
            if !is_started {
                let first = child.events.try_recv().unwrap();
                assert!(matches!(first, ChildEvent::Failed(_)), "{first:?}");
                assert!(matches!(child.events.try_recv(), Ok(ChildEvent::Close(_))));
            }
            is_started
        }
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn starts_git_in_a_test_project_and_nothing_else() {
        let bench = bench();
        let project = Some(bench.project.as_path());
        assert!(bench.runs("git", project, &["status"]));
        assert!(bench.runs("git", None, &["--version"]));
        assert!(!bench.runs("git", None, &["status"]));
        assert!(!bench.runs("git", Some(bench.folder.path()), &["status"]));
        for command in ["claude", "gh", "taskkill", "pwsh", "git.cmd", "./git"] {
            assert!(!bench.runs(command, project, &["--version"]), "{command}");
        }
        let line = SpawnOptions {
            cwd: Some(bench.project.display().to_string()),
            shell: true,
            ..SpawnOptions::default()
        };
        let mut child = bench.programs.spawn("git", &[], &line);
        assert!(matches!(child.events.try_recv(), Ok(ChildEvent::Failed(_))));
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn refuses_a_path_outside_the_test_projects_wherever_it_stands() {
        let bench = bench();
        let project = Some(bench.project.as_path());
        let outside = bench.folder.path().join("real").display().to_string();
        let beside = bench.project.with_file_name("beside").display().to_string();
        assert!(bench.runs("git", project, &["worktree", "add", &beside]));
        assert!(bench.runs("git", project, &["worktree", "add", "../beside"]));
        assert!(bench.runs("git", project, &["log", "main..topic"]));
        assert!(bench.runs("git", project, &["commit", "-m", &outside]));
        let git_dir = format!("--git-dir={outside}");
        for args in [
            &["-C", outside.as_str(), "status"][..],
            &["worktree", "add", &outside],
            &["worktree", "add", "../../../real"],
            &[&git_dir, "status"],
            &["config", "--global", "user.name", "somebody"],
        ] {
            assert!(!bench.runs("git", project, args), "{args:?}");
        }
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn a_preview_copies_its_own_worktree_and_works_in_the_copy() {
        let mut bench = bench();
        let text = |path: &Path| path.display().to_string();
        let worktree = text(&bench.folder.path().join("real"));
        let (copy, other) = (
            text(&bench.project),
            text(&bench.folder.path().join("other")),
        );
        let clone = |from: &str, to: &str| {
            let args = ["clone", "--no-checkout", "--local", from, to];
            args.map(str::to_owned)
        };
        let runs = |bench: &Bench, folder: Option<&str>, args: &[String]| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            bench.runs("git", folder.map(Path::new), &args)
        };
        let places = [None, Some(worktree.as_str())];
        for place in places {
            assert!(
                !runs(&bench, place, &clone(&worktree, &copy)),
                "this is no preview"
            );
        }
        bench.programs = bench.programs.previews(Some(worktree.clone()));
        for place in places {
            assert!(runs(&bench, place, &clone(&worktree, &copy)));
            assert!(!runs(&bench, place, &clone(&other, &copy)));
            assert!(!runs(&bench, place, &clone(&worktree, &other)));
            assert!(!runs(&bench, place, &clone(&worktree, &copy)[..4]));
        }
        assert!(!runs(&bench, Some(&other), &clone(&worktree, &copy)));
        assert!(!bench.runs("git", Some(Path::new(&worktree)), &["status"]));
        assert!(bench.runs("git", None, &["-C", &copy, "reset", "--hard", "HEAD"]));
        assert!(!bench.runs("git", None, &["-C", &worktree, "reset", "--hard", "HEAD"]));
        assert!(!bench.runs("git", None, &["-C", &copy, "-C", &worktree, "status"]));
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn a_commit_reads_its_text_from_the_cores_own_folder_alone() {
        let bench = bench();
        let project = Some(bench.project.as_path());
        let texts = bench.folder.path().join("texts");
        fs::create_dir_all(&texts).unwrap();
        fs::write(texts.join("message"), "A commit").unwrap();
        fs::write(bench.folder.path().join("real"), "a secret").unwrap();
        let commit = |file: PathBuf| {
            let file = file.display().to_string();
            bench.runs("git", project, &["commit", "-F", &file])
        };
        assert!(commit(texts.join("message")));
        assert!(!commit(texts.join("not there")));
        assert!(!commit(texts.join("..").join("real")));
        let texts = texts.display().to_string();
        assert!(!bench.runs("git", project, &["-C", &texts, "status"]));
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn refuses_a_repository_that_is_elsewhere() {
        let bench = bench();
        let project = Some(bench.project.as_path());
        let marker = bench.project.join(".git");
        let real = bench.folder.path().join("real");
        fs::create_dir_all(real.join("worktrees")).unwrap();
        fs::write(
            &marker,
            format!("gitdir: {}\n", real.join("worktrees").display()),
        )
        .unwrap();
        assert!(!bench.runs("git", project, &["status"]));

        let own = bench.project.with_file_name("own");
        fs::create_dir_all(&own).unwrap();
        fs::write(&marker, "gitdir: ../own").unwrap();
        assert!(bench.runs("git", project, &["status"]));
        fs::write(own.join("commondir"), real.display().to_string()).unwrap();
        assert!(!bench.runs("git", project, &["status"]));
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn git_never_looks_above_the_test_projects() {
        let bench = bench();
        let mut options = SpawnOptions {
            cwd: Some(bench.project.display().to_string()),
            ..SpawnOptions::default()
        };
        options
            .env
            .insert("GIT_DIR".to_owned(), "elsewhere".to_owned());
        options
            .env
            .insert(CEILING.to_owned(), bench.project.display().to_string());
        bench
            .programs
            .spawn("git", &["status".to_owned()], &options);
        let (_, started) = lock(&bench.started.asked).pop().unwrap();
        assert!(!started.env.contains_key("GIT_DIR"));
        let ceilings: Vec<PathBuf> = env::split_paths(&started.env[CEILING]).collect();
        let projects = bench.project.parent().unwrap().to_path_buf();
        assert_eq!(ceilings, [projects, bench.project.clone()]);
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn no_option_and_no_setting_starts_a_program() {
        let bench = bench();
        let project = Some(bench.project.as_path());
        for args in [
            &["-c", "core.quotepath=false", "diff", "main"][..],
            &["switch", "-c", "core.pager", "main"],
            &["ls-files", "--exclude-standard"],
            &["config", "--get", "checkout.workers"],
            &["rev-parse", "--git-dir"],
            &[
                "sparse-checkout",
                "set",
                "--no-cone",
                "/*",
                "!/.claude/commands/",
            ],
            &["fetch", "--no-auto-gc", "origin", "main"],
        ] {
            assert!(bench.runs("git", project, args), "{args:?}");
        }
        for args in [
            &["fetch", "origin", "--upload-pack=calc"][..],
            &["fetch", "origin", "--upload-p", "calc"],
            &["push", "origin", "--receive-pack=calc"],
            &["push", "origin", "--exec=calc"],
            &["--exec-path=calc", "status"],
            &["-c", "core.sshCommand=calc", "fetch"],
            &[
                "-c",
                "core.quotepath=false",
                "-c",
                "alias.status=!calc",
                "status",
            ],
            &["--config-env=core.pager=HOME", "log"],
            &["-C", "src", "-c", "core.pager=calc", "log"],
            &["--git-dir", ".git", "-c", "core.pager=calc", "log"],
            &["--work-tree=src", "status"],
            &["config", "--glob", "user.name", "somebody"],
        ] {
            assert!(!bench.runs("git", project, args), "{args:?}");
        }
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn a_part_of_a_path_does_not_lead_out() {
        let bench = bench();
        let project = Some(bench.project.as_path());
        let real = bench.folder.path().join("real");
        for made in [&real, &bench.project.join("src")] {
            fs::create_dir_all(made).unwrap();
        }
        let (real_text, away) = (real.display(), bench.project.join("away"));
        kangentic_agent_common::files::SystemFiles
            .make_link(
                &real_text.to_string(),
                &away.display().to_string(),
                LinkKind::Junction,
            )
            .unwrap();
        for named in [
            "src/main.rs",
            "main:src/main.rs",
            "origin/main",
            "gone/new",
            "@{u}",
        ] {
            assert!(bench.runs("git", project, &["add", "--", named]), "{named}");
        }
        let rooted = real.strip_prefix(real.ancestors().last().unwrap()).unwrap();
        let rooted = format!("/{}", rooted.display());
        let address = format!("file:///{}", real.display());
        for named in ["away", "away/secret", rooted.as_str(), address.as_str()] {
            assert!(
                !bench.runs("git", project, &["add", "--", named]),
                "{named}"
            );
        }
        let option = "--output=away/secret";
        assert!(!bench.runs("git", project, &["diff", option]));
        if cfg!(windows) {
            let drive = &bench.project.display().to_string()[..2];
            let inside = format!("{drive}src");
            assert!(bench.runs("git", project, &["add", &inside]), "{inside}");
            let outside = format!("{drive}away");
            assert!(!bench.runs("git", project, &["add", &outside]), "{outside}");
        }
    }

    /// The kinds of remote that a Git started now may talk to. `None` when it does not start.
    fn protocols(bench: &Bench) -> Option<String> {
        if !bench.runs("git", Some(&bench.project), &["fetch"]) {
            return None;
        }
        let (_, started) = lock(&bench.started.asked).pop().unwrap();
        Some(started.env[PROTOCOLS].clone())
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn a_folder_is_a_remote_only_inside_the_test_projects() {
        let bench = bench();
        let git = bench.project.join(".git");
        fs::create_dir_all(&git).unwrap();
        let says = |text: &str| fs::write(git.join("config"), text).unwrap();
        let has_file = || {
            protocols(&bench)
                .unwrap()
                .split(':')
                .any(|kind| kind == "file")
        };
        assert!(!has_file());
        says("[remote \"origin\"]\n\turl = https://example.com/a.git\n");
        assert!(!has_file());
        says("[remote \"origin\"]\n\turl = ../remote.git\n");
        assert!(has_file());
        says("[remote \"origin\"]\n\turl = ../remote.git\n[remote \"b\"]\n\turl = ../../../real\n");
        assert!(!has_file());
        says("[remote \"origin\"]\n\turl = ../remote.git\n[url \"/real\"]\n\tinsteadOf = x\n");
        assert!(!has_file());
        assert!(!protocols(&bench).unwrap().contains("ext"));
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn a_repository_has_its_files_inside_the_test_projects() {
        let bench = bench();
        let real = bench.folder.path().join("real");
        let away = format!(
            "[core]\n\tworktree = {}\n",
            real.display().to_string().replace('\\', "/")
        );
        let git = bench.project.join(".git");
        fs::create_dir_all(&git).unwrap();
        for file in ["config", "config.worktree"] {
            let file = git.join(file);
            for (text, runs) in [
                ("[core]\n\tworktree = ../\n", true),
                (&away, false),
                ("[core]\n\tworktree = ../../../../real\n", false),
                ("[include]\n\tpath = more\n", false),
            ] {
                fs::write(&file, text).unwrap();
                assert_eq!(protocols(&bench).is_some(), runs, "{text}");
            }
            fs::remove_file(&file).unwrap();
        }

        // A folder `.git` with nothing in it is no repository, and Git goes on above it.
        let below = bench.project.join("below");
        fs::create_dir_all(below.join(".git")).unwrap();
        fs::write(git.join("config"), &away).unwrap();
        assert!(!bench.runs("git", Some(&below), &["status"]));

        let bare = bench.project.with_file_name("bare");
        fs::create_dir_all(bare.join("objects")).unwrap();
        fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert!(bench.runs("git", Some(&bare), &["status"]));
        fs::write(bare.join("config"), &away).unwrap();
        assert!(!bench.runs("git", Some(&bare), &["status"]));
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn only_the_variables_of_the_port_reach_git() {
        let bench = bench();
        let mut options = SpawnOptions {
            cwd: Some(bench.project.display().to_string()),
            ..SpawnOptions::default()
        };
        for name in [
            "GIT_CONFIG_COUNT",
            "git_ssh_command",
            PROTOCOLS,
            "GIT_TERMINAL_PROMPT",
            "GITHUB",
        ] {
            options.env.insert(name.to_owned(), "0".to_owned());
        }
        bench
            .programs
            .spawn("git", &["status".to_owned()], &options);
        let (_, started) = lock(&bench.started.asked).pop().unwrap();
        let names = started.env.keys().map(String::as_str);
        let mut names: Vec<&str> = names
            .filter(|name| name.to_ascii_uppercase().starts_with("GIT_"))
            .collect();
        names.sort_unstable();
        assert_eq!(names, [PROTOCOLS, CEILING, "GIT_TERMINAL_PROMPT"]);
        assert_ne!(started.env[PROTOCOLS], "0");
        assert_eq!(started.env["GITHUB"], "0");
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn one_that_is_to_be_ended_runs_on_and_its_caller_does_not_wait() {
        let bench = bench();
        let options = SpawnOptions {
            cwd: Some(bench.project.display().to_string()),
            ..SpawnOptions::default()
        };
        let mut child = bench.programs.spawn("git", &["fetch".to_owned()], &options);
        assert_eq!(child.handle.pid(), None);
        assert!(child.handle.kill(Signal::Kill));
        assert!(!child.handle.kill(Signal::Kill));
        assert!(matches!(
            child.events.recv().await,
            Some(ChildEvent::Exit(_))
        ));
        assert!(matches!(
            child.events.recv().await,
            Some(ChildEvent::Close(_))
        ));
        assert_eq!(
            child.handle.exit_status().signal.as_deref(),
            Some("SIGTERM")
        );

        let target = SignalTarget::Process(4);
        assert!(bench.programs.signal(target, Some(Signal::Kill)).is_err());
        assert!(bench.programs.signal(target, None).is_ok());
        assert_eq!(*lock(&bench.started.signals), [None]);
    }

    /// A git that takes its input and is over with it.
    #[derive(Default)]
    struct Reading(Mutex<(Vec<u8>, bool)>);

    impl ChildHandle for Reading {
        fn pid(&self) -> Option<u32> {
            Some(4)
        }

        fn exit_status(&self) -> ExitStatus {
            ExitStatus {
                code: lock(&self.0).1.then_some(0),
                signal: None,
            }
        }

        fn write_stdin(&self, chunk: &[u8]) {
            lock(&self.0).0.extend(chunk);
        }

        fn end_stdin(&self) {
            lock(&self.0).1 = true;
        }

        fn kill(&self, _signal: Signal) -> bool {
            panic!("nothing ends a process")
        }
    }

    // runs-here: what would be written to or stopped is a fake that only notes it.
    #[tokio::test]
    async fn one_that_nobody_may_end_gets_its_input_and_keeps_its_own_end() {
        let git = Arc::new(Reading::default());
        let child = left_alone(Child {
            handle: git.clone(),
            events: mpsc::unbounded_channel().1,
        });
        child.handle.write_stdin(b"a text");
        assert_eq!(child.handle.exit_status().code, None);
        child.handle.end_stdin();
        assert_eq!(*lock(&git.0), (b"a text".to_vec(), true));
        assert!(!child.handle.kill(Signal::Kill), "it is over already");
        assert_eq!(child.handle.exit_status().code, Some(0));
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn nothing_ends_a_tree_and_a_git_ends_only_where_that_was_said() {
        let mut bench = bench();
        let project = Some(bench.project.as_path());
        let git = |bench: &Bench| {
            let options = SpawnOptions {
                cwd: Some(bench.project.display().to_string()),
                ..SpawnOptions::default()
            };
            bench.programs.spawn("git", &["fetch".to_owned()], &options)
        };
        // Without its number nobody can go around the fence.
        assert_eq!(git(&bench).handle.pid(), None);
        let mut refused = bench.programs.end_tree(4);
        let first = refused.events.try_recv().unwrap();
        assert!(
            matches!(&first, ChildEvent::Failed(error) if error.code.as_deref() == Some("EPERM")),
            "{first:?}"
        );
        assert_eq!(refused.handle.pid(), None);
        assert!(!refused.handle.kill(Signal::Kill));
        refused.handle.write_stdin(b"x");
        refused.handle.end_stdin();
        assert_eq!(refused.handle.exit_status().code, Some(-1));
        assert!(lock(&bench.started.signals).is_empty());
        assert!(bench.runs("git", project, &["status"]));

        bench.programs = bench.programs.may_be_ended();
        assert_eq!(git(&bench).handle.pid(), Some(4));

        bench.programs.git = None;
        let before = lock(&bench.started.asked).len();
        let missing = git(&bench).events.try_recv().unwrap();
        assert!(
            matches!(&missing, ChildEvent::Failed(error) if error.message == "spawn git ENOENT"),
            "{missing:?}"
        );
        assert_eq!(lock(&bench.started.asked).len(), before);
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn an_argument_is_taken_for_what_git_takes_it_for() {
        let bench = bench();
        let project = Some(bench.project.as_path());
        let own = bench.programs.git().unwrap().display().to_string();
        assert!(bench.runs(&own, project, &["status"]));
        // Only `-C` names the folder that Git works in.
        let named = bench.project.display().to_string();
        assert!(bench.runs("git", None, &["-C", &named, "status"]));
        assert!(!bench.runs("git", None, &["add", &named, "status"]));
        // What a worktree is checked out with is a path everywhere else.
        let pattern = WORKTREE_SPARSE_PATTERNS[0];
        assert!(bench.runs("git", project, &["sparse-checkout", "set", pattern]));
        assert!(!bench.runs("git", project, &["add", pattern]));
        // Behind the command `-c` makes a branch, and what follows can be a folder.
        assert!(bench.runs("git", project, &["switch", "-c", "topic"]));
        assert!(!bench.runs("git", project, &["clone", "-c", "../../../real"]));
        // A name with `=` in it is a path from its start on, and a folder above is one too.
        assert!(!bench.runs("git", project, &["add", "../../../real=src/file"]));
        assert!(!bench.runs("git", project, &["add", "../.."]));
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[tokio::test]
    async fn an_address_an_input_and_a_drive_are_looked_at_as_paths() {
        let bench = bench();
        let project = Some(bench.project.as_path());
        let address = |path: &Path| {
            let path = path.display().to_string().replace('\\', "/");
            format!("file:///{}", path.trim_start_matches('/'))
        };
        let (beside, outside) = (
            bench.project.with_file_name("beside"),
            bench.folder.path().join("real"),
        );
        let adds = |url: &str| bench.runs("git", project, &["remote", "add", "far", url]);
        assert!(adds(&address(&beside)) && !adds(&address(&outside)));
        // The empty side of a comparison with a new file.
        assert!(bench.runs("git", project, &["diff", "--no-index", "/dev/null", "new"]));

        let reads = |file: &Path| {
            let options = SpawnOptions {
                cwd: Some(bench.project.display().to_string()),
                stdin_file: Some(file.display().to_string()),
                ..SpawnOptions::default()
            };
            let args = ["apply".to_owned()];
            let mut child = bench.programs.spawn("git", &args, &options);
            !matches!(child.events.try_recv(), Ok(ChildEvent::Failed(_)))
        };
        assert!(reads(Path::new("a.patch")) && !reads(&outside));

        if cfg!(windows) {
            let own = drive_of(&bench.project).unwrap();
            for letter in (b'A'..=b'Z').filter(|&letter| letter != own) {
                let named = format!("{}:name", char::from(letter));
                // Without such a drive it can only be a branch, or a file of a commit.
                let is_there = Path::new(&format!(r"{}:\", char::from(letter))).exists();
                assert_eq!(
                    bench.runs("git", project, &["log", &named]),
                    !is_there,
                    "{named}"
                );
            }
        }
        assert_eq!(drive_of(Path::new("src")), None);
        assert_eq!(drive_of(Path::new(r"\\server\share\a")), None);
    }

    #[test]
    fn finds_git_only_in_whole_paths() {
        let folder = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "git.exe" } else { "git" };
        fs::write(folder.path().join(name), "").unwrap();
        let search = env::join_paths([Path::new("bin"), folder.path()]).unwrap();
        assert_eq!(find_git(&search), Some(folder.path().join(name)));
        assert_eq!(find_git(OsStr::new(".")), None);
    }
}
