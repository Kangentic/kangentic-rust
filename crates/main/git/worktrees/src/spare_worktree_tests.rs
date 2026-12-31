//! The cases of `tests/unit/spare-worktree-records.test.ts`, `spare-worktree-claim.test.ts` and
//! `spare-worktree-pool-lifecycle.test.ts` that are about the pool, on a real git. The scripts here only
//! write a file, or end.

use super::*;
use crate::test_support::{
    FakeWorktrees, FaultyDisk, LONG_ENOUGH, Log, Programs, Repository, branch_of, fake_worktrees,
    fake_worktrees_starting, git_in, origin_waits_until, waits_until,
};
use futures_util::FutureExt;
use kangentic_agent_common::Platform;
use kangentic_git_core::error::PlainError;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

const TASK: &str = "aaaa1111-0000-4000-8000-000000000000";
const BRANCH: &str = "fix-the-login-aaaa1111";
const SCRIPT: &str = "echo run>> runs.txt";

struct Fixture {
    repository: Repository,
    disk: FaultyDisk,
    fake: FakeWorktrees,
    pool: SpareWorktreePool,
}

fn inputs() -> SpareInputs {
    SpareInputs {
        base_branch: "main".to_owned(),
        init_script: SCRIPT.to_owned(),
        link_node_modules: false,
        copy_files: vec![".env".to_owned()],
        link_folders: Vec::new(),
    }
}

fn folders(names: &[&str]) -> ReferencedFolders {
    let names: HashSet<String> = names.iter().map(|name| (*name).to_owned()).collect();
    Arc::new(move || Ok(names.clone()))
}

/// What the project answers the loop.
struct Hooks {
    inputs: Mutex<Option<SpareInputs>>,
    is_broken: bool,
    asked: AtomicUsize,
    on_asked: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Hooks {
    fn with(inputs: Option<SpareInputs>) -> Arc<Self> {
        Arc::new(Self {
            inputs: Mutex::new(inputs),
            is_broken: false,
            asked: AtomicUsize::new(0),
            on_asked: Mutex::default(),
        })
    }
}

impl SpareProjectHooks for Hooks {
    fn inputs(&self) -> Result<Option<SpareInputs>, Cause> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let hook = self.on_asked.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        if self.is_broken {
            return Err(Arc::new(PlainError::new("the settings of Fix the login")));
        }
        Ok(self.inputs.lock().unwrap().clone())
    }

    fn referenced_folders(&self) -> Result<HashSet<String>, Cause> {
        Ok(HashSet::new())
    }
}

impl Fixture {
    fn new() -> Self {
        let repository = Repository::new();
        repository.write(".gitignore", ".kangentic/\n.env\nruns.txt\n");
        repository.commit_file("first");
        repository.write(".env", "secret");
        let disk = FaultyDisk::default();
        let fake = fake_worktrees(disk.clone());
        let pool = SpareWorktreePool::new(fake.worktrees.clone());
        Self {
            repository,
            disk,
            fake,
            pool,
        }
    }

    fn project(&self) -> String {
        self.repository.path()
    }

    fn path_of(&self, folder: &str) -> String {
        self.repository
            .at(&format!(".kangentic/worktrees/{folder}"))
    }

    fn has(&self, relative: &str) -> bool {
        self.repository.exists(&format!(".kangentic/{relative}"))
    }

    fn names_in(&self, folder: &str) -> Vec<String> {
        let folder = format!(".kangentic/{folder}");
        let mut names = if self.repository.exists(&folder) {
            self.repository.names_in(&folder)
        } else {
            Vec::new()
        };
        names.sort();
        names
    }

    fn records(&self) -> Vec<String> {
        self.names_in("spare-worktrees")
    }

    fn spares(&self) -> Vec<String> {
        self.names_in("worktrees")
    }

    fn plant(&self, file_name: &str, contents: &str) {
        self.repository
            .write(&format!(".kangentic/spare-worktrees/{file_name}"), contents);
    }

    /// Makes one, a second after the last.
    async fn build(&self, inputs: &SpareInputs) -> String {
        self.fake.clock.advance(1_000);
        let before = self.spares();
        let signal = CancellationToken::new();
        assert!(
            self.pool
                .build(&self.project(), inputs, &signal)
                .await
                .unwrap()
        );
        let made = self
            .spares()
            .into_iter()
            .find(|name| !before.contains(name));
        made.unwrap()
    }

    fn claim_of(&self) -> SpareClaim {
        SpareClaim {
            project_path: self.project(),
            task_id: TASK.to_owned(),
            task_title: "Fix the login".to_owned(),
            worktree_path: self.path_of("7"),
            inputs: inputs(),
            referenced_folders: folders(&[]),
            signal: None,
            on_progress: None,
            on_fetch_outcome: None,
        }
    }

    async fn claim(&self) -> Option<ClaimedSpare> {
        self.pool.claim(self.claim_of()).await.unwrap()
    }

    async fn request(&self, hooks: &Arc<Hooks>) {
        self.ask(hooks);
        self.pool.idle(&self.project()).await;
    }

    fn ask(&self, hooks: &Arc<Hooks>) {
        self.pool.request(&self.project(), Arc::clone(hooks) as _);
    }

    async fn sweep(&self, inputs: Option<&SpareInputs>, named: &[&str]) {
        let (project, named) = (self.project(), folders(named));
        self.pool.sweep(&project, inputs, &named).await.unwrap();
    }

    /// Those whose folder is there. The pool's own prune has 5 seconds, which a busy computer can use up, and
    /// that ends nothing.
    fn worktrees_git_knows(&self) -> usize {
        self.repository.git(&["worktree", "prune"]);
        self.repository.git(&["worktree", "list"]).lines().count()
    }
}

fn record(folder: &str) -> SpareRecord {
    SpareRecord {
        inputs: inputs(),
        folder: folder.to_owned(),
        built_at: "2026-10-31T12:00:00.000Z".to_owned(),
        install_ms: Some(27_500.0),
    }
}

#[test]
fn knows_the_name_of_a_spare() {
    for name in ["spare_0a1b2c3d", "spare_deadbeef", "spare_00000000"] {
        assert!(is_spare_worktree_folder(name));
    }
    for name in [
        "958",
        "fix-login-0a1b2c3d",
        "spare_0a1b2c3",
        "spare_0a1b2c3d4",
        "spare_0A1B2C3D",
        "spare_0a1b2c3g",
        "spare-0a1b2c3d",
        "xspare_0a1b2c3d",
        "spare_0a1b2c3d.json",
        "spare_",
    ] {
        assert!(!is_spare_worktree_folder(name), "{name}");
    }
}

#[tokio::test]
async fn writes_a_record_as_the_original_does_and_reads_it_back() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let worktrees = &fixture.fake.worktrees;
    for base in ["develop", "main"] {
        let mut written = record("spare_0a1b2c3d");
        written.inputs.base_branch = base.to_owned();
        worktrees
            .write_spare_record(&project, &written)
            .await
            .unwrap();
        assert_eq!(
            worktrees
                .read_spare_record(&project, "spare_0a1b2c3d")
                .await,
            Some(written)
        );
    }
    assert_eq!(fixture.records(), ["spare_0a1b2c3d.json"]);
    let path = fixture
        .repository
        .at(".kangentic/spare-worktrees/spare_0a1b2c3d.json");
    let expected = r#"{
  "baseBranch": "main",
  "initScript": "echo run>> runs.txt",
  "linkNodeModules": false,
  "copyFiles": [
    ".env"
  ],
  "linkFolders": [],
  "folder": "spare_0a1b2c3d",
  "builtAt": "2026-10-31T12:00:00.000Z",
  "installMs": 27500
}"#;
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
}

#[tokio::test]
async fn a_record_that_is_not_whole_is_none() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let folder = "spare_0a1b2c3d";
    let read = async |contents: &str| {
        fixture.plant("spare_0a1b2c3d.json", contents);
        fixture
            .fake
            .worktrees
            .read_spare_record(&project, folder)
            .await
    };
    let changed = |field: &str, value: Option<Value>| {
        let mut fields = serde_json::to_value(record(folder)).unwrap();
        let object = fields.as_object_mut().unwrap();
        object.shift_remove(field);
        if let Some(value) = value {
            object.insert(field.to_owned(), value);
        }
        fields.to_string()
    };
    for contents in [
        r#"{"folder": "spare_0a1b2c3d", "#,
        "",
        "null",
        r#""spare_0a1b2c3d""#,
        "7",
        "[]",
    ] {
        assert_eq!(read(contents).await, None, "{contents}");
    }
    for (field, value) in [
        ("folder", None),
        ("folder", Some(json!("spare_0a1b2c3e"))),
        ("baseBranch", None),
        ("baseBranch", Some(json!(7))),
        ("initScript", None),
        ("initScript", Some(json!(["pnpm", "install"]))),
        ("linkNodeModules", None),
        ("linkNodeModules", Some(json!("true"))),
        ("copyFiles", None),
        ("copyFiles", Some(json!(".env"))),
        ("copyFiles", Some(json!([".env", 7]))),
        ("linkFolders", Some(json!(".cache"))),
        ("linkFolders", Some(json!(null))),
        ("builtAt", None),
        ("builtAt", Some(json!(1_761_912_000_000_i64))),
    ] {
        assert_eq!(
            read(&changed(field, value.clone())).await,
            None,
            "{field} {value:?}"
        );
    }
    for value in [
        None,
        Some(json!("27500")),
        Some(json!(null)),
        Some(json!(true)),
    ] {
        assert_eq!(
            read(&changed("installMs", value)).await.unwrap().install_ms,
            None
        );
    }
    // One from before linked folders is a spare without any.
    let old = read(&changed("linkFolders", None)).await.unwrap();
    assert!(spare_inputs_match(&old.inputs, &inputs()));
    assert_eq!(
        fixture
            .fake
            .worktrees
            .read_spare_record(&project, "spare_00000000")
            .await,
        None
    );
}

#[tokio::test]
async fn stops_making_spares_for_a_script_that_takes_half_as_long_again() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let note = async |script: &str, catch_up: f64, install: Option<f64>| {
        fixture
            .pool
            .note_catch_up(&project, script, catch_up, install)
            .await;
    };
    let script = async || {
        let verdict = fixture
            .fake
            .worktrees
            .read_no_saving_verdict(&project)
            .await;
        verdict.map(|verdict| verdict.init_script)
    };
    for unusable in [None, Some(0.0), Some(-1.0)] {
        note("npm ci", 99_999.0, unusable).await;
    }
    note("npm ci", 14_999.0, Some(30_000.0)).await;
    assert!(!fixture.has("spare-worktrees"));
    note("npm ci", 15_000.0, Some(30_000.0)).await;
    assert_eq!(script().await.as_deref(), Some("npm ci"));
    note("npm ci", 0.0, None).await;
    note("yarn install", 16_000.0, Some(24_000.0)).await;
    assert_eq!(script().await.as_deref(), Some("yarn install"));
    let path = fixture
        .repository
        .at(".kangentic/spare-worktrees/no-saving.json");
    let expected = "{\n  \"initScript\": \"yarn install\",\n  \"buildInstallMs\": 24000,\n  \"catchUpMs\": 16000,\n  \
                    \"decidedAt\": \"1970-01-01T00:00:00.000Z\"\n}";
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
    assert_eq!(fixture.records(), ["no-saving.json"]);

    // The loop heeds it for that script alone.
    let mut slow = inputs();
    slow.init_script = "yarn install".to_owned();
    fixture.request(&Hooks::with(Some(slow))).await;
    assert!(fixture.spares().is_empty());
    fixture.request(&Hooks::with(Some(inputs()))).await;
    assert_eq!(fixture.spares().len(), 1);

    note("yarn install", 1.0, Some(24_000.0)).await;
    assert_eq!(script().await, None);
    for broken in [
        r#"{"initScript": "npm ci""#,
        "[]",
        r#"{"initScript": "npm ci", "buildInstallMs": 1}"#,
    ] {
        fixture.plant("no-saving.json", broken);
        assert_eq!(script().await, None);
    }
    fixture.disk.fail_always("rename", ".tmp", "EPERM");
    let log = Log::listen();
    note("npm ci", 1.0, Some(1.0)).await;
    assert_eq!(script().await, None);
    let said = log.take();
    let warning = "WARN [SPARE] Could not record the claim's catch-up time: ";
    assert!(
        said.iter().any(|line| line.starts_with(warning)),
        "{said:?}"
    );
}

#[tokio::test]
async fn a_sweep_deletes_the_records_nobody_needs() {
    let fixture = Fixture::new();
    fixture.sweep(None, &[]).await;
    let text = |folder: &str| serde_json::to_string(&record(folder)).unwrap();
    for folder in [
        "spare_deadbeef",
        "spare_5ca1ab1e",
        "spare_a11ce000",
        "spare_f00dcafe",
        "spare_zzzzzzzz",
    ] {
        fixture.plant(&format!("{folder}.json"), &text(folder));
    }
    for folder in ["spare_5ca1ab1e", "spare_a11ce000", "spare_zzzzzzzz"] {
        fixture
            .repository
            .make_folder(&format!(".kangentic/worktrees/{folder}"));
    }
    fixture.plant("spare_a11ce000.json.abc123.tmp", "{");
    fixture.plant("spare_f00dcafe.json.abc123.tmp", "{");
    fixture.plant("no-saving.json", "{}");
    fixture.plant("other-notes.json", "{}");
    // Its folder is not there yet, as early in a build.
    let held = fixture.path_of("spare_f00dcafe");
    let hold = fixture.fake.worktrees.try_hold_worktree_creation(&held);
    fixture.sweep(Some(&inputs()), &["spare_5ca1ab1e"]).await;
    let kept = ["no-saving.json", "other-notes.json", "spare_a11ce000.json"];
    let of_the_held = ["spare_f00dcafe.json", "spare_f00dcafe.json.abc123.tmp"];
    assert_eq!(fixture.records(), [&kept[..], &of_the_held].concat());
    assert_eq!(
        fixture.spares(),
        ["spare_5ca1ab1e", "spare_a11ce000", "spare_zzzzzzzz"]
    );
    drop(hold);
    fixture.sweep(Some(&inputs()), &["spare_5ca1ab1e"]).await;
    assert_eq!(fixture.records(), kept);
}

#[tokio::test]
async fn a_sweep_discards_what_is_half_made_or_stale() {
    let fixture = Fixture::new();
    let ready = fixture.build(&inputs()).await;
    let named = fixture.build(&inputs()).await;
    let mut other = inputs();
    other.init_script = "echo other".to_owned();
    let stale = fixture.build(&other).await;
    let half = fixture.build(&inputs()).await;
    std::fs::remove_file(
        fixture
            .repository
            .at(&format!(".kangentic/spare-worktrees/{half}.json")),
    )
    .unwrap();
    fixture.sweep(Some(&inputs()), &[&named]).await;
    let mut left = vec![ready.clone(), named.clone()];
    left.sort();
    assert_eq!(fixture.spares(), left);
    assert!(!left.contains(&stale));
    assert_eq!(fixture.records(), [format!("{ready}.json")]);
    assert_eq!(fixture.worktrees_git_knows(), 3);

    // A project that goes has no use for any.
    fixture.sweep(None, &[&named]).await;
    assert_eq!(fixture.spares(), [named]);
    assert!(fixture.fake.reports.all().is_empty());

    let broken: ReferencedFolders = Arc::new(|| Err(Arc::new(PlainError::new("closed"))));
    let kept = fixture.build(&inputs()).await;
    let swept = fixture.pool.sweep(&fixture.project(), None, &broken).await;
    assert_eq!(swept.unwrap_err().to_string(), "closed");
    assert!(fixture.spares().contains(&kept));
}

#[tokio::test]
async fn a_task_takes_the_spare_where_it_is() {
    let fixture = Fixture::new();
    let spare = fixture.build(&inputs()).await;
    let path = fixture.path_of(&spare);
    assert_eq!(
        std::fs::read_to_string(format!("{path}/.env")).unwrap(),
        "secret"
    );
    assert_eq!(
        std::fs::read_to_string(format!("{path}/runs.txt"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    let first_file = format!("{path}/first.txt");
    std::fs::write(&first_file, "changed by hand").unwrap();
    // The base went on since.
    let newest = fixture.repository.commit_file("second");
    let phases = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&phases);
    let claim = SpareClaim {
        on_progress: Some(Arc::new(move |phase| {
            told.lock().unwrap().push(phase.to_owned())
        })),
        ..fixture.claim_of()
    };
    let claimed = fixture.pool.claim(claim).await.unwrap().unwrap();
    let expected = WorktreeCreateResult {
        worktree_path: path.clone(),
        branch_name: BRANCH.to_owned(),
        worktree_folder: spare,
        base_branch: Some("main".to_owned()),
        fork_point_sha: Some(newest),
    };
    assert_eq!(claimed.result, expected);
    assert_eq!(claimed.build_install_ms, Some(0.0));
    assert_eq!(*phases.lock().unwrap(), ["fetching", "creating-worktree"]);
    assert_eq!(git_in(&path, &["branch", "--show-current"]).trim(), BRANCH);
    assert_eq!(
        git_in(&path, &["config", "kangentic.baseBranch"]).trim(),
        "main"
    );
    // Kept from the original: nobody looks for a change in a spare, and the task starts with it.
    assert_eq!(
        std::fs::read_to_string(first_file).unwrap(),
        "changed by hand"
    );
    assert!(fixture.records().is_empty());
    let is_held = || fixture.fake.worktrees.is_worktree_creation_in_flight(&path);
    assert!(is_held());
    drop(claimed);
    assert!(!is_held());
}

/// How often Windows may refuse to move a folder. It does while a virus scanner reads a file that was just written, and then the
/// spare stays where it is. No other system refuses that.
const MOVES: usize = if cfg!(windows) { 10 } else { 1 };

/// A spare that `make` built in a project of its own, and that moved when the task took it.
async fn moved(linked: &SpareInputs, make: impl AsyncFn(&Fixture)) -> (Fixture, ClaimedSpare) {
    for _ in 0..MOVES {
        let fixture = Fixture::new();
        make(&fixture).await;
        let claim = SpareClaim {
            inputs: linked.clone(),
            ..fixture.claim_of()
        };
        let claimed = fixture.pool.claim(claim).await.unwrap().unwrap();
        if claimed.result.worktree_folder == "7" {
            return (fixture, claimed);
        }
    }
    panic!("the spare never moved");
}

/// 0.74.0 makes no spare without a script.
#[tokio::test]
async fn without_a_script_the_spare_moves_to_the_folder_of_the_task() {
    let mut plain = inputs();
    plain.init_script.clear();
    let hooks = Hooks::with(Some(plain.clone()));
    let (fixture, claimed) = moved(&plain, async |fixture: &Fixture| {
        fixture.request(&hooks).await;
        assert_eq!(fixture.spares().len(), 1);
        fixture.repository.commit_file("second");
    })
    .await;
    let claim = |id: &str| SpareClaim {
        task_id: id.to_owned(),
        inputs: plain.clone(),
        ..fixture.claim_of()
    };
    let newest = git_in(&fixture.project(), &["rev-parse", "HEAD"]);
    let newest = newest.trim();
    let path = fixture.path_of("7");
    let expected = WorktreeCreateResult {
        worktree_path: path.clone(),
        branch_name: BRANCH.to_owned(),
        worktree_folder: "7".to_owned(),
        base_branch: Some("main".to_owned()),
        fork_point_sha: Some(newest.to_owned()),
    };
    assert_eq!(claimed.result, expected);
    assert_eq!(claimed.build_install_ms, None);
    assert_eq!(fixture.spares(), ["7"]);
    assert!(fixture.records().is_empty());
    assert_eq!(git_in(&path, &["branch", "--show-current"]).trim(), BRANCH);
    assert_eq!(git_in(&path, &["rev-parse", "HEAD"]).trim(), newest);
    assert_eq!(git_in(&path, &["status", "--porcelain"]), "");
    assert_eq!(
        std::fs::read_to_string(format!("{path}/.env")).unwrap(),
        "secret"
    );
    assert_eq!(fixture.worktrees_git_knows(), 2);
    drop(claimed);

    // What the script took is no reason to stop, because there was none.
    fixture.request(&hooks).await;
    let [_, spare] = &fixture.spares()[..] else {
        panic!("no next spare")
    };
    // The folder is taken, so this task keeps the spare's.
    let claimed = fixture
        .pool
        .claim(claim("bbbb2222"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.result.worktree_folder, *spare);
    assert_eq!(claimed.result.worktree_path, fixture.path_of(spare));
    assert_eq!(fixture.spares().len(), 2);
}

#[tokio::test]
async fn a_spare_that_git_does_not_move_stays_and_is_the_tasks() {
    let fixture = Fixture::new();
    let mut plain = inputs();
    plain.init_script.clear();
    let claim = |id: &str| SpareClaim {
        task_id: id.to_owned(),
        inputs: plain.clone(),
        ..fixture.claim_of()
    };
    let spare = fixture.build(&plain).await;
    // Git moves no locked worktree.
    fixture
        .repository
        .git(&["worktree", "lock", &fixture.path_of(&spare)]);
    let claimed = fixture.pool.claim(claim(TASK)).await.unwrap().unwrap();
    assert_eq!(claimed.result.worktree_folder, spare);
    assert_eq!(fixture.spares(), std::slice::from_ref(&spare));
    let branch = git_in(&fixture.path_of(&spare), &["branch", "--show-current"]);
    assert_eq!(branch.trim(), BRANCH);

    // A hook of git installed packages, and pnpm's links name the folder.
    let installed = fixture.build(&plain).await;
    let packages = format!("{}/node_modules/left-pad", fixture.path_of(&installed));
    std::fs::create_dir_all(&packages).unwrap();
    let claimed = fixture
        .pool
        .claim(claim("bbbb2222"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.result.worktree_folder, installed);
    assert!(std::fs::exists(&packages).unwrap());
}

/// A hook of git installs the packages of a workspace, each beside its own `package.json`.
#[tokio::test]
async fn a_spare_with_packages_further_down_stays_where_it_is() {
    let fixture = Fixture::new();
    fixture.repository.write("web/package.json", "{}");
    fixture.repository.commit("a package");
    let hook = ".git/hooks/post-checkout";
    fixture.repository.write(
        hook,
        "#!/bin/sh\nmkdir -p web/node_modules/left-pad\ntouch web/node_modules/left-pad/index.js\n",
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let hook = fixture.repository.at(hook);
        std::fs::set_permissions(hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut plain = inputs();
    plain.init_script.clear();
    let spare = fixture.build(&plain).await;
    let claim = SpareClaim {
        inputs: plain.clone(),
        ..fixture.claim_of()
    };
    let claimed = fixture.pool.claim(claim).await.unwrap().unwrap();
    assert_eq!(claimed.result.worktree_folder, spare);

    // A hook that installs nothing is no reason to stay.
    moved(&plain, async |fixture: &Fixture| {
        fixture.repository.write(hook, "#!/bin/sh\nexit 0\n");
        fixture.build(&plain).await;
    })
    .await;
}

/// The link to the project's packages names no folder of the spare.
#[tokio::test]
async fn a_spare_with_a_link_to_the_projects_packages_moves() {
    let linked = SpareInputs {
        init_script: String::new(),
        link_node_modules: true,
        ..inputs()
    };
    let package = "node_modules/left-pad/index.js";
    let (_fixture, claimed) = moved(&linked, async |fixture: &Fixture| {
        fixture.repository.write(package, "");
        fixture.build(&linked).await;
    })
    .await;
    let package = format!("{}/{package}", claimed.result.worktree_path);
    assert!(std::fs::exists(package).unwrap());
}

#[tokio::test]
async fn a_claim_takes_the_newest_that_nobody_has() {
    let fixture = Fixture::new();
    let oldest = fixture.build(&inputs()).await;
    let named = fixture.build(&inputs()).await;
    let middle = fixture.build(&inputs()).await;
    let newest = fixture.build(&inputs()).await;
    let _hold = fixture
        .fake
        .worktrees
        .try_hold_worktree_creation(&fixture.path_of(&newest));
    let claim = |id: &str| SpareClaim {
        task_id: id.to_owned(),
        referenced_folders: folders(&[&named]),
        ..fixture.claim_of()
    };
    let alone = fixture
        .pool
        .claim(claim("dddd4444"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(alone.result.worktree_folder, middle);
    let another = fixture.build(&inputs()).await;
    // Two tasks at once, each with its own. Either can be the first in the queue.
    let (first, second) = tokio::join!(
        fixture.pool.claim(claim("aaaa1111")),
        fixture.pool.claim(claim("bbbb2222"))
    );
    let (first, second) = (first.unwrap().unwrap(), second.unwrap().unwrap());
    let taken = HashSet::from([first.result.worktree_folder, second.result.worktree_folder]);
    assert_eq!(taken, HashSet::from([another, oldest]));
    assert!(
        fixture
            .pool
            .claim(claim("cccc3333"))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_claim_that_cannot_be_leaves_the_spare_ready() {
    let fixture = Fixture::new();
    let spare = fixture.build(&inputs()).await;
    let is_ready = async || {
        let record = fixture
            .fake
            .worktrees
            .read_spare_record(&fixture.project(), &spare)
            .await;
        record.is_some()
            && git_in(&fixture.path_of(&spare), &["branch", "--show-current"]).is_empty()
    };
    let signal = CancellationToken::new();
    signal.cancel();
    let called_off = SpareClaim {
        signal: Some(signal),
        ..fixture.claim_of()
    };
    assert!(
        fixture
            .pool
            .claim(called_off)
            .await
            .err()
            .unwrap()
            .is_abort()
    );
    assert!(is_ready().await);

    fixture.repository.git(&["branch", BRANCH]);
    assert!(fixture.claim().await.is_none());
    assert!(is_ready().await);
    fixture.repository.git(&["branch", "-D", BRANCH]);

    fixture.repository.git(&["branch", "-m", "trunk"]);
    assert!(fixture.claim().await.is_none());
    assert!(is_ready().await);
    fixture.repository.git(&["branch", "-m", "main"]);

    // One of other settings is of no use to any task.
    let mut other = fixture.claim_of();
    other.inputs.copy_files.clear();
    assert!(fixture.pool.claim(other).await.unwrap().is_none());
    assert!(fixture.spares().is_empty() && fixture.records().is_empty());
}

#[tokio::test]
async fn a_claim_that_fails_leaves_nothing_of_the_spare() {
    let fixture = Fixture::new();
    let spare = fixture.build(&inputs()).await;
    // Git refuses the switch.
    fixture
        .repository
        .write(&format!(".git/worktrees/{spare}/index.lock"), "");
    assert!(fixture.claim().await.is_none());
    assert!(fixture.spares().is_empty() && fixture.records().is_empty());
    assert_eq!(fixture.worktrees_git_knows(), 1);
    // The branch was made before the switch.
    assert_eq!(fixture.repository.git(&["branch", "--list", BRANCH]), "");
    assert!(
        !fixture
            .fake
            .worktrees
            .is_worktree_creation_in_flight(&fixture.path_of(&spare))
    );

    // Git refuses the branch.
    fixture.build(&inputs()).await;
    let lock = format!(".git/refs/heads/{BRANCH}.lock");
    fixture.repository.write(&lock, "");
    assert!(fixture.claim().await.is_none());
    assert!(fixture.spares().is_empty() && fixture.records().is_empty());
    std::fs::remove_file(fixture.repository.at(&lock)).unwrap();

    // Called off after the spare was spent.
    let spare = fixture.build(&inputs()).await;
    let signal = CancellationToken::new();
    let cancel = signal.clone();
    fixture
        .disk
        .on("unlink", &format!("{spare}.json"), move || cancel.cancel());
    fixture
        .disk
        .fail_times("unlink", &format!("{spare}.json"), "EPERM", 1);
    let claim = SpareClaim {
        signal: Some(signal),
        ..fixture.claim_of()
    };
    let error = fixture.pool.claim(claim).await.err().unwrap();
    assert!(matches!(error, WorktreeError::Disk(_)));
    assert!(fixture.spares().is_empty() && fixture.records().is_empty());
}

#[tokio::test]
async fn a_spare_that_stays_frees_its_branch() {
    let fixture = Fixture::new();
    let spare = fixture.build(&inputs()).await;
    let claimed = fixture.claim().await.unwrap();
    let path = claimed.result.worktree_path.clone();
    // It can be moved by nobody, and git keeps a locked one.
    fixture.repository.git(&["worktree", "lock", &path]);
    fixture.disk.fail_always("rename", &spare, "EPERM");
    fixture.disk.fail_always("rmdir", &spare, "EPERM");
    fixture
        .pool
        .discard(&fixture.project(), &path)
        .await
        .unwrap();
    assert_eq!(fixture.spares(), [spare]);
    fixture
        .repository
        .git(&["worktree", "add", "-q", "fresh", BRANCH]);
}

#[tokio::test]
async fn reports_a_discard_that_goes_wrong_and_not_one_of_a_closed_project() {
    let fixture = Fixture::new();
    let project = fixture.project();
    fixture.repository.write("other/file.txt", "kept");
    let outside = fixture.repository.at("other");
    let log = crate::test_support::Log::listen();
    fixture.pool.discard(&project, &outside).await.unwrap();
    // What stays on the disk, and why, can be read in the log.
    let lines = log.take();
    for start in [
        "WARN [SPARE] Could not move ",
        "WARN [SPARE] Could not remove ",
    ] {
        let found = lines.iter().any(|line| line.starts_with(start));
        assert!(found, "{start}\n{}", lines.join("\n"));
    }
    assert!(fixture.repository.exists("other/file.txt"));
    let reports = fixture.fake.reports.all();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].contains("stage=spare_discard") && !reports[0].contains("other"));

    let signal = CancellationToken::new();
    let release = signal.clone();
    let holder = fixture.fake.worktrees.with_git_lock(
        &project,
        GitLockOptions::default(),
        move || async move {
            release.cancelled().await;
            Ok::<_, WorktreeError>(())
        },
    );
    let holder = tokio::spawn(holder);
    tokio::task::yield_now().await;
    let discard = fixture.pool.discard(&project, &outside);
    let clear = async {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        fixture.fake.worktrees.clear_git_queue(&project);
    };
    let (discarded, ()) = tokio::join!(discard, clear);
    discarded.unwrap();
    signal.cancel();
    holder.await.unwrap().unwrap();
    assert_eq!(fixture.fake.reports.all().len(), 1);
}

#[tokio::test]
async fn makes_one_spare_for_every_request() {
    let fixture = Fixture::new();
    fixture.request(&Hooks::with(None)).await;
    assert!(fixture.spares().is_empty());
    let hooks = Hooks::with(Some(inputs()));
    fixture.ask(&hooks);
    fixture.request(&hooks).await;
    let made = fixture.spares();
    assert_eq!(
        (made.len(), fixture.records()),
        (1, vec![format!("{}.json", made[0])])
    );
    fixture.request(&hooks).await;
    assert_eq!(fixture.spares(), made);

    let broken = Arc::new(Hooks {
        is_broken: true,
        inputs: Mutex::default(),
        asked: AtomicUsize::new(0),
        on_asked: Mutex::default(),
    });
    let log = crate::test_support::Log::listen();
    fixture.request(&broken).await;
    let lines = log.take();
    let start = "WARN [SPARE] Could not check for a spare in ";
    assert!(
        lines.iter().any(|line| line.starts_with(start)),
        "{lines:?}"
    );
    let reports = fixture.fake.reports.all();
    assert!(
        reports.len() == 1 && reports[0].contains("stage=spare_check"),
        "{reports:?}"
    );
    assert!(!reports[0].contains("login"));
}

#[tokio::test]
async fn a_request_while_the_loop_ends_starts_it_again() {
    let fixture = Fixture::new();
    let first = Hooks::with(None);
    let second = Hooks::with(Some(inputs()));
    let (pool, project) = (fixture.pool.clone(), fixture.project());
    let again = Arc::clone(&second);
    *first.on_asked.lock().unwrap() = Some(Box::new(move || pool.request(&project, again)));
    fixture.request(&first).await;
    assert_eq!(fixture.spares().len(), 1);
    assert_eq!(first.asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_script_that_fails_leaves_no_spare_and_is_tried_again_only_when_asked() {
    let fixture = Fixture::new();
    let mut failing = inputs();
    failing.init_script = "exit 3".to_owned();
    let hooks = Hooks::with(Some(failing));
    fixture.request(&hooks).await;
    assert_eq!(hooks.asked.load(Ordering::SeqCst), 1);
    assert!(fixture.spares().is_empty() && fixture.records().is_empty());
    assert_eq!(fixture.worktrees_git_knows(), 1);
    *hooks.inputs.lock().unwrap() = Some(inputs());
    fixture.request(&hooks).await;
    assert_eq!(fixture.spares().len(), 1);
    assert!(fixture.fake.reports.all().is_empty());
}

#[tokio::test]
async fn waits_for_the_scripts_of_tasks_until_it_is_stopped() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let hooks = Hooks::with(Some(inputs()));
    let script = fixture.fake.worktrees.running_scripts().start();
    for ends_with_the_app in [false, true] {
        fixture.ask(&hooks);
        tokio::task::yield_now().await;
        assert!(fixture.pool.idle(&project).now_or_never().is_none());
        if ends_with_the_app {
            fixture.pool.abort_all_builds();
            fixture.pool.idle(&project).await;
        } else {
            fixture.pool.stop(&project).await;
        }
    }
    drop(script);
    tokio::task::yield_now().await;
    assert_eq!(hooks.asked.load(Ordering::SeqCst), 0);
    // A stop is not for good.
    fixture.request(&hooks).await;
    assert_eq!(fixture.spares().len(), 1);
}

#[tokio::test]
async fn a_build_stops_for_the_script_of_a_task_and_starts_again() {
    let fixture = Fixture::new();
    let pool = fixture.pool.clone();
    fixture
        .disk
        .on("copyfile", ".env", move || pool.yield_builds());
    let hooks = Hooks::with(Some(inputs()));
    fixture.request(&hooks).await;
    assert_eq!(hooks.asked.load(Ordering::SeqCst), 2);
    assert_eq!((fixture.spares().len(), fixture.records().len()), (1, 1));
    assert_eq!(fixture.worktrees_git_knows(), 2);
}

#[tokio::test]
async fn a_build_that_is_stopped_leaves_nothing_unless_the_app_ends() {
    let fixture = Fixture::new();
    let hooks = Hooks::with(Some(inputs()));
    let stop = |shuts_down: bool| {
        let (pool, project) = (fixture.pool.clone(), fixture.project());
        let (reports, hooks) = (Arc::clone(&fixture.fake.reports), Arc::clone(&hooks));
        fixture.disk.on("copyfile", ".env", move || {
            // Left for the loop, which does not get to it.
            pool.request(&project, hooks);
            reports.set_shutting_down(shuts_down);
            pool.abort_all_builds();
        });
    };
    stop(false);
    fixture.request(&hooks).await;
    assert_eq!(hooks.asked.load(Ordering::SeqCst), 1);
    assert!(fixture.spares().is_empty() && fixture.records().is_empty());

    stop(true);
    fixture.request(&hooks).await;
    assert_eq!((fixture.spares().len(), fixture.records().len()), (1, 0));
    assert_eq!(fixture.worktrees_git_knows(), 2);
    fixture.fake.reports.set_shutting_down(false);
    fixture.sweep(Some(&inputs()), &[]).await;
    assert!(fixture.spares().is_empty());
}

#[tokio::test]
async fn a_stop_waits_for_the_claim_that_has_a_spare() {
    let fixture = Fixture::new();
    fixture.build(&inputs()).await;
    let claimed = fixture.claim().await.unwrap();
    let project = fixture.project();
    let mut stop = Box::pin(fixture.pool.stop(&project));
    let waited = tokio::time::timeout(std::time::Duration::from_millis(200), &mut stop).await;
    assert!(waited.is_err());
    drop(claimed);
    stop.await;
}

/// The build failed by itself, so it is no stop, and the loop does not start it again.
#[tokio::test]
async fn a_stop_while_a_failed_build_is_discarded_changes_nothing() {
    let fixture = Fixture::new();
    let mut failing = inputs();
    failing.init_script = "exit 3".to_owned();
    let signal = CancellationToken::new();
    let cancel = signal.clone();
    // Its first rename is the one that moves it aside.
    fixture.disk.on("rename", "", move || cancel.cancel());
    let built = fixture
        .pool
        .build(&fixture.project(), &failing, &signal)
        .await;
    assert!(signal.is_cancelled());
    assert!(!built.unwrap());
    assert!(fixture.spares().is_empty());
}

#[tokio::test]
async fn a_spare_that_cannot_be_moved_is_removed() {
    let fixture = Fixture::new();
    let spare = fixture.build(&inputs()).await;
    fixture.disk.fail_always("rename", &spare, "EPERM");
    let path = fixture.path_of(&spare);
    fixture
        .pool
        .discard(&fixture.project(), &path)
        .await
        .unwrap();
    assert!(fixture.spares().is_empty() && fixture.records().is_empty());
    assert_eq!(fixture.worktrees_git_knows(), 1);
}

#[tokio::test]
async fn a_spare_of_other_settings_does_not_keep_the_loop_from_making_one() {
    let fixture = Fixture::new();
    let mut other = inputs();
    other.init_script = "echo other".to_owned();
    let stale = fixture.build(&other).await;
    fixture.request(&Hooks::with(Some(inputs()))).await;
    let spares = fixture.spares();
    assert!(spares.len() == 2 && spares.contains(&stale));
}

#[tokio::test]
async fn makes_no_spare_without_a_base_and_no_claim_without_the_tasks() {
    let fixture = Fixture::new();
    let spare = fixture.build(&inputs()).await;
    let broken = SpareClaim {
        referenced_folders: Arc::new(|| Err(Arc::new(PlainError::new("closed")))),
        ..fixture.claim_of()
    };
    let refused = fixture.pool.claim(broken).await.err().unwrap();
    assert_eq!(refused.to_string(), "closed");
    assert_eq!(fixture.records(), [format!("{spare}.json")]);

    fixture.repository.git(&["branch", "-m", "trunk"]);
    let signal = CancellationToken::new();
    let built = fixture
        .pool
        .build(&fixture.project(), &inputs(), &signal)
        .await;
    assert!(!built.unwrap());
    assert_eq!(fixture.spares(), [spare]);
}

async fn while_the_script_runs(fixture: &Fixture) {
    while !fixture.fake.worktrees.is_any_init_script_running() {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_spare_knows_how_long_its_script_took_and_a_claim_how_its_fetch_went() {
    let fixture = Fixture::new();
    let (project, inputs, signal) = (fixture.project(), inputs(), CancellationToken::new());
    // The copy before it does not count.
    let clock = Arc::clone(&fixture.fake.clock);
    fixture
        .disk
        .on("copyfile", ".env", move || clock.advance(700));
    let (built, ()) = tokio::join!(fixture.pool.build(&project, &inputs, &signal), async {
        while_the_script_runs(&fixture).await;
        fixture.fake.clock.advance(1_500);
    });
    assert!(built.unwrap());
    let outcomes = Arc::new(AtomicUsize::new(0));
    let told = Arc::clone(&outcomes);
    let claim = SpareClaim {
        on_fetch_outcome: Some(Arc::new(move |_| {
            told.fetch_add(1, Ordering::SeqCst);
        })),
        ..fixture.claim_of()
    };
    let claimed = fixture.pool.claim(claim).await.unwrap().unwrap();
    assert_eq!(claimed.build_install_ms, Some(1_500.0));
    assert_eq!(outcomes.load(Ordering::SeqCst), 1);
}

/// The script changed a file that the new commit changes too. Then the task gets a worktree of its own, and nothing of
/// the spare is in its way.
#[tokio::test]
async fn a_spare_that_cannot_move_to_what_origin_brings_leaves_no_branch() {
    let origin = Repository::new();
    origin.write(".gitignore", ".kangentic/\n.env\nruns.txt\n");
    origin.commit_file("first");
    let mut fixture = Fixture::new();
    fixture.repository = origin.clone_here();
    fixture.repository.write(".env", "secret");
    let changing = SpareInputs {
        init_script: "echo changed> first.txt".to_owned(),
        ..inputs()
    };
    fixture.build(&changing).await;
    origin.write("first.txt", "newer");
    origin.commit("newer");
    fixture.fake.clock.advance(60_000);
    let outcomes = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&outcomes);
    let claim = SpareClaim {
        inputs: changing,
        on_fetch_outcome: Some(Arc::new(move |outcome: &FetchIfStaleOutcome| {
            told.lock().unwrap().push(outcome.clone());
        })),
        ..fixture.claim_of()
    };
    let claimed = fixture.pool.claim(claim).await.unwrap();
    // Without what origin brings, there is nothing to move to and the spare is taken.
    assert_eq!(*outcomes.lock().unwrap(), [FetchIfStaleOutcome::Fetched]);
    assert!(claimed.is_none());
    assert_eq!((fixture.spares().len(), fixture.records().len()), (0, 0));
    assert_eq!(fixture.repository.git(&["branch", "--list", BRANCH]), "");
}

/// 0.74.0 asks origin before it touches the spare, so there a start that is called off meanwhile costs no spare.
#[tokio::test]
async fn a_claim_that_is_called_off_during_the_fetch_leaves_the_spare_for_the_next() {
    let origin = Repository::new();
    origin.write(".gitignore", ".kangentic/\n.env\nruns.txt\n");
    origin.commit_file("first");
    let mut fixture = Fixture::new();
    fixture.repository = origin.clone_here();
    fixture.repository.write(".env", "secret");
    let spare = fixture.build(&inputs()).await;
    let record = || {
        let names = fixture.records();
        assert_eq!(names.len(), 1);
        let path = format!(".kangentic/spare-worktrees/{}", names[0]);
        std::fs::read_to_string(fixture.repository.at(&path)).unwrap()
    };
    let before = record();
    origin_waits_until(&fixture.repository, "[ -e let-go ]");
    fixture.fake.clock.advance(60_000);

    let signal = CancellationToken::new();
    let claim = SpareClaim {
        signal: Some(signal.clone()),
        ..fixture.claim_of()
    };
    let call_off = async {
        while branch_of(&fixture.path_of(&spare)).as_deref() != Some(BRANCH) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        signal.cancel();
    };
    let both = async { tokio::join!(fixture.pool.claim(claim), call_off) };
    let (claimed, ()) = tokio::time::timeout(LONG_ENOUGH, both).await.unwrap();
    fixture.repository.write("let-go", "");
    let Err(error) = claimed else {
        panic!("it was called off")
    };
    assert!(error.is_abort());
    assert_eq!(fixture.repository.git(&["branch", "--list", BRANCH]), "");
    assert_eq!(fixture.spares(), std::slice::from_ref(&spare));
    assert_eq!(record(), before);

    fixture.fake.clock.advance(60_000);
    let claimed = fixture
        .pool
        .claim(fixture.claim_of())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.result.worktree_folder, spare);
    let branch = git_in(&fixture.path_of(&spare), &["branch", "--show-current"]);
    assert_eq!(branch.trim(), BRANCH);
}

/// 0.74.0 asks origin first. Then this would wait for ever, and the fetch would end after 15 seconds.
#[tokio::test]
async fn a_spare_takes_the_branch_while_origin_is_asked_and_moves_to_what_it_brings() {
    let origin = Repository::new();
    origin.write(".gitignore", ".kangentic/\n.env\nruns.txt\n");
    origin.commit_file("first");
    let mut fixture = Fixture::new();
    fixture.repository = origin.clone_here();
    fixture.repository.write(".env", "secret");
    fixture.build(&inputs()).await;
    let newest = origin.commit_file("on origin");
    let has_branch = format!("git rev-parse -q --verify refs/heads/{BRANCH}");
    origin_waits_until(&fixture.repository, &has_branch);
    fixture.fake.clock.advance(60_000);
    let outcomes = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&outcomes);
    let claim = SpareClaim {
        on_fetch_outcome: Some(Arc::new(move |outcome: &FetchIfStaleOutcome| {
            told.lock().unwrap().push(outcome.clone());
        })),
        ..fixture.claim_of()
    };
    let claimed = fixture.pool.claim(claim).await.unwrap().unwrap().result;
    assert_eq!(*outcomes.lock().unwrap(), [FetchIfStaleOutcome::Fetched]);
    assert_eq!(claimed.fork_point_sha, Some(newest.clone()));
    let tree = &claimed.worktree_path;
    assert_eq!(git_in(tree, &["rev-parse", "HEAD"]).trim(), newest);
    assert_eq!(git_in(tree, &["branch", "--show-current"]).trim(), BRANCH);
    assert_eq!(git_in(tree, &["status", "--porcelain"]), "");
}

/// Claims a spare while origin's branch moves in the middle of the checkout that takes it. The spare is a commit
/// behind the start that is known, so that checkout writes a file, and the file's filter lets origin answer and waits
/// for the fetch to land.
async fn claim_while_origin_moves_in_the_checkout(
    script: &str,
) -> (Fixture, Option<ClaimedSpare>, String) {
    let origin = Repository::new();
    origin.write(".gitignore", ".kangentic/\n.env\nruns.txt\n");
    origin.write(".gitattributes", "filtered.txt filter=held\n");
    origin.commit_file("first");
    let mut fixture = Fixture::new();
    fixture.repository = origin.clone_here();
    fixture.repository.write(".env", "secret");
    let inputs = SpareInputs {
        init_script: script.to_owned(),
        ..inputs()
    };
    fixture.build(&inputs).await;

    let commit = |file: &str, contents: &str| {
        origin.write(file, contents);
        origin.commit(contents);
        origin.git(&["rev-parse", "HEAD"]).trim().to_owned()
    };
    let known = commit("filtered.txt", "filtered");
    fixture.repository.git(&["fetch", "-q", "origin", "main"]);
    let newest = commit("first.txt", "newer");

    let has_moved = format!("[ \"$(git rev-parse refs/remotes/origin/main)\" != {known} ]");
    // The spare's folder is three below the project's.
    let smudge = format!("touch ../../../let-go; {}; cat", waits_until(&has_moved));
    fixture
        .repository
        .git(&["config", "filter.held.smudge", &smudge]);
    fixture
        .repository
        .git(&["config", "filter.held.clean", "cat"]);
    origin_waits_until(&fixture.repository, "[ -e let-go ]");
    fixture.fake.clock.advance(60_000);

    let outcomes = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&outcomes);
    let claim = SpareClaim {
        inputs,
        on_fetch_outcome: Some(Arc::new(move |outcome: &FetchIfStaleOutcome| {
            told.lock().unwrap().push(outcome.clone());
        })),
        ..fixture.claim_of()
    };
    let claimed = tokio::time::timeout(LONG_ENOUGH, fixture.pool.claim(claim))
        .await
        .unwrap()
        .unwrap();
    assert!(
        fixture.repository.exists("let-go"),
        "the filter did not run"
    );
    assert_eq!(*outcomes.lock().unwrap(), [FetchIfStaleOutcome::Fetched]);
    (fixture, claimed, newest)
}

/// Git's `switch -c` reads the start twice, for the files and for the branch. A fetch in between left the branch at
/// the new commit with the files of the old one, so that the task's next commit would have undone origin's.
#[tokio::test]
async fn a_fetch_that_lands_in_the_checkout_of_a_claim_is_not_undone_by_its_files() {
    let (_fixture, claimed, newest) = claim_while_origin_moves_in_the_checkout(SCRIPT).await;
    let claimed = claimed.unwrap().result;
    let tree = &claimed.worktree_path;
    assert_eq!(git_in(tree, &["status", "--porcelain"]), "");
    assert_eq!(git_in(tree, &["rev-parse", "HEAD"]).trim(), newest);
    assert_eq!(claimed.fork_point_sha, Some(newest));
    let upstream = format!("{BRANCH}@{{upstream}}");
    assert_eq!(
        git_in(tree, &["rev-parse", "--abbrev-ref", &upstream]).trim(),
        "origin/main"
    );
}

/// The same, where the script changed a file that the newest commit changes too.
#[tokio::test]
async fn a_fetch_that_lands_in_the_checkout_does_not_hide_what_is_in_the_way() {
    let changing = "echo changed> first.txt";
    let (fixture, claimed, _) = claim_while_origin_moves_in_the_checkout(changing).await;
    assert!(claimed.is_none());
    assert_eq!((fixture.spares().len(), fixture.records().len()), (0, 0));
    assert_eq!(fixture.repository.git(&["branch", "--list", BRANCH]), "");
}

/// The next open of the project discards the spare, so it is no failure.
#[tokio::test]
async fn a_discard_that_waits_when_its_project_closes_is_not_reported() {
    let fixture = Fixture::new();
    let worktrees = &fixture.fake.worktrees;
    let project = fixture.project();
    let release = CancellationToken::new();
    let hold_the_queue = || {
        let release = release.clone();
        worktrees.with_git_lock(&project, GitLockOptions::default(), move || async move {
            release.cancelled().await;
            Ok::<_, WorktreeError>(())
        })
    };
    let close_the_project = async || {
        while worktrees.waiting_git_jobs(&project) == 0 {
            tokio::task::yield_now().await;
        }
        worktrees.clear_git_queue(&project);
    };
    let mut failing = inputs();
    failing.init_script = "exit 3".to_owned();
    let signal = CancellationToken::new();
    let mut held = None;
    let (built, ()) = tokio::join!(fixture.pool.build(&project, &failing, &signal), async {
        while_the_script_runs(&fixture).await;
        held = Some(hold_the_queue());
        close_the_project().await;
    });
    assert!(!built.unwrap());
    assert_eq!((fixture.spares().len(), fixture.records().len()), (1, 0));

    let held_again = hold_the_queue();
    let nobody = folders(&[]);
    let (swept, ()) = tokio::join!(
        fixture.pool.sweep(&project, None, &nobody),
        close_the_project()
    );
    swept.unwrap();
    assert_eq!(fixture.spares().len(), 1);
    assert!(fixture.fake.reports.all().is_empty());
    release.cancel();
    held.unwrap().await.unwrap();
    held_again.await.unwrap();
}

/// A task took the spare while the sweep was on its way.
#[tokio::test]
async fn a_sweep_asks_again_who_has_a_spare_before_it_looks_at_the_records() {
    let fixture = Fixture::new();
    let spare = fixture.build(&inputs()).await;
    let asked = Arc::new(AtomicUsize::new(0));
    let (counted, taken) = (Arc::clone(&asked), HashSet::from([spare.clone()]));
    let referenced: ReferencedFolders = Arc::new(move || {
        let is_first = counted.fetch_add(1, Ordering::SeqCst) == 0;
        Ok(if is_first {
            HashSet::new()
        } else {
            taken.clone()
        })
    });
    let (project, inputs) = (fixture.project(), inputs());
    let swept = fixture.pool.sweep(&project, Some(&inputs), &referenced);
    swept.await.unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    assert_eq!(
        (fixture.spares(), fixture.records().len()),
        (vec![spare], 0)
    );
}

#[tokio::test]
async fn a_spare_never_gets_a_name_that_is_taken() {
    let fixture = Fixture::new();
    fixture
        .repository
        .make_folder(".kangentic/worktrees/spare_00000001");
    fixture.plant("spare_00000002.json", "{}");
    let mut next = 0;
    let names = || {
        next += 1;
        format!("spare_{next:08}")
    };
    let (project, worktrees) = (fixture.project(), &fixture.fake.worktrees);
    let name = worktrees.free_spare_folder_name(&project, names);
    assert_eq!(name.await, "spare_00000003");
}

/// Somebody else takes it after the claim has seen that nobody has it.
#[tokio::test]
async fn a_claim_goes_on_to_the_next_spare_when_one_was_just_taken() {
    let fixture = Fixture::new();
    let mut spares = [
        fixture.build(&inputs()).await,
        fixture.build(&inputs()).await,
    ];
    spares.sort();
    let [first, last] = spares;
    let worktrees = fixture.fake.worktrees.clone();
    // The first by name is the newest, so the claim wants it.
    let newest = SpareRecord {
        built_at: "2999-01-01T00:00:00.000Z".to_owned(),
        ..record(&first)
    };
    let project = fixture.project();
    worktrees
        .write_spare_record(&project, &newest)
        .await
        .unwrap();
    let held = Arc::new(Mutex::new(None));
    let (keeps, path) = (Arc::clone(&held), fixture.path_of(&first));
    fixture.disk.on("read", &format!("{last}.json"), move || {
        *keeps.lock().unwrap() = worktrees.try_hold_worktree_creation(&path);
    });
    let claimed = fixture.claim().await.unwrap();
    assert!(held.lock().unwrap().is_some());
    assert_eq!(claimed.result.worktree_folder, last);
    assert!(fixture.has(&format!("worktrees/{first}")));
    assert_eq!(fixture.records(), [format!("{first}.json")]);
}

/// Origin was asked for the spare just now, so the claim need not go ahead of the answer.
#[tokio::test]
async fn a_claim_right_after_a_fetch_takes_the_spare_at_what_origin_has() {
    let origin = Repository::new();
    origin.write(".gitignore", ".kangentic/\n.env\nruns.txt\n");
    let tip = origin.commit_file("first");
    let mut fixture = Fixture::new();
    fixture.repository = origin.clone_here();
    fixture.repository.write(".env", "secret");
    let spare = fixture.build(&inputs()).await;
    let outcomes = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&outcomes);
    let log = Log::listen();
    let claim = SpareClaim {
        on_fetch_outcome: Some(Arc::new(move |outcome: &FetchIfStaleOutcome| {
            told.lock().unwrap().push(outcome.clone());
        })),
        ..fixture.claim_of()
    };
    let claimed = fixture.pool.claim(claim).await.unwrap().unwrap().result;
    assert_eq!(*outcomes.lock().unwrap(), [FetchIfStaleOutcome::Throttled]);
    assert_eq!(claimed.fork_point_sha.as_deref(), Some(&*tip));
    assert_eq!(claimed.worktree_folder, spare);
    let branch = git_in(&claimed.worktree_path, &["branch", "--show-current"]);
    assert_eq!(branch.trim(), BRANCH);
    log.assert_has(&format!(
        "INFO [SPARE] task aaaa1111 took {spare} on {BRANCH} at origin/main"
    ));
}

/// Its record cannot be written again, and without one no task would ever take it.
#[tokio::test]
async fn a_spare_that_cannot_be_given_back_goes() {
    let origin = Repository::new();
    origin.write(".gitignore", ".kangentic/\n.env\nruns.txt\n");
    origin.commit_file("first");
    let mut fixture = Fixture::new();
    fixture.repository = origin.clone_here();
    fixture.repository.write(".env", "secret");
    let spare = fixture.build(&inputs()).await;
    origin_waits_until(&fixture.repository, "[ -e let-go ]");
    fixture.fake.clock.advance(60_000);
    fixture.disk.fail_always("rename", ".tmp", "ENOSPC");
    let log = Log::listen();
    let signal = CancellationToken::new();
    let claim = SpareClaim {
        signal: Some(signal.clone()),
        ..fixture.claim_of()
    };
    let call_off = async {
        while branch_of(&fixture.path_of(&spare)).as_deref() != Some(BRANCH) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        signal.cancel();
    };
    let both = async { tokio::join!(fixture.pool.claim(claim), call_off) };
    let (claimed, ()) = tokio::time::timeout(LONG_ENOUGH, both).await.unwrap();
    fixture.repository.write("let-go", "");
    assert!(claimed.err().unwrap().is_abort());
    let lines = log.take();
    let start = format!("WARN [SPARE] {spare} cannot be a spare again: ENOSPC");
    assert!(
        lines.iter().any(|line| line.starts_with(&start)),
        "{lines:#?}"
    );
    assert!(lines.contains(&format!("INFO [SPARE] discarded {spare} (removed=true)")));
    assert!(fixture.spares().is_empty());
    assert_eq!(fixture.repository.git(&["branch", "--list", BRANCH]), "");
}

/// The next one with packages of its own keeps its place. So does one of which git will not say.
#[tokio::test]
async fn a_spare_git_does_not_tell_of_stays_where_it_is() {
    for refused in ["rev-parse --git-path", "ls-files --others"] {
        let mut fixture = Fixture::new();
        fixture
            .repository
            .write(".git/hooks/post-checkout", "#!/bin/sh\nexit 0\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let hook = fixture.repository.at(".git/hooks/post-checkout");
            std::fs::set_permissions(hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let programs = Programs::without(move |command| command.contains(refused));
        let disk = fixture.disk.clone();
        fixture.fake = fake_worktrees_starting(programs, Platform::current(), disk);
        fixture.pool = SpareWorktreePool::new(fixture.fake.worktrees.clone());
        let mut plain = inputs();
        plain.init_script.clear();
        let spare = fixture.build(&plain).await;
        let log = Log::listen();
        let claim = SpareClaim {
            inputs: plain,
            ..fixture.claim_of()
        };
        let claimed = fixture.pool.claim(claim).await.unwrap().unwrap().result;
        assert_eq!(claimed.worktree_folder, spare, "{refused}");
        let path = &claimed.worktree_path;
        log.assert_has(&format!(
            "INFO [SPARE] {path} stays where it is: it has packages of its own"
        ));
    }
}

/// Another git holds the spare, so it cannot leave its branch. It goes all the same.
#[tokio::test]
async fn a_discard_goes_on_though_the_spare_keeps_its_branch() {
    let fixture = Fixture::new();
    let spare = fixture.build(&inputs()).await;
    let path = fixture.path_of(&spare);
    let lock_file = format!(".git/worktrees/{spare}/HEAD.lock");
    fixture.repository.write(&lock_file, "");
    let log = Log::listen();
    let project = fixture.project();
    fixture.pool.discard(&project, &path).await.unwrap();
    let lines = log.take();
    let start = format!("WARN [SPARE] Could not detach {spare} before discarding it: ");
    assert!(
        lines.iter().any(|line| line.starts_with(&start)),
        "{lines:#?}"
    );
    assert!(lines.contains(&format!("INFO [SPARE] discarded {spare} (removed=true)")));
    assert!(fixture.spares().is_empty());
}

/// The name is new, and somebody still holds its path when the build gets there.
#[tokio::test]
async fn a_build_leaves_a_path_that_is_held_alone() {
    let fixture = Fixture::new();
    let held = Arc::new(Mutex::new(None));
    let (keeps, disk) = (Arc::clone(&held), fixture.disk.clone());
    let worktrees = fixture.fake.worktrees.clone();
    // The look at its record is the last before the path is held.
    fixture.disk.on("stat", ".json", move || {
        let looked = disk.calls("stat");
        let record = looked.iter().rev().find(|path| path.ends_with(".json"));
        let path = record.unwrap().replace("spare-worktrees", "worktrees");
        let path = path.strip_suffix(".json").unwrap();
        *keeps.lock().unwrap() = worktrees.try_hold_worktree_creation(path);
    });
    let signal = CancellationToken::new();
    let project = fixture.project();
    let built = fixture.pool.build(&project, &inputs(), &signal).await;
    assert!(!built.unwrap());
    assert!(held.lock().unwrap().is_some());
    assert!(fixture.spares().is_empty());
}

#[tokio::test]
async fn a_loop_that_is_stopped_while_the_settings_are_read_builds_nothing() {
    let fixture = Fixture::new();
    let hooks = Hooks::with(Some(inputs()));
    let pool = fixture.pool.clone();
    *hooks.on_asked.lock().unwrap() = Some(Box::new(move || pool.abort_all_builds()));
    fixture.request(&hooks).await;
    assert_eq!(hooks.asked.load(Ordering::SeqCst), 1);
    assert!(fixture.spares().is_empty());
    // One nobody ever asked for has no loop to wait for.
    fixture.pool.idle("C:/no/such/project").await;
}

#[tokio::test]
async fn a_loop_ends_when_the_folder_of_its_project_goes() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let away = format!("{project}-away");
    let (from, to) = (project.clone(), away.clone());
    let hooks = Hooks::with(Some(inputs()));
    *hooks.on_asked.lock().unwrap() = Some(Box::new(move || std::fs::rename(from, to).unwrap()));
    let log = Log::listen();
    fixture.request(&hooks).await;
    let lines = log.take();
    std::fs::rename(&away, &project).unwrap();
    let start = format!("WARN [SPARE] build loop for {project} ended: ");
    assert!(
        lines.iter().any(|line| line.starts_with(&start)),
        "{lines:#?}"
    );
    assert!(fixture.spares().is_empty());
}

/// A task takes the spare while the pass waits for its turn.
#[tokio::test]
async fn a_sweep_leaves_a_spare_alone_that_was_taken_while_it_waited() {
    let fixture = Fixture::new();
    let mut other = inputs();
    other.init_script = "echo other".to_owned();
    let spare = fixture.build(&other).await;
    let worktrees = &fixture.fake.worktrees;
    let project = fixture.project();
    let release = CancellationToken::new();
    let waits = release.clone();
    let running =
        worktrees.with_git_lock(&project, GitLockOptions::default(), move || async move {
            waits.cancelled().await;
            Ok::<_, WorktreeError>(())
        });
    let mut hold = None;
    let (now, nobody) = (inputs(), folders(&[]));
    let (swept, ()) = tokio::join!(fixture.pool.sweep(&project, Some(&now), &nobody), async {
        while worktrees.waiting_git_jobs(&project) == 0 {
            tokio::task::yield_now().await;
        }
        hold = worktrees.try_hold_worktree_creation(&fixture.path_of(&spare));
        release.cancel();
    });
    swept.unwrap();
    running.await.unwrap();
    assert!(hold.is_some());
    assert_eq!(fixture.spares(), std::slice::from_ref(&spare));
    drop(hold);
    let log = Log::listen();
    fixture.sweep(Some(&now), &[]).await;
    log.assert_has(&format!(
        "INFO [SPARE] startup pass: discarding {spare} (stale settings)"
    ));
    assert!(fixture.spares().is_empty());
}

#[tokio::test]
async fn makes_no_spare_of_a_project_without_a_commit() {
    let mut fixture = Fixture::new();
    fixture.repository = Repository::new();
    let log = Log::listen();
    let signal = CancellationToken::new();
    let project = fixture.project();
    let built = fixture.pool.build(&project, &inputs(), &signal).await;
    assert!(!built.unwrap());
    let lines = log.take();
    let reason = "failed after 0ms: no base branch to cut it from (no-commits)";
    assert!(
        lines.iter().any(|line| line.ends_with(reason)),
        "{lines:#?}"
    );
    assert!(fixture.spares().is_empty());
}
