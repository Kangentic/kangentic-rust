//! A project on another computer, which the app reaches over SSH: its agent, git and the tools
//! there, a connection that is cut, a quit that leaves the agent running, and an update of the
//! program that Kangentic has on the host.
//!
//! The container is its own host. The app of a test has a home folder of its own, and what signs in
//! over SSH has the one of the container's user. So a folder of "this computer" that reaches the
//! host shows. All other tests of this program have homes of their own too, so nothing that lies on
//! the host for a while is seen by them.
//!
//! The expected answers are those that `scripts/port-tools/checks/hosts.mjs` compares with 0.74.0.

use kangentic_artifact_viewer::bridge::messages::{git, ssh};
use serde::Serialize;

use super::agents::{found, runs, type_in_terminal};
use super::task_window::{git_in, say_in};
use super::tools::Caller;
use super::*;

/// The home folder of the user who signs in at the server of the container.
const HOST_HOME: &str = "/home/dev";

/// Where the server writes what it says. `scripts/port-box/inside.mjs` starts it.
const SERVER_LOG: &str = "/box/out/sshd/sshd.log";

/// A host has one program of Kangentic for each user, so only one test at a time may use it.
static HOST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The agent on the host. It writes down where and with what it was started, and what it reads. It
/// shows what it is told, and tells of its turns through the hooks of its settings, as the real one
/// does: the first turn is for the words it was started with, and each Enter begins another.
const AGENT: &str = r"#!NODE
const files = require('node:fs');
const words = process.argv.slice(2);
if (process.stdin.isTTY && words.includes('--settings')) {
  const after = (name) => (words.includes(name) ? words[words.indexOf(name) + 1] : undefined);
  const later = setTimeout;
  // It would end by itself after two minutes.
  const longer = (wait) => (wait === 120000 ? 600000 : wait);
  globalThis.setTimeout = (work, wait, ...given) => later(work, longer(wait), ...given);
  process.env.MOCK_CLAUDE_TUI_REPAINT = '1';
  process.env.MOCK_CLAUDE_TRANSCRIPT_FOLDER = process.cwd().replace(/[^a-zA-Z0-9]/g, '-');
  const conversation = after('--session-id') ?? after('--resume');
  const started = { pid: process.pid, folder: process.cwd(), words, conversation };
  files.appendFileSync(STARTS, JSON.stringify(started) + '\n');
  const tell = (name) => {
    const { hooks } = JSON.parse(files.readFileSync(after('--settings'), 'utf8'));
    const event = { hook_event_name: name, session_id: conversation, cwd: process.cwd() };
    const input = JSON.stringify({ ...event, prompt: 'mock turn' });
    for (const { hooks: all } of hooks[name] ?? []) {
      for (const { command } of all) {
        require('node:child_process').spawnSync('sh', ['-c', command], { input });
      }
    }
  };
  const turn = (wait) => later(() => {
    tell('UserPromptSubmit');
    later(() => tell('Stop'), 200);
  }, wait);
  const first = turn(1500);
  process.stdin.on('data', (told) => {
    files.appendFileSync(READ, told);
    process.stdout.write('\x1b[14;1H\x1b[2KTOLD ' + String(told).replace(/[^ -~]/g, ' '));
    clearTimeout(first);
    if (/[\r\n]$/.test(told)) turn(0);
  });
}
require(MOCK);
";

/// Runs a program to its end, and gives what it printed.
fn output_of(command: &mut Command) -> String {
    let ran = command.output().unwrap();
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{command:?}: {said}");
    String::from_utf8(ran.stdout).unwrap()
}

/// Runs a program to its end, and tells how it went. For the message of a test that failed.
fn told_by(command: &mut Command) -> String {
    match command.output() {
        Ok(ran) => format!(
            "{}\n{}{}",
            ran.status,
            String::from_utf8_lossy(&ran.stdout),
            String::from_utf8_lossy(&ran.stderr)
        ),
        Err(error) => error.to_string(),
    }
}

/// The last lines of a file, or why it cannot be read.
fn end_of(file: &Path) -> String {
    match fs::read(file) {
        Ok(text) => {
            let text = String::from_utf8_lossy(&text);
            let lines: Vec<_> = text.lines().collect();
            lines[lines.len().saturating_sub(60)..].join("\n")
        }
        Err(error) => error.to_string(),
    }
}

fn make_executable(file: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn write_program(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
    make_executable(file);
}

/// The processes with such a folder in `/proc` and such a command, by their numbers.
fn processes(is_one: impl Fn(&Path, &[&str]) -> bool) -> Vec<u64> {
    let mut found = Vec::new();
    for process in fs::read_dir("/proc").unwrap().filter_map(Result::ok) {
        let name = process.file_name();
        let Some(id) = name.to_str().and_then(|name| name.parse().ok()) else {
            continue;
        };
        // One that has ended meanwhile has no command.
        let command = fs::read(process.path().join("cmdline")).unwrap_or_default();
        let command = String::from_utf8_lossy(&command);
        let words: Vec<_> = command.split('\0').collect();
        if is_one(&process.path(), &words) {
            found.push(id);
        }
    }
    found
}

/// The program of Kangentic that holds the terminals on the host.
fn daemons() -> Vec<u64> {
    let programs = format!("{HOST_HOME}/.kangentic/host/");
    processes(|_, words| {
        words.get(1).is_some_and(|file| file.starts_with(&programs))
            && words.get(2) == Some(&"daemon")
    })
}

/// The `ssh` programs of this app and of no other one, which its home folder tells.
fn connections_of(core: &AgentRun) -> Vec<u64> {
    let home = format!("HOME={}", core.folder.path().join("home").display());
    processes(|process, words| {
        Path::new(words[0]).file_name() == Some("ssh".as_ref())
            && fs::read(process.join("environ")).is_ok_and(|variables| {
                variables
                    .split(|byte| *byte == 0)
                    .any(|variable| variable == home.as_bytes())
            })
    })
}

fn kill(process: u64) {
    // It can have ended by itself a moment ago.
    let _ = Command::new("kill")
        .args(["-KILL", &process.to_string()])
        .stderr(Stdio::null())
        .status();
}

/// What is on the host while a test runs. All of it goes with this.
struct Host {
    address: String,
    /// A repository of its own name below the home folder of the host.
    project: TempDir,
    /// What the agent there writes for the test.
    notes: TempDir,
    /// Where the app looks for the program that it puts on a host: beside itself.
    packed: PathBuf,
    /// The version of that program.
    version: String,
    /// What was not on the host before.
    made: Vec<PathBuf>,
    /// The file in which Claude keeps the folders it trusts, when there was one.
    trusted: Option<Vec<u8>>,
    /// The counts of lines that lay there before.
    counts: Vec<PathBuf>,
}

/// What a program that counts its lines leaves where it was started. The programs on the host do
/// not have the variable that names another place.
fn counts_of_lines() -> Vec<PathBuf> {
    let files = fs::read_dir(HOST_HOME).into_iter().flatten().flatten();
    files
        .filter(|file| {
            let name = file.file_name();
            let name = name.to_string_lossy();
            name.starts_with("default") && name.ends_with(".profraw")
        })
        .map(|file| file.path())
        .collect()
}

impl Host {
    fn furnish(_: TestBox) -> Self {
        let home = Path::new(HOST_HOME);
        let agent = home.join(".local/bin/claude");
        for own in [&home.join(".kangentic/host"), &agent] {
            assert!(!own.exists(), "{} is of somebody else", own.display());
        }
        let made = [
            ".kangentic",
            ".kangentic/host",
            ".local",
            ".local/bin/claude",
            ".claude",
            ".claude.json",
        ];
        let made = made.map(|name| home.join(name)).into_iter();
        let notes = tempfile::tempdir().unwrap();
        let project = tempfile::Builder::new().prefix("far-").tempdir_in(home);
        let mut host = Self {
            address: std::env::var("PORT_TEST_SSH_HOST").unwrap(),
            project: project.unwrap(),
            notes,
            packed: the_app().with_file_name("host"),
            version: String::new(),
            made: made.filter(|file| !file.exists()).collect(),
            trusted: fs::read(home.join(".claude.json")).ok(),
            counts: counts_of_lines(),
        };
        host.version = host.pack_program();

        let folder = host.folder();
        start_repository(&folder);
        fs::write(host.project.path().join("door.txt"), "a red door\n").unwrap();
        for words in [
            &["add", "."][..],
            &["commit", "--quiet", "--message=door"],
            &["config", "user.name", "test"],
            &["config", "user.email", "test@example.invalid"],
        ] {
            git_in(&folder, words);
        }

        let mock = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tests/fixtures/mock-claude.js"
        );
        // A shell of a sign-in has other folders for programs, so Node is named by its path.
        let node = output_of(Command::new("node").args(["-p", "process.execPath"]));
        let text = AGENT
            .replace("NODE", node.trim())
            .replace("STARTS", &json!(host.starts_file()).to_string())
            .replace("READ", &json!(host.read_file()).to_string())
            .replace("MOCK)", &format!("{})", json!(mock)));
        write_program(&agent, &text);
        // The app finds an agent on a host by its name alone, in the shell that the user has there.
        let there = output_of(
            Command::new("bash")
                .args(["-lc", "command -v claude"])
                .env("HOME", home),
        );
        assert_eq!(Path::new(there.trim()), agent);
        host
    }

    /// Packs the program for a host as a release has it, and gives its version.
    fn pack_program(&self) -> String {
        let built = the_app().with_file_name("kangentic-host");
        assert!(built.is_file(), "{} is not built", built.display());
        // Without what a debugger reads, or it takes long to pack and to send.
        let program = self.notes.path().join("kangentic-host");
        output_of(Command::new("strip").arg("-o").arg(&program).arg(&built));
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../scripts/port-host-asset.mjs"
        );
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        let mut packing = Command::new("node");
        packing
            .arg(script)
            .arg(&program)
            .arg(&self.packed)
            .arg(arch);
        output_of(&mut packing);
        self.manifest()["version"].as_str().unwrap().to_owned()
    }

    fn manifest(&self) -> Value {
        let manifest = fs::read_to_string(self.packed.join("manifest.json")).unwrap();
        serde_json::from_str(&manifest).unwrap()
    }

    fn folder(&self) -> String {
        self.project.path().to_str().unwrap().to_owned()
    }

    fn starts_file(&self) -> PathBuf {
        self.notes.path().join(STARTS)
    }

    fn read_file(&self) -> PathBuf {
        self.notes.path().join("read.txt")
    }

    fn has_read(&self, text: &str) -> bool {
        fs::read_to_string(self.read_file()).is_ok_and(|read| read.contains(text))
    }

    /// Each start of an agent there. One that is being written is left out.
    fn starts(&self) -> Vec<Value> {
        let starts = fs::read_to_string(self.starts_file()).unwrap_or_default();
        let whole = starts.rfind('\n').map_or("", |end| &starts[..end]);
        whole
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// From here on a program of an older version starts on the host, whatever the app asks for. It
    /// is the same program, and it takes its version from the folder it lies in.
    fn starts_an_older_program(&self) {
        let programs = Path::new(HOST_HOME).join(".kangentic/host");
        let older = programs.join(OLDER);
        fs::create_dir_all(&older).unwrap();
        let asset = &self.manifest()["assets"][0];
        let archive = self.packed.join(asset["file"].as_str().unwrap());
        let mut unpacking = Command::new("tar");
        unpacking.arg("-xzf").arg(archive).arg("-C").arg(&older);
        output_of(&mut unpacking);
        // No file in the archive may be run. The app allows it when it installs the program.
        make_executable(&older.join("node/bin/node"));
        fs::write(older.join(".complete"), "").unwrap();

        // The app takes this for its own program, and sends none.
        let own = programs.join(&self.version);
        let older = older.display();
        let text = format!(
            "#!/bin/sh
case \"$1\" in
  */app/host.js) shift; exec {older}/node/bin/node {older}/app/host.js \"$@\" ;;
  *) exec {older}/node/bin/node \"$@\" ;;
esac
"
        );
        write_program(&own.join("node/bin/node"), &text);
        fs::create_dir_all(own.join("app")).unwrap();
        fs::write(own.join("app/host.js"), "").unwrap();
        fs::write(own.join(".sha256"), asset["sha256"].as_str().unwrap()).unwrap();
        fs::write(own.join(".complete"), "").unwrap();

        // Without a command it says how to use it, and ends with 2.
        let mut asking = Command::new("sh");
        asking.arg(own.join("node/bin/node"));
        asking.arg(own.join("app/host.js"));
        let ran = asking.output().unwrap();
        let said = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(ran.status.code(), Some(2), "the older program: {said}");
        assert!(said.contains("daemon|relay"), "{said}");
    }

    /// What the server and the programs on the host said, for a test that failed. The app writes
    /// down only that a connection ended.
    fn tell(&self) {
        let programs = Path::new(HOST_HOME).join(".kangentic/host");
        let run = programs.join("run");
        for file in [
            PathBuf::from(SERVER_LOG),
            run.join("daemon.log"),
            run.join("last-exit.json"),
        ] {
            eprintln!("--- the end of {}:\n{}", file.display(), end_of(&file));
        }
        eprintln!("--- the programs that hold terminals: {:?}", daemons());
        let mut listing = Command::new("find");
        listing.arg(&programs).args(["-ls"]);
        eprintln!("--- what is installed: {}", told_by(&mut listing));
        // The app starts it with these words. What it prints is for the app alone. It waits 8
        // seconds for the program that holds the terminals, and then says that there is none.
        let own = programs.join(&self.version);
        let mut relay = Command::new("timeout");
        relay
            .arg("12")
            .arg(own.join("node/bin/node"))
            .arg(own.join("app/host.js"))
            .args(["relay", "--dir"])
            .arg(&run)
            .env("HOME", HOST_HOME)
            .stdout(Stdio::null());
        eprintln!(
            "--- the program that the app asks for: {}",
            told_by(&mut relay)
        );
    }

    /// Where Claude keeps a conversation that began in this folder of the host.
    fn conversation_of(start: &Value) -> PathBuf {
        let folder = start["folder"].as_str().unwrap();
        let kept_in = folder.replace(|sign: char| !sign.is_ascii_alphanumeric(), "-");
        let conversation = start["conversation"].as_str().unwrap();
        Path::new(HOST_HOME)
            .join(".claude/projects")
            .join(kept_in)
            .join(format!("{conversation}.jsonl"))
    }
}

impl Drop for Host {
    /// Nothing here may fail, because a test that failed gets here too.
    fn drop(&mut self) {
        // Before the rest, which ends what this may start and removes what it reads.
        if std::thread::panicking() {
            self.tell();
        }
        let starts = fs::read_to_string(self.starts_file()).unwrap_or_default();
        let starts = starts
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok());
        let folder = self.project.path();
        // The number of an agent that has ended can be of another program by now.
        let agents = starts
            .filter_map(|start| start["pid"].as_u64())
            .filter(|agent| {
                fs::read_link(format!("/proc/{agent}/cwd")).is_ok_and(|at| at.starts_with(folder))
            });
        daemons().into_iter().chain(agents).for_each(kill);

        let kept_in = folder.to_string_lossy();
        let kept_in = kept_in.replace(|sign: char| !sign.is_ascii_alphanumeric(), "-");
        let conversations = fs::read_dir(format!("{HOST_HOME}/.claude/projects"));
        let conversations = conversations.into_iter().flatten().flatten();
        let of_project = conversations
            .filter(|kept| kept.file_name().to_string_lossy().starts_with(&kept_in))
            .map(|kept| kept.path());
        let counts = counts_of_lines().into_iter();
        let gone: Vec<_> = of_project
            .chain(counts.filter(|file| !self.counts.contains(file)))
            .chain(self.made.iter().cloned())
            .chain([self.packed.clone()])
            .collect();
        for place in gone {
            // It is one of the two, or it was never made.
            let _ = fs::remove_dir_all(&place);
            let _ = fs::remove_file(&place);
        }
        if let Some(trusted) = &self.trusted {
            // The next test only finds one more folder there.
            let _ = fs::write(format!("{HOST_HOME}/.claude.json"), trusted);
        }
    }
}

/// A version before that of every app.
const OLDER: &str = "0.73.0";

/// What the app calls the host, and the project on it.
const HOST_NAME: &str = "Far away";
const PROJECT_NAME: &str = "Far";

/// The answer as the page gets it.
async fn answer<R: Request>(core: &AgentRun, fields: Value) -> Value
where
    R::Answer: Serialize,
{
    serde_json::to_value(core.send::<R>(fields).await).unwrap()
}

/// The words of a refusal.
async fn refusal<R: Request>(core: &AgentRun, fields: Value) -> String {
    let asked: R = serde_json::from_value(fields).unwrap();
    let Err(refused) = core.window.request(&asked).await else {
        panic!("it was not refused");
    };
    refused.to_string()
}

async fn is_connected(core: &AgentRun) {
    found("the host is connected", async || {
        let hosts = answer::<ssh::ListHosts>(core, json!({})).await;
        (hosts[0]["state"] == json!("connected")).then_some(())
    })
    .await;
}

/// What the program on the host says of itself.
async fn program_there(core: &AgentRun, host_id: &str) -> Value {
    answer::<ssh::HostProgram>(core, json!({ "hostId": host_id })).await
}

async fn how_to_add(core: &AgentRun, host: &Host) -> Value {
    let asked = json!({ "destination": host.address });
    let key = answer::<ssh::ProbeHostKey>(core, asked).await;
    json!({
        "name": HOST_NAME,
        "destination": host.address,
        "signIn": { "method": "config" },
        "expectedFingerprint": key["fingerprint"],
    })
}

/// Adds the host, and gives its id.
async fn add(core: &AgentRun, host: &Host) -> String {
    let input = how_to_add(core, host).await;
    let added = answer::<ssh::AddHost>(core, json!({ "input": input })).await;
    is_connected(core).await;
    added["host"]["id"].as_str().unwrap().to_owned()
}

/// An app with a host. New tasks get a worktree, and a task can have a Design agent.
async fn app_with(host: &Host) -> (AgentRun, String) {
    let core = AgentRun::begin(TestBox::here().unwrap()).await;
    let settings = json!({
        "git": { "worktreesEnabled": true, "autoFetch": false },
        "artifacts": { "designAgent": { "agent": "claude" } },
    });
    core.send::<config::Set>(json!({ "config": settings }))
        .await;
    let host_id = add(&core, host).await;
    (core, host_id)
}

/// The names of the projects in the sidebar.
async fn projects_of(core: &AgentRun) -> Vec<String> {
    let projects = core.send::<projects::List>(json!({})).await;
    projects.into_iter().map(|project| project.name).collect()
}

/// A task of a project on the host, whose agent runs there.
struct Afar {
    /// A project of this computer, whose address of the tools the test uses.
    here: PathBuf,
    project_id: String,
    /// The folder on this computer that stands for the one on the host.
    stands_for: String,
    task_id: String,
    session_id: String,
    /// How its agent was started.
    start: Value,
    agent: u64,
    /// Where the agent works, on the host.
    folder: PathBuf,
}

/// An agent of this computer adds the folder on the host as a project. Then a task there gets its
/// agent.
async fn works_afar(core: &AgentRun, host: &Host) -> Afar {
    let here = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let here = PathBuf::from(here.path);
    let tools = Caller::of(&here, None).await;
    let missing = json!({ "path": format!("{}/gone", host.folder()), "host": HOST_NAME });
    let refused = tools
        .call("kangentic_register_project", missing)
        .await
        .unwrap_err();
    let why = format!("does not exist on {HOST_NAME}");
    assert!(refused.contains(&why), "{refused}");
    let asked = json!({ "path": host.folder(), "host": HOST_NAME, "name": PROJECT_NAME });
    let added = tools.does("kangentic_register_project", asked).await;
    let place = format!("at {} on host {HOST_NAME}.", host.folder());
    assert!(added.contains(&place), "{added}");
    assert!(
        added.contains("Base branch: main (from checked-out branch)."),
        "{added}"
    );

    let listed = core.send::<projects::List>(json!({})).await;
    let project = listed.into_iter().find(|one| one.name == PROJECT_NAME);
    let project = project.unwrap();
    assert_ne!(project.path, host.folder());
    core.send::<projects::Open>(json!({ "id": project.id }))
        .await;
    let input = json!({
        "title": "Paint the door", "description": "", "swimlane_id": core.column("To Do").await,
        "useWorktree": true, "baseBranch": "main",
    });
    let asked = json!({ "input": input, "projectId": project.id });
    let task = core.send::<tasks::Create>(asked).await;
    move_to(core, &project.id, &task.id, "Executing").await;

    until("the agent runs on the host", NEXT_WRITE, || {
        !host.starts().is_empty()
    })
    .await;
    let start = host.starts().remove(0);
    let folder = PathBuf::from(start["folder"].as_str().unwrap());
    let worktrees = host.project.path().join(".kangentic/worktrees");
    assert!(folder.starts_with(worktrees), "{start}");
    let session = running_session(core, &task.id).await;
    assert_eq!(session["agentSessionId"], start["conversation"]);
    let afar = Afar {
        here,
        project_id: project.id,
        stands_for: project.path,
        task_id: task.id,
        session_id: session["id"].as_str().unwrap().to_owned(),
        agent: start["pid"].as_u64().unwrap(),
        start,
        folder,
    };
    // The agent's hooks write on the host, and the app reads them here. They leave out the words.
    found("its first turn is told and over", async || {
        let asked = json!({ "taskId": afar.task_id, "project": PROJECT_NAME });
        let events = tools.call("kangentic_get_session_events", asked).await;
        let activity =
            answer::<sessions::GetActivity>(core, json!({ "projectId": afar.project_id })).await;
        (events.is_ok_and(|events| events.contains("\"prompt\""))
            && activity[&afar.session_id] == json!("idle"))
        .then_some(())
    })
    .await;
    afar
}

async fn move_to(core: &AgentRun, project_id: &str, task_id: &str, column: &str) {
    let input = json!({ "taskId": task_id, "targetSwimlaneId": core.column(column).await });
    core.send::<tasks::Move>(json!({ "input": input, "projectId": project_id }))
        .await;
}

/// The session of a task whose own agent runs and has a conversation. Its Design agent has another.
async fn running_session(core: &AgentRun, task_id: &str) -> Value {
    found("the task has a running session", async || {
        let live = answer::<sessions::List>(core, json!({})).await;
        let mut live = live.as_array().unwrap().iter();
        live.find(|one| {
            one["taskId"] == json!(task_id)
                && one["status"] == json!("running")
                && one["agentSessionId"].is_string()
                && one["designAgentFor"].is_null()
        })
        .cloned()
    })
    .await
}

/// What the Changes panel shows and its commit are those of the folder on the host.
async fn git_answers_for_the_host(core: &AgentRun, afar: &Afar) {
    fs::write(afar.folder.join("door.txt"), "a blue door\n").unwrap();
    let rows = answer::<tasks::List>(core, json!({ "swimlaneId": null })).await;
    let mut rows = rows.as_array().unwrap().iter();
    let row = rows.find(|row| row["id"] == json!(afar.task_id)).unwrap();
    let mut input = json!({
        "worktreePath": row["worktree_path"], "projectPath": afar.stands_for, "baseBranch": "main",
    });
    let changed = answer::<git::DiffFiles>(core, json!({ "input": input })).await;
    let files = changed["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{changed}");
    assert!(files[0].to_string().contains("door.txt"), "{changed}");
    input["filePath"] = json!("door.txt");
    input["status"] = json!("M");
    let content = answer::<git::FileContent>(core, json!({ "input": input })).await;
    assert_eq!(content["original"], json!("a red door\n"));
    assert_eq!(content["modified"], json!("a blue door\n"));

    let asked = json!({
        "target": { "kind": "task", "taskId": afar.task_id },
        "input": { "message": "paint it blue", "pushAfter": false },
        "projectId": afar.project_id,
    });
    let committed = answer::<git::Commit>(core, asked).await;
    let mut log = Command::new("git");
    log.args(["log", "-1", "--format=%s"])
        .current_dir(&afar.folder);
    assert_eq!(output_of(&mut log).trim(), "paint it blue", "{committed}");
}

/// Another agent reads the conversation that lies on the host, and writes to the agent there.
async fn tools_reach_the_agent(host: &Host, afar: &Afar) {
    let tools = Caller::of(&afar.here, None).await;
    let conversation = Host::conversation_of(&afar.start);
    say_in(&conversation, 1, "assistant", "The door is blue now.");
    let task = json!({ "taskId": afar.task_id, "project": PROJECT_NAME });
    found("the conversation came over", async || {
        let read = tools.call("kangentic_get_transcript", task.clone()).await;
        read.is_ok_and(|read| read.contains("The door is blue now."))
            .then_some(())
    })
    .await;
    let mut message = task;
    message["message"] = json!("Take the green paint.");
    let sent = tools.does("kangentic_send_session_message", message).await;
    assert!(sent.contains("\"delivered\""), "{sent}");
    until("the agent has the message", LIMIT, || {
        host.has_read("Take the green paint.")
    })
    .await;
}

/// The shell beside a task opens where its agent works.
async fn a_shell_opens_there(core: &AgentRun, host: &Host, afar: &Afar) {
    let owner = json!({ "kind": "task", "taskId": afar.task_id });
    let asked = json!({ "projectId": afar.project_id, "owner": owner });
    let shell = answer::<sessions::StartShell>(core, asked).await;
    let told = host.notes.path().join("shell.txt");
    let typed = format!("pwd > '{}'; exit\r", told.display());
    type_in_terminal(core, shell["id"].as_str().unwrap(), &typed).await;
    until("the shell has told its folder", LIMIT, || {
        fs::read_to_string(&told).is_ok_and(|at| Path::new(at.trim()) == afar.folder)
    })
    .await;
}

/// Ends the connections of this app alone. The server and those of other tests go on.
async fn is_cut_and_comes_back(core: &AgentRun, host: &Host, afar: &Afar) {
    let cut = connections_of(core);
    assert!(!cut.is_empty());
    cut.iter().copied().for_each(kill);
    until("the app connects again by itself", NEXT_WRITE, || {
        let now = connections_of(core);
        !now.is_empty() && now.iter().all(|one| !cut.contains(one))
    })
    .await;
    is_connected(core).await;
    type_in_terminal(core, &afar.session_id, "after the cut\r").await;
    until("the agent reads on", LIMIT, || {
        host.has_read("after the cut")
    })
    .await;
    assert!(runs(afar.agent));
    assert_eq!(host.starts().len(), 1);
}

/// The Design agent of the task runs on the host too. Gives the number of its process.
async fn a_design_agent_starts_there(host: &Host, afar: &Afar) -> u64 {
    let agent = Caller::of(&afar.here, Some(&afar.session_id)).await;
    let message = json!({
        "agent": "design", "message": "Draw the door.",
        "taskId": afar.task_id, "project": PROJECT_NAME,
    });
    let sent = agent.does("kangentic_send_session_message", message).await;
    assert!(sent.contains("Design agent is starting"), "{sent}");
    until("the Design agent has the message", NEXT_WRITE, || {
        host.starts().len() == 2 && host.has_read("Draw the door.")
    })
    .await;
    let start = host.starts().remove(1);
    let folder = Path::new(start["folder"].as_str().unwrap());
    assert!(folder.starts_with(host.project.path()), "{start}");
    start["pid"].as_u64().unwrap()
}

/// An agent on a host outlives its connection and the app. The next start takes the same one back.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_on_a_host_goes_on_through_a_cut_and_a_restart_until_its_task_is_done() {
    let _alone = HOST.lock().await;
    let test_box = TestBox::here().unwrap();
    let host = Host::furnish(test_box);
    let (mut core, host_id) = app_with(&host).await;
    let program = program_there(&core, &host_id).await;
    assert_eq!(program["version"], json!(host.version));
    assert_eq!(program["liveSessions"], json!(0));
    let mut again = how_to_add(&core, &host).await;
    let twice = refusal::<ssh::AddHost>(&core, json!({ "input": again })).await;
    assert!(twice.contains(HOST_NAME), "{twice}");

    let afar = works_afar(&core, &host).await;
    git_answers_for_the_host(&core, &afar).await;
    tools_reach_the_agent(&host, &afar).await;
    a_shell_opens_there(&core, &host, &afar).await;
    is_cut_and_comes_back(&core, &host, &afar).await;
    let designer = a_design_agent_starts_there(&host, &afar).await;
    let daemon = daemons();
    assert_eq!(daemon.len(), 1, "{daemon:?}");

    core.finish_run().await;
    assert!(runs(afar.agent) && runs(designer));
    assert_eq!(core.left_as(&afar.project_id).0, "running");
    (core.process, core.window) = AgentRun::start(test_box, core.folder.path()).await;
    is_connected(&core).await;
    let session = running_session(&core, &afar.task_id).await;
    assert_eq!(session["id"], json!(afar.session_id));
    found("what it said before is there", async || {
        let asked = json!({ "sessionId": afar.session_id, "requestId": null });
        let shown = answer::<sessions::GetScrollback>(&core, asked).await;
        shown.to_string().contains("after the cut").then_some(())
    })
    .await;
    type_in_terminal(&core, &afar.session_id, "after the restart\r").await;
    until("the agent reads on", LIMIT, || {
        host.has_read("after the restart")
    })
    .await;
    assert!(runs(afar.agent));
    assert_eq!((host.starts().len(), daemons()), (2, daemon));

    move_to(&core, &afar.project_id, &afar.task_id, "Done").await;
    until("the agent has ended", LIMIT, || !runs(afar.agent)).await;
    until("its worktree is gone", LIMIT, || !afar.folder.exists()).await;
    assert!(host.project.path().join("door.txt").exists());

    // A host that is removed takes its projects out of sight, and its address brings them back.
    core.send::<ssh::RemoveHost>(json!({ "hostId": host_id }))
        .await;
    let hosts = answer::<ssh::ListHosts>(&core, json!({})).await;
    assert_eq!(hosts, json!([]));
    assert!(!projects_of(&core).await.contains(&PROJECT_NAME.to_owned()));
    // With another key than the one that was agreed to, nothing is added.
    let fingerprint = std::mem::replace(
        &mut again["expectedFingerprint"],
        json!(format!("SHA256:{}", "A".repeat(43))),
    );
    refusal::<ssh::AddHost>(&core, json!({ "input": again })).await;
    let hosts = answer::<ssh::ListHosts>(&core, json!({})).await;
    assert_eq!(hosts, json!([]));
    again["expectedFingerprint"] = fingerprint;
    core.send::<ssh::AddHost>(json!({ "input": again })).await;
    found("its project is back", async || {
        let projects = projects_of(&core).await;
        projects.contains(&PROJECT_NAME.to_owned()).then_some(())
    })
    .await;
    core.finish_run().await;
}

/// A newer app replaces the program on the host once its agents wait, and each goes on with its
/// conversation.
///
/// An older program without agents is replaced at the first connection. So the first app here gets
/// an older one again when it does that, leaves it for the rest of its run, and an agent starts in
/// it. The next app finds that agent.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_older_program_on_a_host_is_replaced_and_its_agent_goes_on_with_its_conversation() {
    let _alone = HOST.lock().await;
    let test_box = TestBox::here().unwrap();
    let host = Host::furnish(test_box);
    host.starts_an_older_program();
    let (mut core, host_id) = app_with(&host).await;
    let log = core.log.clone();
    let says = |words: &str| fs::read_to_string(&log).unwrap().contains(words);
    until("the app has given up on the update", NEXT_WRITE, || {
        says("the link came back to another version")
    })
    .await;
    is_connected(&core).await;
    let afar = works_afar(&core, &host).await;
    let program = program_there(&core, &host_id).await;
    assert_eq!(program["version"], json!(OLDER));
    assert_eq!(program["liveSessions"], json!(1));
    core.finish_run().await;
    assert!(runs(afar.agent));

    // From here on the app's own program is the one that starts there.
    let own = Path::new(HOST_HOME)
        .join(".kangentic/host")
        .join(&host.version);
    fs::remove_dir_all(own).unwrap();
    (core.process, core.window) = AgentRun::start(test_box, core.folder.path()).await;
    until("the agent starts again", NEXT_WRITE, || {
        host.starts().len() == 2
    })
    .await;
    assert!(!runs(afar.agent));
    let next = host.starts().remove(1);
    assert_eq!(next["conversation"], afar.start["conversation"]);
    assert_eq!(next["folder"], afar.start["folder"]);
    let words = next["words"].as_array().unwrap();
    assert!(words.contains(&json!("--resume")), "{next}");
    let program = program_there(&core, &host_id).await;
    assert_eq!(program["version"], json!(host.version));

    let session = running_session(&core, &afar.task_id).await;
    type_in_terminal(&core, session["id"].as_str().unwrap(), "after the update\r").await;
    until("the agent reads on", LIMIT, || {
        host.has_read("after the update")
    })
    .await;
    core.finish_run().await;
}
