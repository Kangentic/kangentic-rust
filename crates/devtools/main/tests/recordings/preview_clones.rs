//! The cases of `tests/unit/preview-git-isolation.test.ts`, `preview-clone-fill-marker.test.ts` and
//! `preview-team-config-checkout.test.ts`, with git in repositories of the test's own.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::{
    child_process_env_over, process_environment, variable,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecOutput, HostExecRequest,
};
use kangentic_devtools::preview::clones::{
    PreviewAgents, PreviewCloneParts, PreviewClones, PreviewGit,
};
use kangentic_shared_types::Project;
use tokio::time::{Instant, sleep, timeout};

use crate::fakes::{Log, TestData, memory};

/// Every folder an agent was told of.
#[derive(Default)]
pub struct Agents {
    told: Mutex<Vec<String>>,
    /// Whether the agent's settings take no folder.
    refuse: AtomicBool,
    /// Whether it takes the answer about instructions from outside too.
    declines: AtomicBool,
}

#[async_trait]
impl PreviewAgents for Agents {
    async fn ensure_trust(&self, agent: &str, folder: &str) -> Result<(), String> {
        self.told
            .lock()
            .unwrap()
            .push(format!("trust {agent} {folder}"));
        match self.refuse.load(Ordering::SeqCst) {
            true => Err("the settings are locked".to_owned()),
            false => Ok(()),
        }
    }

    async fn decline_external_instruction_imports(
        &self,
        agent: &str,
        folder: &str,
    ) -> Result<(), String> {
        self.told
            .lock()
            .unwrap()
            .push(format!("decline {agent} {folder}"));
        match self.declines.load(Ordering::SeqCst) {
            true => Ok(()),
            false => Err("a clone is made all the same".to_owned()),
        }
    }
}

struct Rig {
    test: TestData,
    agents: Arc<Agents>,
    off_main: Arc<OffMain>,
    git: PreviewGit,
    clones: PreviewClones,
    /// The worktree the preview runs from.
    worktree: PathBuf,
}

pub fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(folder)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

pub fn repository(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    git(folder, &["init", "-b", "main"]);
    for (key, value) in [
        ("user.email", "dev@example.com"),
        ("user.name", "Dev"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
        // A newer git prunes worktrees behind a commit, and takes one that is only half made.
        ("maintenance.auto", "false"),
    ] {
        git(folder, &["config", key, value]);
    }
}

pub fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

const BOARD: &str = r#"{"version":1,"columns":[{"id":"one","name":"To Do"}]}"#;

impl Rig {
    fn new() -> Self {
        let test = TestData::new();
        let worktree = test.folder.path().join("worktree");
        repository(&worktree);
        fs::write(worktree.join("kangentic.json"), BOARD).unwrap();
        fs::write(worktree.join("tracked.txt"), "committed\n").unwrap();
        git(&worktree, &["add", "."]);
        git(&worktree, &["commit", "-m", "init"]);
        let platform = Platform::current();
        let off_main = Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None));
        let preview_git = PreviewGit {
            off_main: Arc::clone(&off_main),
            environment: process_environment(),
            platform,
        };
        let agents = Arc::new(Agents::default());
        let clones = PreviewClones::new(PreviewCloneParts {
            app: test.data.clone(),
            git: preview_git.clone(),
            agents: Arc::clone(&agents) as Arc<dyn PreviewAgents>,
            files: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
        });
        Self {
            test,
            agents,
            off_main,
            git: preview_git,
            clones,
            worktree,
        }
    }

    /// The same with other files and another environment for git.
    fn clones_with(&self, files: Arc<dyn Files>) -> PreviewClones {
        PreviewClones::new(PreviewCloneParts {
            app: self.test.data.clone(),
            git: self.git.clone(),
            agents: Arc::clone(&self.agents) as Arc<dyn PreviewAgents>,
            files,
            clock: Arc::new(SystemClock),
        })
    }

    fn folder(&self, name: &str) -> PathBuf {
        Path::new(&self.clones.root().unwrap()).join(name)
    }

    /// Answers every start of git from now on, and starts nothing.
    fn answer(&self, answer: impl Fn(&[String]) -> Result<(), String> + Send + Sync + 'static) {
        let executor = move |request: HostExecRequest, _| {
            let ExecCommand::File { file, args } = request.command else {
                panic!("a line of the shell")
            };
            assert_eq!(file, "git");
            let answer = answer(&args).map(|()| ExecOutput::default());
            let answer = answer.map_err(ExecError::Other);
            Box::pin(async { answer }) as _
        };
        self.off_main.set_executor(Some(Arc::new(executor)));
    }

    fn projects(&self) -> Vec<Project> {
        self.test
            .data
            .with_projects(|projects| projects.list())
            .unwrap()
    }
}

// runs-here: it starts only git, in repositories of its own.
#[tokio::test]
async fn makes_a_project_of_a_clone_and_fills_it_once() {
    let rig = Rig::new();
    let worktree = text(&rig.worktree);
    // What a cleanup left of an earlier clone.
    let leftover = rig.folder("project-1").join(".claude");
    fs::create_dir_all(&leftover).unwrap();
    fs::write(leftover.join("settings.json"), "{}").unwrap();

    let first = rig.clones.create(&worktree).await.unwrap();
    let folder = PathBuf::from(&first.path);
    assert_eq!(folder, rig.folder("project-1"));
    assert_eq!(first.name, "Project 1");
    assert_eq!(first.default_agent, "claude");
    assert_eq!(first.default_model.as_deref(), Some("haiku"));
    assert_eq!(first.default_effort.as_deref(), Some("low"));
    assert!(!leftover.exists());
    // Only the board is there before the fill.
    assert_eq!(read(folder.join("kangentic.json")), BOARD);
    assert!(read(folder.join("kangentic.local.json")).contains("\"modelOverride\": \"haiku\""));
    assert!(!folder.join("tracked.txt").exists());
    assert_eq!(
        rig.test.data.databases.open_project_ids(),
        std::slice::from_ref(&first.id)
    );
    let told = [
        format!("trust claude {}", first.path),
        format!("decline claude {}", first.path),
    ];
    assert_eq!(*rig.agents.told.lock().unwrap(), told);

    let second = rig.clones.create(&worktree).await.unwrap();
    let names = |projects: Vec<Project>| -> Vec<String> {
        projects.into_iter().map(|project| project.name).collect()
    };
    assert_eq!(second.name, "Project 2");
    assert_eq!(names(rig.projects()), ["Project 1", "Project 2"]);

    // A stale lock makes git refuse, and a fill that failed is tried again.
    let (marker, index_lock) = (
        folder.join(".git").join("kangentic-preview-filled"),
        folder.join(".git").join("index.lock"),
    );
    fs::write(&index_lock, "").unwrap();
    rig.clones.fill(&first.path).await;
    assert!(!marker.exists() && !folder.join("tracked.txt").exists());
    fs::remove_file(&index_lock).unwrap();
    rig.clones.fill(&first.path).await;
    assert!(marker.exists());
    assert_eq!(read(folder.join("tracked.txt")), "committed\n");
    // After a restart in the app an agent may have changed the clone.
    fs::write(folder.join("tracked.txt"), "an agent's edit\n").unwrap();
    rig.clones.fill(&first.path).await;
    assert_eq!(read(folder.join("tracked.txt")), "an agent's edit\n");

    // The next launch takes the clone and its project, and removes the rows an earlier one left twice.
    let input = serde_json::json!({ "name": "Project 1", "path": first.path });
    let input = serde_json::from_value(input).unwrap();
    let twice = rig
        .test
        .data
        .with_projects(|projects| projects.create(&input));
    let twice = twice.unwrap();
    let relaunched = rig.clones_with(Arc::new(SystemFiles));
    let adopted = relaunched.create(&worktree).await.unwrap();
    // The first of the list stays, which is the newest.
    assert_eq!(adopted.id, twice.id);
    assert_eq!(names(rig.projects()), ["Project 2", "Project 1"]);
    assert_eq!(read(folder.join("tracked.txt")), "an agent's edit\n");
}

// runs-here: it starts only git, in repositories of its own.
#[tokio::test]
async fn never_reaches_a_repository_above_the_clone() {
    let rig = Rig::new();
    let outer = &rig.worktree;
    fs::write(outer.join("tracked.txt"), "uncommitted work\n").unwrap();
    fs::write(outer.join("staged.txt"), "staged work\n").unwrap();
    git(outer, &["add", "staged.txt"]);
    let bare = outer
        .join(".kangentic")
        .join("preview-projects")
        .join("project-1");
    fs::create_dir_all(&bare).unwrap();
    // Without this the test could pass because git finds nothing there anyway.
    assert!(git(&bare, &["rev-parse", "--show-toplevel"]).ends_with("worktree"));

    rig.clones.fill(&text(&bare)).await;
    assert_eq!(read(outer.join("tracked.txt")), "uncommitted work\n");
    assert_eq!(
        git(outer, &["diff", "--cached", "--name-only"]),
        "staged.txt"
    );
    let find = ["rev-parse", "--show-toplevel"];
    assert!(rig.git.run(&text(&bare), &find, &[]).await.is_err());
    // A caller cannot lift it.
    let lifted = [("GIT_CEILING_DIRECTORIES", "")];
    assert!(rig.git.run(&text(&bare), &find, &lifted).await.is_err());

    // A task's worktree, whose `.git` is a file, is found.
    let task = outer.join(".kangentic").join("worktrees").join("1");
    git(outer, &["worktree", "add", "-b", "task", &text(&task)]);
    let found = rig.git.run(&text(&task), &find, &[]).await.unwrap();
    assert!(found.stdout.trim().ends_with("worktrees/1"), "{found:?}");

    let dated = rig.test.folder.path().join("dated");
    repository(&dated);
    let date = "2020-01-02T03:04:05.000Z";
    let dates = [("GIT_AUTHOR_DATE", date), ("GIT_COMMITTER_DATE", date)];
    let commit = ["commit", "--allow-empty", "-m", "backdated"];
    rig.git.run(&text(&dated), &commit, &dates).await.unwrap();
    assert_eq!(
        git(&dated, &["log", "-1", "--format=%at %ct"]),
        "1577934245 1577934245"
    );
}

/// The board's file is checked out before the project is made, because its first columns come from that file.
// runs-here: git is a closure here, and only the repository of the test is made with a real one.
#[tokio::test]
async fn takes_the_file_of_the_board_before_the_project_has_columns() {
    let rig = Rig::new();
    let checkouts = Arc::new(Mutex::new(Vec::new()));
    let (seen, data) = (Arc::clone(&checkouts), rig.test.data.clone());
    rig.answer(move |args| match args[0].as_str() {
        "clone" => {
            let folder = Path::new(args.last().unwrap()).join(".git");
            fs::create_dir_all(folder).map_err(|error| error.to_string())
        }
        "checkout" => {
            let projects = data.with_projects(|projects| projects.list()).unwrap();
            let asked = (args.last().unwrap().clone(), projects.len());
            seen.lock().unwrap().push(asked);
            Ok(())
        }
        _ => Err("nothing else is asked".to_owned()),
    });
    rig.clones.create(&text(&rig.worktree)).await.unwrap();
    let expected = [("kangentic.json".to_owned(), 0)];
    assert_eq!(*checkouts.lock().unwrap(), expected);
    assert_eq!(rig.projects().len(), 1);
}

// runs-here: git is a closure here, and only the repository of the test is made with a real one.
#[tokio::test(start_paused = true)]
async fn tries_a_clone_three_times_with_a_wait_between() {
    let rig = Rig::new();
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&attempts);
    rig.answer(move |args| {
        let folder = Path::new(args.last().unwrap());
        assert_eq!(args[..3], ["clone", "--no-checkout", "--local"]);
        seen.lock().unwrap().push(folder.exists());
        fs::create_dir_all(folder.join("partial")).unwrap();
        Err("fatal: hardlink different from source".to_owned())
    });
    let started = Instant::now();
    let error = rig.clones.create(&text(&rig.worktree)).await.unwrap_err();
    assert_eq!(error.to_string(), "fatal: hardlink different from source");
    // What one attempt left is gone before the next.
    assert_eq!(*attempts.lock().unwrap(), [false, false, false]);
    assert_eq!(started.elapsed().as_secs(), 8);
    // The preview opens nothing, and above all not the worktree itself.
    assert!(rig.projects().is_empty());

    // The number of a project that failed is not given again.
    let seen = Arc::clone(&attempts);
    rig.answer(move |args| {
        seen.lock().unwrap().push(false);
        match args[0].as_str() {
            "clone" if seen.lock().unwrap().len() == 4 => Err("once".to_owned()),
            "clone" => {
                let folder = Path::new(args.last().unwrap()).join(".git");
                fs::create_dir_all(folder).map_err(|error| error.to_string())
            }
            _ => Err("no board".to_owned()),
        }
    });
    let project = rig.clones.create(&text(&rig.worktree)).await.unwrap();
    assert_eq!(project.name, "Project 2");
    assert!(
        !Path::new(&project.path)
            .join("kangentic.local.json")
            .exists()
    );
}

// runs-here: it starts only git, in repositories of its own.
#[tokio::test]
async fn fills_a_new_project_in_the_background() {
    let rig = Rig::new();
    // A plain file is in the way of the clone, and the agent takes no folder.
    fs::create_dir_all(rig.clones.root().unwrap()).unwrap();
    fs::write(rig.folder("project-1"), "a file").unwrap();
    rig.agents.refuse.store(true, Ordering::SeqCst);
    let project = rig
        .clones
        .create_and_fill(&text(&rig.worktree))
        .await
        .unwrap();
    // One that refuses is asked nothing more.
    let told = [format!("trust claude {}", project.path)];
    assert_eq!(*rig.agents.told.lock().unwrap(), told);
    let marker = Path::new(&project.path)
        .join(".git")
        .join("kangentic-preview-filled");
    let filled = async {
        while !marker.exists() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(60), filled).await.unwrap();
    assert_eq!(
        read(Path::new(&project.path).join("tracked.txt")),
        "committed\n"
    );
}

// runs-here: git is a closure here, and only the repository of the test is made with a real one.
#[tokio::test(start_paused = true)]
async fn names_the_failed_clone_when_what_it_left_cannot_be_cleared() {
    let rig = Rig::new();
    let files = memory(&BTreeMap::new());
    let (left, attempts) = (Arc::clone(&files), Arc::new(AtomicUsize::default()));
    let counted = Arc::clone(&attempts);
    rig.answer(move |args| {
        counted.fetch_add(1, Ordering::SeqCst);
        let folder = args.last().unwrap();
        left.write(folder, b"a part").unwrap();
        left.hold(folder);
        Err("fatal: the clone".to_owned())
    });
    let clones = rig.clones_with(files);
    let started = Instant::now();
    let error = clones.create(&text(&rig.worktree)).await.unwrap_err();
    assert_eq!(error.to_string(), "fatal: the clone");
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    // The wait for the next attempt, and five more tries that each wait 200 ms longer.
    assert_eq!(started.elapsed(), Duration::from_secs(4 + 3));
}

// runs-here: git is a closure here, and only the repository of the test is made with a real one.
#[tokio::test]
async fn fills_again_when_the_marker_was_not_written() {
    let rig = Rig::new();
    let resets = Arc::new(AtomicUsize::default());
    let counted = Arc::clone(&resets);
    rig.answer(move |args| {
        assert_eq!(args, ["reset", "--hard", "HEAD"]);
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    // It has no `.git` for the marker.
    let folder = rig.test.folder.path().join("bare");
    fs::create_dir_all(&folder).unwrap();
    for times in [1, 2] {
        rig.clones.fill(&text(&folder)).await;
        assert_eq!(resets.load(Ordering::SeqCst), times);
    }
}

/// The order of `runPreviewGit`: what the app was started with, then the folder above the clone.
// runs-here: git is a closure here, and only the repository of the test is made with a real one.
#[tokio::test]
async fn keeps_the_ceilings_the_app_was_started_with() {
    let mut rig = Rig::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    let executor = move |request: HostExecRequest, _| {
        let environment = request.options.env.unwrap();
        let ceiling = variable(&environment, "GIT_CEILING_DIRECTORIES", Platform::current());
        kept.lock().unwrap().push(ceiling.unwrap().to_owned());
        Box::pin(async { Ok(ExecOutput::default()) }) as _
    };
    rig.off_main.set_executor(Some(Arc::new(executor)));
    let folder = rig.test.folder.path().join("clones").join("one");
    let above = text(folder.parent().unwrap());
    let separator = if cfg!(windows) { ";" } else { ":" };
    for (inherited, expected) in [
        ("/outer", format!("/outer{separator}{above}")),
        ("", above.clone()),
    ] {
        rig.git.environment = child_process_env_over(
            &process_environment(),
            [("GIT_CEILING_DIRECTORIES", Some(inherited))],
        );
        rig.git.run(&text(&folder), &["status"], &[]).await.unwrap();
        assert_eq!(seen.lock().unwrap().pop(), Some(expected));
    }
}

/// The original leaves a column in plan mode. A preview with a real agent takes that out too. A board that names
/// no column by id, or that cannot be read, gets no file beside it, and only the second is worth a warning.
// runs-here: git is a closure here, and only the repository of the test is made with a real one.
#[tokio::test]
async fn writes_the_file_of_this_computer_for_the_columns_of_the_board() {
    let log = Log::listen();
    let rig = Rig::new();
    rig.agents.declines.store(true, Ordering::SeqCst);
    let board = Arc::new(Mutex::new(String::new()));
    let given = Arc::clone(&board);
    let executor = move |request: HostExecRequest, _| {
        let ExecCommand::File { args, .. } = request.command else {
            panic!("a line of the shell")
        };
        match args[0].as_str() {
            "clone" => fs::create_dir_all(Path::new(args.last().unwrap()).join(".git")).unwrap(),
            _ => {
                let folder = PathBuf::from(request.options.cwd.unwrap());
                fs::write(folder.join("kangentic.json"), &*given.lock().unwrap()).unwrap();
            }
        }
        Box::pin(async { Ok(ExecOutput::default()) }) as _
    };
    rig.off_main.set_executor(Some(Arc::new(executor)));
    let strict = rig.clones_with(Arc::new(SystemFiles)).without_plan_mode();
    let worktree = text(&rig.worktree);
    let local = async |clones: &PreviewClones, text: &str| {
        *board.lock().unwrap() = text.to_owned();
        let project = clones.create(&worktree).await.unwrap();
        fs::read_to_string(Path::new(&project.path).join("kangentic.local.json")).ok()
    };
    let plan = r#"{"columns":[{"id":"a","permissionMode":"plan"}]}"#;

    let written = local(&strict, plan).await.unwrap();
    assert!(
        written.contains("\"permissionMode\": \"acceptEdits\""),
        "{written}"
    );
    assert_eq!(
        local(&strict, r#"{"columns":[{"name":"No id"}]}"#).await,
        None
    );
    let warned = log.holding("[DEV] Preview");
    assert!(warned.is_empty(), "{warned:?}");

    assert_eq!(local(&strict, "not a board").await, None);
    let warned = log.holding("[DEV] Preview cheap-model override failed for ");
    assert_eq!(warned.len(), 1, "{warned:?}");

    // The same board in a preview with a mock agent keeps its plan mode.
    let original = rig.clones_with(Arc::new(SystemFiles));
    let written = local(&original, plan).await.unwrap();
    assert!(!written.contains("permissionMode"), "{written}");
}
