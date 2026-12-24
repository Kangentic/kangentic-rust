//! The cases of `tests/unit/preview-git-isolation.test.ts`, `preview-clone-fill-marker.test.ts` and
//! `preview-team-config-checkout.test.ts`, with git in repositories of the test's own.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecOutput, HostExecRequest,
};
use kangentic_devtools::preview::clones::{PreviewAgents, PreviewCloneParts, PreviewClones, PreviewGit};
use kangentic_shared_types::Project;
use tokio::time::Instant;

use crate::fakes::TestData;

/// Every folder an agent was told of.
#[derive(Default)]
pub struct Agents(Mutex<Vec<String>>);

#[async_trait]
impl PreviewAgents for Agents {
    async fn ensure_trust(&self, agent: &str, folder: &str) -> Result<(), String> {
        self.0.lock().unwrap().push(format!("trust {agent} {folder}"));
        Ok(())
    }

    async fn decline_external_instruction_imports(&self, agent: &str, folder: &str) -> Result<(), String> {
        self.0.lock().unwrap().push(format!("decline {agent} {folder}"));
        Err("a clone is made all the same".to_owned())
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
        self.test.data.with_projects(|projects| projects.list()).unwrap()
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
    assert_eq!(*rig.agents.0.lock().unwrap(), told);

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
    let twice = rig.test.data.with_projects(|projects| projects.create(&input));
    let twice = twice.unwrap();
    let relaunched = PreviewClones::new(PreviewCloneParts {
        app: rig.test.data.clone(),
        git: rig.git.clone(),
        agents: Arc::clone(&rig.agents) as Arc<dyn PreviewAgents>,
        files: Arc::new(SystemFiles),
        clock: Arc::new(SystemClock),
    });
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
    assert_eq!(git(outer, &["diff", "--cached", "--name-only"]), "staged.txt");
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
    assert!(!Path::new(&project.path).join("kangentic.local.json").exists());
}
