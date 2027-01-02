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

use kangentic_window_api::messages::{git, ssh, workflows};
use serde::Serialize;

use super::agents::{found, runs, type_in_terminal};
use super::by_itself::plan;
use super::columns::TURN_OVER;
use super::designs::{begin_again, kept_conversation};
use super::rest::{earlier, sessions_that, terminals};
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

/// Another agent on the host, which reads the servers of its tools from `.factory/mcp.json` in its
/// folder. It writes down which ones were there as it started.
const DROID: &str = r"#!NODE
const files = require('node:fs');
const words = process.argv.slice(2);
if (words.includes('--version')) console.log('droid 0.109.1');
else if (process.stdin.isTTY) {
  const folder = process.cwd();
  const servers = JSON.parse(files.readFileSync('.factory/mcp.json', 'utf8')).mcpServers;
  const started = { pid: process.pid, folder, words, servers };
  files.appendFileSync(STARTS, JSON.stringify(started) + '\n');
  process.stdin.setRawMode(true);
  process.stdout.write('droid 0.109.1\r\n\x1b[?25l\x1b[?2004h');
  process.stdin.on('data', (told) => {
    files.appendFileSync(READ, told);
    process.stdout.write('TOLD ' + String(told).replace(/[^ -~]/g, ' '));
    if (/\x03|\/quit/.test(told)) process.exit(0);
  });
}
";

/// Goes before the shell of each terminal on the host. It writes down when it is hung up, lives on the
/// first time, and ends its shell with itself the second time.
const STUBBORN: &str = r"
const files = require('node:fs');
const shell = require('node:child_process').spawn('bash', ['-i'], { stdio: 'inherit' });
let times = 0;
process.on('SIGHUP', () => {
  times += 1;
  files.appendFileSync(HUNG_UP, process.pid + '\n');
  if (times > 1) {
    shell.kill('SIGKILL');
    process.exit(129);
  }
});
shell.on('exit', (code) => process.exit(code ?? 1));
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
    /// The keys that may sign in there.
    let_in: Vec<u8>,
    /// The counts of lines that lay there before.
    counts: Vec<PathBuf>,
}

/// The file with the keys that may sign in at the host.
fn keys_let_in() -> PathBuf {
    Path::new(HOST_HOME).join(".ssh/authorized_keys")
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
            ".local/bin/droid",
            ".factory",
            ".claude",
            ".claude.json",
            ".bash_profile",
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
            let_in: fs::read(keys_let_in()).unwrap(),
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
        host.write_agent(
            "claude",
            &AGENT.replace("MOCK)", &format!("{})", json!(mock))),
        );
        // The app finds an agent on a host by its name alone, in the shell that the user has there.
        let there = output_of(
            Command::new("bash")
                .args(["-lc", "command -v claude"])
                .env("HOME", home),
        );
        assert_eq!(Path::new(there.trim()), agent);
        host
    }

    /// Puts an agent where the app finds it on the host.
    fn write_agent(&self, name: &str, text: &str) {
        // A shell of a sign-in has other folders for programs, so Node is named by its path.
        let node = output_of(Command::new("node").args(["-p", "process.execPath"]));
        let text = text
            .replace("NODE", node.trim())
            .replace("STARTS", &json!(self.starts_file()).to_string())
            .replace("READ", &json!(self.read_file()).to_string());
        let programs = Path::new(HOST_HOME).join(".local/bin");
        write_program(&programs.join(name), &text);
    }

    /// From here on a terminal on the host outlives the first time it is hung up.
    fn has_stubborn_shells(&self) {
        let node = output_of(Command::new("node").args(["-p", "process.execPath"]));
        let program = self.notes.path().join("stubborn.js");
        let text = STUBBORN.replace("HUNG_UP", &json!(self.hung_up_file()).to_string());
        fs::write(&program, text).unwrap();
        let profile = Path::new(HOST_HOME).join(".bash_profile");
        assert!(
            !profile.exists(),
            "{} is of somebody else",
            profile.display()
        );
        // A shell that only runs a command is as ever.
        let text = format!(
            ". \"$HOME/.profile\"\n\
            if [ -t 0 ] && [ -z \"$BASH_EXECUTION_STRING\" ]; then exec '{}' '{}'; fi\n",
            node.trim(),
            program.display()
        );
        fs::write(profile, text).unwrap();
    }

    fn hung_up_file(&self) -> PathBuf {
        self.notes.path().join("hung-up.txt")
    }

    /// The process of a stubborn terminal, once for each time it was hung up.
    fn hung_up(&self) -> Vec<u64> {
        let told = fs::read_to_string(self.hung_up_file()).unwrap_or_default();
        told.lines().map(|line| line.parse().unwrap()).collect()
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

    /// The starts that went on with this conversation.
    fn resumes_of(&self, conversation: &Value) -> Vec<Value> {
        let mut starts = self.starts();
        starts.retain(|start| {
            let words = start["words"].as_array().unwrap();
            words.contains(&json!("--resume")) && start["conversation"] == *conversation
        });
        starts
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
        // A key that a test added opens nothing any more, because its other half is gone.
        let _ = fs::write(keys_let_in(), &self.let_in);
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

/// The folder on this computer that stands for the worktree of a task of the open project.
async fn worktree_of(core: &AgentRun, task_id: &str) -> Value {
    let rows = answer::<tasks::List>(core, json!({ "swimlaneId": null })).await;
    let mut rows = rows.as_array().unwrap().iter();
    let row = rows.find(|row| row["id"] == json!(task_id)).unwrap();
    row["worktree_path"].clone()
}

/// What the Changes panel shows and its commit are those of the folder on the host.
async fn git_answers_for_the_host(core: &AgentRun, afar: &Afar) {
    fs::write(afar.folder.join("door.txt"), "a blue door\n").unwrap();
    let worktree = worktree_of(core, &afar.task_id).await;
    let mut input = json!({
        "worktreePath": worktree, "projectPath": afar.stands_for, "baseBranch": "main",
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

/// The Design agent of the task runs on the host too. Gives how it was started. The project at
/// `asked_at` has the address of the tools.
async fn a_design_agent_starts_there(host: &Host, asked_at: &Path, afar: &Afar) -> Value {
    let before = host.starts().len();
    let agent = Caller::of(asked_at, Some(&afar.session_id)).await;
    // Its own words, so that what an earlier one has read does not count.
    let words = format!("Draw the door for agent {before}.");
    let message = json!({
        "agent": "design", "message": words,
        "taskId": afar.task_id, "project": PROJECT_NAME,
    });
    // For a moment nothing may start on a host whose program is about to be replaced.
    let sent = found("the Design agent is asked", async || {
        let sent = agent.call("kangentic_send_session_message", message.clone());
        sent.await
            .inspect_err(|refusal| eprintln!("the message to the Design agent: {refusal}"))
            .ok()
    })
    .await;
    assert!(sent.contains("Design agent is starting"), "{sent}");
    until("the Design agent has the message", NEXT_WRITE, || {
        host.starts().len() == before + 1 && host.has_read(&words)
    })
    .await;
    let start = host.starts().remove(before);
    let folder = Path::new(start["folder"].as_str().unwrap());
    assert!(folder.starts_with(host.project.path()), "{start}");
    start
}

fn process_of(start: &Value) -> u64 {
    start["pid"].as_u64().unwrap()
}

/// A Command Terminal in the second slot of the project on the host, in which somebody has typed.
/// Gives how its agent was started. On a host the app names the conversation before that, to take
/// it back later.
async fn a_used_terminal(core: &AgentRun, host: &Host, afar: &Afar) -> Value {
    let before = host.starts().len();
    let input = json!({ "projectId": afar.project_id, "slot": "slot-2" });
    core.send::<sessions::SpawnTransient>(json!({ "input": input }))
        .await;
    let terminal = found("the terminal has a conversation", async || {
        terminals(core).await.pop()
    })
    .await;
    until("the terminal's agent runs on the host", NEXT_WRITE, || {
        host.starts().len() > before
    })
    .await;
    let start = host.starts().remove(before);
    assert_eq!(start["folder"], json!(host.folder()));
    assert_eq!(start["conversation"], terminal["agentSessionId"]);
    // A conversation nobody wrote in is not kept.
    type_in_terminal(core, terminal["id"].as_str().unwrap(), "hello\r").await;
    found("what was typed counts", async || {
        let terminal = terminals(core).await.pop()?;
        (host.has_read("hello") && terminal["hasUserInput"] == json!(true)).then_some(())
    })
    .await;
    let conversation = Host::conversation_of(&start);
    say_in(&conversation, 1, "user", "Where is the purple ladder?");
    say_in(&conversation, 2, "assistant", "It leans on the shed.");
    start
}

/// A shell beside the task that stays open. Gives the number of its process.
async fn an_open_shell(core: &AgentRun, host: &Host, afar: &Afar) -> u64 {
    let owner = json!({ "kind": "task", "taskId": afar.task_id });
    let asked = json!({ "projectId": afar.project_id, "owner": owner });
    let shell = answer::<sessions::StartShell>(core, asked).await;
    let told = host.notes.path().join("shell-process.txt");
    let typed = format!("echo $$ > '{}'\r", told.display());
    type_in_terminal(core, shell["id"].as_str().unwrap(), &typed).await;
    let process = || fs::read_to_string(&told).ok()?.trim().parse::<u64>().ok();
    until("the shell has told its number", LIMIT, || {
        process().is_some()
    })
    .await;
    let process = process().unwrap();
    assert!(runs(process));
    process
}

/// How the newest session with this conversation was left, and who paused it.
fn left(core: &AgentRun, project_id: &str, conversation: &Value) -> (String, Option<String>) {
    let file = format!("data/projects/{project_id}.db");
    let file = core.folder.path().join(file);
    let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql = "SELECT status, suspended_by FROM sessions WHERE agent_session_id = ? \
        ORDER BY rowid DESC LIMIT 1";
    let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
    let conversation = conversation.as_str().unwrap();
    database.query_row(sql, [conversation], read).unwrap()
}

/// Waits until the task keeps this conversation of its Design agent for the next start.
async fn the_task_keeps(core: &AgentRun, afar: &Afar, conversation: &Value) {
    until("the task keeps the conversation", LIMIT, || {
        let kept = kept_conversation(core, &afar.project_id, &afar.task_id);
        kept.is_some_and(|kept| kept["agentSessionId"] == *conversation)
    })
    .await;
}

/// A Design agent that a quit left on the host has the conversation that the next message is for.
/// It ends, and a new one goes on with it. Gives the process of that one.
async fn the_design_agent_goes_on(host: &Host, afar: &Afar, before: &Value) -> u64 {
    let next = a_design_agent_starts_there(host, Path::new(&afar.stands_for), afar).await;
    assert_eq!(next["conversation"], before["conversation"]);
    assert_eq!(host.resumes_of(&before["conversation"]).len(), 1);
    until("the one of before has ended", LIMIT, || {
        !runs(process_of(before))
    })
    .await;
    process_of(&next)
}

/// An agent on a host outlives its connection and the app. The next start takes the same one back.
#[tokio::test]
#[ignore = "needs the VM"]
async fn an_agent_on_a_host_goes_on_through_a_cut_and_a_restart_until_its_task_is_done() {
    let _alone = HOST.lock().await;
    let host = Host::furnish(TestBox::here().unwrap());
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
    let designer = a_design_agent_starts_there(&host, &afar.here, &afar).await;
    the_task_keeps(&core, &afar, &designer["conversation"]).await;
    let daemon = daemons();
    assert_eq!(daemon.len(), 1, "{daemon:?}");

    let project = core.project().await;
    core.finish_run().await;
    assert!(runs(afar.agent) && runs(process_of(&designer)));
    assert_eq!(core.left_as(&afar.project_id).0, "running");
    begin_again(&mut core, &project).await;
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
    let designer = the_design_agent_goes_on(&host, &afar, &designer).await;

    move_to(&core, &afar.project_id, &afar.task_id, "Done").await;
    until("both agents have ended", LIMIT, || {
        !runs(afar.agent) && !runs(designer)
    })
    .await;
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

/// A terminal on a host can outlive its kill, and the host lets no second agent of the task start
/// beside it. So the next start ends it, and the agent goes on with its conversation.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_terminal_on_a_host_that_outlived_its_kill_is_ended_by_the_next_start_of_its_task() {
    let _alone = HOST.lock().await;
    let host = Host::furnish(TestBox::here().unwrap());
    host.has_stubborn_shells();
    let (mut core, _) = app_with(&host).await;
    let afar = works_afar(&core, &host).await;
    let asked = json!({ "taskId": afar.task_id, "projectId": afar.project_id });
    core.send::<sessions::Suspend>(asked).await;
    until("the terminal is hung up", LIMIT, || {
        host.hung_up().len() == 1
    })
    .await;
    let terminal = host.hung_up().remove(0);
    // Longer than a terminal has to end by itself.
    sleep(Duration::from_secs(3)).await;
    assert!(runs(terminal), "it ended at its first hang-up");

    let asked = json!({
        "taskId": afar.task_id, "resumePrompt": null, "projectId": afar.project_id,
    });
    core.send::<sessions::Resume>(asked).await;
    until(
        "the agent goes on with its conversation",
        NEXT_WRITE,
        || host.resumes_of(&afar.start["conversation"]).len() == 1,
    )
    .await;
    assert_eq!(host.hung_up(), [terminal, terminal]);
    assert!(!runs(terminal) && !runs(afar.agent));
    let log = fs::read_to_string(&core.log).unwrap();
    assert!(log.contains("earlier terminal cleared (ended_let_go)"));
    let session = running_session(&core, &afar.task_id).await;
    assert_ne!(session["id"], json!(afar.session_id));
    type_in_terminal(&core, session["id"].as_str().unwrap(), "after the pause\r").await;
    until("the agent reads on", LIMIT, || {
        host.has_read("after the pause")
    })
    .await;
    assert_eq!(host.starts().len(), 2, "{:?}", host.starts());
    core.finish_run().await;
}

/// What a half typed message keeps alive on a host with an older program: the task's agent, its
/// Design agent, a shell and a Command Terminal. The message began in the app before, so only the
/// host knows of it.
struct Kept {
    /// How the Command Terminal and the Design agent were started.
    terminal: Value,
    designer: Value,
    shell: u64,
}

/// The new app does not replace the program while a message is half typed.
async fn a_draft_holds_the_update(
    core: &AgentRun,
    host: &Host,
    afar: &Afar,
    terminal: Value,
) -> Kept {
    is_connected(core).await;
    let asked = json!({ "projectId": afar.project_id });
    let are_back = core
        .send::<sessions::WaitForCommandTerminalRestore>(asked)
        .await;
    assert!(are_back, "the panel would open without its terminals");
    let back = found("the terminal is taken back", async || {
        terminals(core).await.pop()
    })
    .await;
    assert_eq!(back["agentSessionId"], terminal["conversation"]);
    assert_eq!(back["commandTerminalSlot"], json!("slot-2"));
    until("the update has found the draft", NEXT_WRITE, || {
        let log = fs::read_to_string(&core.log).unwrap();
        log.contains("left its safe point as the program update began; waiting again")
    })
    .await;
    let session = running_session(core, &afar.task_id).await;
    assert_eq!(session["id"], json!(afar.session_id));
    type_in_terminal(core, &afar.session_id, "thought").await;
    until("the agent has the rest", LIMIT, || host.has_read("thought")).await;

    let asked_at = Path::new(&afar.stands_for);
    let designer = a_design_agent_starts_there(host, asked_at, afar).await;
    let shell = an_open_shell(core, host, afar).await;
    assert!(runs(afar.agent) && runs(process_of(&terminal)));
    assert_eq!(host.starts().len(), 3);
    Kept {
        terminal,
        designer,
        shell,
    }
}

/// The task's agent and the Command Terminal go on with their conversations. A shell and a Design
/// agent end, and nothing starts them again.
async fn all_moved_to_the_new_program(core: &AgentRun, host: &Host, afar: &Afar, kept: &Kept) {
    let conversations = [&afar.start, &kept.terminal].map(|start| &start["conversation"]);
    until("both conversations go on", NEXT_WRITE, || {
        let mut both = conversations.iter();
        both.all(|one| host.resumes_of(one).len() == 1)
    })
    .await;
    for before in [&afar.start, &kept.terminal] {
        let next = host.resumes_of(&before["conversation"]).remove(0);
        assert_eq!(next["folder"], before["folder"]);
    }
    let old = [
        afar.agent,
        kept.shell,
        process_of(&kept.terminal),
        process_of(&kept.designer),
    ];
    until("nothing of before runs", LIMIT, || {
        !old.into_iter().any(runs)
    })
    .await;
    until("the app calls the update done", LIMIT, || {
        let log = fs::read_to_string(&core.log).unwrap();
        log.contains(&format!(
            "updated its program from {OLDER} to {}",
            host.version
        ))
    })
    .await;

    let terminal = found("the terminal is back", async || terminals(core).await.pop()).await;
    assert_eq!(terminal["agentSessionId"], kept.terminal["conversation"]);
    assert_eq!(terminal["commandTerminalSlot"], json!("slot-2"));
    assert_eq!(terminals(core).await.len(), 1);
    // It is not among the ended ones too.
    found("no conversation has ended", async || {
        let ended = earlier(core, &afar.project_id).await;
        ended.is_empty().then_some(())
    })
    .await;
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
    let host = Host::furnish(TestBox::here().unwrap());
    host.starts_an_older_program();
    let (mut core, host_id) = app_with(&host).await;
    let log = core.log.clone();
    until("the app has given up on the update", NEXT_WRITE, || {
        let log = fs::read_to_string(&log).unwrap();
        log.contains("the link came back to another version")
    })
    .await;
    is_connected(&core).await;
    let afar = works_afar(&core, &host).await;
    let terminal = a_used_terminal(&core, &host, &afar).await;
    let program = program_there(&core, &host_id).await;
    assert_eq!(program["version"], json!(OLDER));
    assert_eq!(program["liveSessions"], json!(2));
    type_in_terminal(&core, &afar.session_id, "half a ").await;
    until("the agent has half a message", LIMIT, || {
        host.has_read("half a ")
    })
    .await;
    // The turn that "hello" began is over by then, so that only the draft holds the next app back.
    sleep(TURN_OVER).await;
    let open = terminals(&core).await.pop().unwrap();
    found("both agents wait", async || {
        let asked = json!({ "projectId": afar.project_id });
        let activity = answer::<sessions::GetActivity>(&core, asked).await;
        let both = [open["id"].as_str().unwrap(), afar.session_id.as_str()];
        both.into_iter()
            .all(|id| activity[id] == json!("idle"))
            .then_some(())
    })
    .await;
    let project = core.project().await;
    assert_eq!(project.id, afar.project_id);
    core.finish_run().await;
    assert!(runs(afar.agent) && runs(process_of(&terminal)));

    // From here on the app's own program is the one that starts there.
    let own = Path::new(HOST_HOME)
        .join(".kangentic/host")
        .join(&host.version);
    fs::remove_dir_all(own).unwrap();
    begin_again(&mut core, &project).await;
    let kept = a_draft_holds_the_update(&core, &host, &afar, terminal).await;
    let program = program_there(&core, &host_id).await;
    assert_eq!(program["version"], json!(OLDER));

    // With the message sent and its turn over, nothing would be lost any more.
    type_in_terminal(&core, &afar.session_id, "\r").await;
    all_moved_to_the_new_program(&core, &host, &afar, &kept).await;
    let program = program_there(&core, &host_id).await;
    assert_eq!(program["version"], json!(host.version));

    let session = running_session(&core, &afar.task_id).await;
    type_in_terminal(&core, session["id"].as_str().unwrap(), "after the update\r").await;
    until("the agent reads on", LIMIT, || {
        host.has_read("after the update")
    })
    .await;
    assert_eq!(host.starts().len(), 5, "{:?}", host.starts());
    core.finish_run().await;
}

/// What the page of the hosts asks before a project is there.
async fn the_page_of_hosts_is_answered(core: &AgentRun, host: &Host, host_id: &str) {
    let client = answer::<ssh::DetectClient>(core, json!({ "options": null })).await;
    assert_eq!(client["found"], json!(true), "{client}");
    let version = client["version"].as_str().unwrap();
    assert!(version.starts_with("OpenSSH"), "{client}");

    let settings = core.folder.path().join("home/.ssh");
    fs::create_dir_all(&settings).unwrap();
    let garden = "Host garden\n  HostName garden.example\n  User gardener\n";
    fs::write(settings.join("config"), garden).unwrap();
    let offered = answer::<ssh::ListConfigHosts>(core, json!({})).await;
    let garden = json!({ "alias": "garden", "hostName": "garden.example", "user": "gardener" });
    assert_eq!(offered, json!([garden]));

    // The core takes a path of this computer only from the folder of the test projects.
    let no_key = core.folder.path().join("data/test-projects/no-key");
    fs::create_dir_all(no_key.parent().unwrap()).unwrap();
    fs::write(&no_key, "not a key\n").unwrap();
    let no_key = json!({ "keyFilePath": no_key });
    let refused = refusal::<ssh::CheckKeyFile>(core, no_key).await;
    assert!(refused.contains("not a private key"), "{refused}");

    let home = json!({ "hostId": host_id, "directoryPath": "~" });
    let home = answer::<ssh::ListDirectories>(core, home).await;
    assert_eq!(home["path"], json!(HOST_HOME));
    let name = host.project.path().file_name().unwrap().to_str().unwrap();
    let project = json!({ "name": name, "isGitRepo": true });
    assert!(
        home["entries"].as_array().unwrap().contains(&project),
        "{home}"
    );
    let outside = json!({ "hostId": host_id, "directoryPath": "/etc" });
    let outside = answer::<ssh::ListDirectories>(core, outside).await;
    assert_eq!(outside["insideHome"], json!(false), "{outside}");
    assert_eq!(outside["entries"], json!([]), "{outside}");

    let asked = json!({ "hostId": host_id, "folderPath": host.folder() });
    let project = answer::<ssh::ProbeRemoteFolder>(core, asked).await;
    let expected = json!({ "exists": true, "path": host.folder(), "isGitRepo": true });
    assert_eq!(project, expected);
    let asked = json!({ "hostId": host_id, "folderPath": "/etc" });
    let refused = refusal::<ssh::ProbeRemoteFolder>(core, asked).await;
    assert!(refused.contains("outside the home folder"), "{refused}");

    // The key is still the one that was agreed to, and no other one is taken for it.
    let agreed = how_to_add(core, host).await["expectedFingerprint"].clone();
    let shown = answer::<ssh::ProbeChangedKey>(core, json!({ "hostId": host_id })).await;
    assert_eq!(shown["fingerprint"], agreed);
    let another = format!("SHA256:{}", "A".repeat(43));
    let another = json!({ "hostId": host_id, "shownFingerprint": another });
    let refused = refusal::<ssh::TrustNewKey>(core, another).await;
    assert!(refused.contains("nothing was changed"), "{refused}");

    let again = answer::<ssh::ReconnectHost>(core, json!({ "hostId": host_id })).await;
    assert_eq!(again["host"]["id"], json!(host_id));
    is_connected(core).await;
}

/// A host whose agents run gets another name, and no other way to sign in.
async fn only_its_name_can_change(core: &AgentRun, host: &Host, host_id: &str) {
    let mut input = json!({
        "name": "Elsewhere", "destination": host.address, "signIn": { "method": "config" },
    });
    let asked = json!({ "hostId": host_id, "input": input });
    let refused = refusal::<ssh::UpdateHost>(core, asked).await;
    assert!(
        refused.contains("Stop the terminals running on this host first"),
        "{refused}"
    );
    let hosts = answer::<ssh::ListHosts>(core, json!({})).await;
    assert_eq!(hosts[0]["host"]["name"], json!(HOST_NAME));
    input.as_object_mut().unwrap().remove("signIn");
    let asked = json!({ "hostId": host_id, "input": input });
    answer::<ssh::UpdateHost>(core, asked).await;
    let hosts = answer::<ssh::ListHosts>(core, json!({})).await;
    assert_eq!(hosts[0]["host"]["name"], json!("Elsewhere"));
    assert_eq!(hosts[0]["state"], json!("connected"));
}

/// The task of a workflow on the host.
struct Planned {
    /// The project and the workflow, as a message names them.
    place: Value,
    start: Value,
}

/// Starts a workflow with one task in the open project, and waits until its agent's first turn is
/// over.
async fn a_workflow_runs_there(core: &AgentRun, host: &Host, afar: &Afar) -> Planned {
    let before = host.starts().len();
    let plan = plan(core).await;
    plan.add("Hang the door").await;
    plan.ask("workflow:start", json!({ "resetTaskIds": [] }))
        .await;
    until("the workflow's agent runs on the host", NEXT_WRITE, || {
        host.starts().len() > before
    })
    .await;
    let start = host.starts().remove(before);
    assert_ne!(start["folder"], afar.start["folder"]);
    let task_id = plan.task("Hang the door").await.unwrap();
    let session = running_session(core, &task_id).await;
    assert_eq!(session["agentSessionId"], start["conversation"]);
    let id = session["id"].as_str().unwrap();
    found("its first turn is over", async || {
        let asked = json!({ "projectId": afar.project_id });
        let activity = answer::<sessions::GetActivity>(core, asked).await;
        (activity[id] == json!("idle")).then_some(())
    })
    .await;
    Planned {
        place: plan.place,
        start,
    }
}

/// All that ran there ends with its host, and only a task that no workflow has will come back by
/// itself.
async fn the_host_is_removed(core: &AgentRun, host_id: &str, afar: &Afar, planned: &Planned) {
    core.send::<ssh::RemoveHost>(json!({ "hostId": host_id }))
        .await;
    let by = |who: &str| ("suspended".to_owned(), Some(who.to_owned()));
    let project_id = &afar.project_id;
    let left_as = |start: &Value| left(core, project_id, &start["conversation"]);
    assert_eq!(left_as(&afar.start), by("system"));
    assert_eq!(left_as(&planned.start), by("user"));
    found("the app holds no session there", async || {
        let running = sessions_that(core, |one| {
            one["projectId"] == json!(project_id) && one["status"] == json!("running")
        });
        running.await.is_empty().then_some(())
    })
    .await;
    let hosts = answer::<ssh::ListHosts>(core, json!({})).await;
    assert_eq!(hosts, json!([]));
    assert!(!projects_of(core).await.contains(&PROJECT_NAME.to_owned()));
    let shown = core.send::<projects::GetCurrent>(json!({})).await;
    assert!(shown.is_none(), "{shown:?}");
    let refused = refusal::<workflows::Resume>(core, planned.place.clone()).await;
    assert!(refused.contains("whose SSH host was removed"), "{refused}");
}

/// The task's agent goes on by itself. The workflow waits for its Resume, and the terminal is among
/// the earlier conversations.
async fn the_host_is_added_again(
    core: &AgentRun,
    host: &Host,
    (afar, planned, terminal): (&Afar, &Planned, &Value),
    input: &Value,
) {
    let before = host.starts().len();
    core.send::<ssh::AddHost>(json!({ "input": input })).await;
    is_connected(core).await;
    let conversation = &afar.start["conversation"];
    until("the task's agent goes on", NEXT_WRITE, || {
        host.resumes_of(conversation).len() == 1
    })
    .await;
    let next = host.resumes_of(conversation).remove(0);
    assert_eq!(next["folder"], afar.start["folder"]);
    // Neither of the two others comes.
    sleep(TURN_OVER).await;
    assert_eq!(host.starts().len(), before + 1, "{:?}", host.starts());
    assert_eq!(terminals(core).await, Vec::<Value>::new());
    let ended = earlier(core, &afar.project_id).await;
    assert_eq!(ended, [terminal["conversation"].clone()]);

    core.send::<projects::Open>(json!({ "id": afar.project_id }))
        .await;
    let workflow = core.ask("workflow:get", planned.place.clone()).await;
    assert_eq!(workflow["workflow"]["state"], json!("paused"));
    let report = core.ask("workflow:resume", planned.place.clone()).await;
    assert_eq!(
        report,
        json!({ "resumed": 1, "started": 0, "alreadyRunning": 0, "failed": [] }),
        "{report}"
    );
    until("the workflow's agent goes on", NEXT_WRITE, || {
        host.resumes_of(&planned.start["conversation"]).len() == 1
    })
    .await;
}

/// The page is told what is not committed on the host, and a move to Done takes it away with the
/// worktree.
async fn done_takes_the_changes_along(core: &AgentRun, host: &Host, afar: &Afar) {
    let git = |words: &[&str]| {
        let mut git = Command::new("git");
        output_of(git.args(words).current_dir(&afar.folder))
    };
    let worktree = worktree_of(core, &afar.task_id).await;
    let asked = json!({ "input": { "checkPath": worktree, "taskId": afar.task_id } });
    fs::write(afar.folder.join("door.txt"), "a blue door\n").unwrap();
    fs::write(afar.folder.join("hinge.txt"), "oil it\n").unwrap();
    let changed = git(&["status", "--porcelain"]).lines().count();
    assert!(changed >= 2);
    let pending = answer::<git::CheckPendingChanges>(core, asked).await;
    let expected = json!({
        "hasPendingChanges": true, "uncommittedFileCount": changed, "unpushedCommitCount": 0,
        "currentBranch": git(&["branch", "--show-current"]).trim(),
    });
    assert_eq!(pending, expected);

    let agent = host.resumes_of(&afar.start["conversation"]).remove(0);
    move_to(core, &afar.project_id, &afar.task_id, "Done").await;
    until("the agent has ended", LIMIT, || !runs(process_of(&agent))).await;
    until("its worktree is gone", LIMIT, || !afar.folder.exists()).await;
    let door = fs::read_to_string(host.project.path().join("door.txt")).unwrap();
    assert_eq!(door, "a red door\n");
}

/// A host is removed while a task, a workflow, a shell and a Command Terminal run there. Its
/// address brings back what belongs back. In the end its projects are cleared from this computer,
/// and what is on the host stays.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_host_that_is_removed_ends_its_agents_and_its_address_brings_the_task_back() {
    let _alone = HOST.lock().await;
    let host = Host::furnish(TestBox::here().unwrap());
    let (mut core, host_id) = app_with(&host).await;
    the_page_of_hosts_is_answered(&core, &host, &host_id).await;
    let input = how_to_add(&core, &host).await;

    let afar = works_afar(&core, &host).await;
    let planned = a_workflow_runs_there(&core, &host, &afar).await;
    let terminal = a_used_terminal(&core, &host, &afar).await;
    let shell = an_open_shell(&core, &host, &afar).await;
    only_its_name_can_change(&core, &host, &host_id).await;
    let all = [
        afar.agent,
        shell,
        process_of(&planned.start),
        process_of(&terminal),
    ];
    assert!(all.into_iter().all(runs));

    the_host_is_removed(&core, &host_id, &afar, &planned).await;
    until("nothing of it runs", LIMIT, || !all.into_iter().any(runs)).await;
    let there = (&afar, &planned, &terminal);
    the_host_is_added_again(&core, &host, there, &input).await;
    done_takes_the_changes_along(&core, &host, &afar).await;

    let hosts = answer::<ssh::ListHosts>(&core, json!({})).await;
    assert_eq!(hosts[0]["projectCount"], json!(1), "{hosts}");
    let asked = json!({ "hostId": hosts[0]["host"]["id"] });
    let cleared = answer::<ssh::ClearHostData>(&core, asked).await;
    assert_eq!(cleared, json!({ "foldersLeft": [] }));
    let agent = host.resumes_of(&planned.start["conversation"]).remove(0);
    until("the last agent has ended", LIMIT, || {
        !runs(process_of(&agent))
    })
    .await;
    let hosts = answer::<ssh::ListHosts>(&core, json!({})).await;
    assert_eq!(hosts[0]["projectCount"], json!(0), "{hosts}");
    assert!(!projects_of(&core).await.contains(&PROJECT_NAME.to_owned()));
    assert!(!Path::new(&afar.stands_for).exists());
    assert!(host.project.path().join("door.txt").exists());
    core.finish_run().await;
}

/// Opens the server of the container for its user, and nothing outside of the container.
/// `scripts/port-box/sshd.mjs` has it too.
const PASSWORD: &str = "port-box";

/// The files in a folder and what is in them.
fn files_in(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let files = fs::read_dir(folder).unwrap();
    let files = files.map(|file| file.unwrap().path());
    let mut files: Vec<_> = files
        .map(|file| (file.clone(), fs::read(&file).unwrap()))
        .collect();
    files.sort();
    files
}

/// The old key lies aside while the app tries the new way. It comes back when that one does not
/// work, and goes from both computers when it does.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_new_way_to_sign_in_takes_the_place_of_the_old_one_only_when_it_works() {
    let _alone = HOST.lock().await;
    let host = Host::furnish(TestBox::here().unwrap());
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let mut input = how_to_add(&core, &host).await;
    input["signIn"] = json!({ "method": "create-key", "password": PASSWORD });
    let added = answer::<ssh::AddHost>(&core, json!({ "input": input })).await;
    is_connected(&core).await;
    let host_id = added["host"]["id"].as_str().unwrap();
    let folder = core.folder.path().join("data/ssh").join(host_id);
    let aside = folder.with_file_name(format!("{host_id}.previous"));
    let keys = files_in(&folder);
    let public_key = fs::read_to_string(folder.join("id_ed25519.pub")).unwrap();
    let public_key = public_key.split(' ').nth(1).unwrap();
    let is_let_in = || {
        let keys = fs::read_to_string(keys_let_in()).unwrap();
        keys.contains(public_key)
    };
    assert!(is_let_in());
    let change = |sign_in: Value| {
        let input = json!({
            "name": HOST_NAME, "destination": host.address, "signIn": sign_in,
        });
        json!({ "hostId": host_id, "input": input })
    };
    let row = async || {
        let hosts = answer::<ssh::ListHosts>(&core, json!({})).await;
        hosts[0]["host"].clone()
    };
    let before = row().await;

    let wrong = change(json!({ "method": "create-key", "password": "not this one" }));
    let refused = refusal::<ssh::UpdateHost>(&core, wrong).await;
    assert!(refused.contains("Permission denied"), "{refused}");
    assert_eq!(files_in(&folder), keys);
    assert!(!aside.exists() && is_let_in());
    assert_eq!(row().await, before);

    let own_setup = change(json!({ "method": "config" }));
    answer::<ssh::UpdateHost>(&core, own_setup).await;
    is_connected(&core).await;
    assert_eq!(row().await["key_path"], Value::Null);
    assert!(!folder.exists() && !aside.exists());
    assert!(!is_let_in());

    // Now the app has no key for the host, so there is none to lay aside.
    let own_key = change(json!({ "method": "create-key", "password": PASSWORD }));
    answer::<ssh::UpdateHost>(&core, own_key).await;
    is_connected(&core).await;
    assert_eq!(row().await["key_created"], json!(true));
    assert!(folder.exists() && !aside.exists());
    core.finish_run().await;
}

/// Where the repository on the host names the servers of the user's own tools.
const SERVERS: &str = ".factory/mcp.json";

/// A file that holds a comment. It would be lost if the app wrote the file.
const WITH_COMMENT: &str = "// the ladder is mine\n{ \"mcpServers\": {} }\n";

/// The repository on the host brings its board, and a server of its own for tools. Gives the file
/// that names the server.
fn a_board_and_a_server(host: &Host) -> Value {
    let board = json!({
        "version": 1,
        "columns": [
            { "id": "of-file-1", "name": "To Do", "role": "todo" },
            { "id": "of-file-2", "name": "Sand", "autoSpawn": false },
            { "id": "of-file-3", "name": "Executing" },
            { "id": "of-file-4", "name": "Done", "role": "done" },
        ],
    });
    let servers = json!({ "mcpServers": { "ladder": { "type": "stdio", "command": "ladder" } } });
    let folder = host.project.path();
    fs::create_dir_all(folder.join(".factory")).unwrap();
    fs::write(folder.join("kangentic.json"), board.to_string()).unwrap();
    fs::write(folder.join(SERVERS), servers.to_string()).unwrap();
    let folder = host.folder();
    git_in(&folder, &["add", "."]);
    git_in(&folder, &["commit", "--quiet", "--message=board"]);
    servers
}

/// A script that fills the backlog runs in the project's folder on the host.
async fn a_script_runs_there(core: &AgentRun) {
    let import = async |script: &str| {
        let asked = json!({ "source": "script", "repository": script, "mode": "full" });
        let asked = serde_json::value::to_raw_value(&json!({ "input": asked })).unwrap();
        let answer = core.window.ask_by_name("backlog:importReconcile", asked);
        let answer = answer.await.unwrap().await;
        answer.map_err(|error| error.to_string())
    };
    let item = r#"[{"id":"a","title":"%s","body":"","labels":[]}]"#;
    let script = format!("printf '{item}' \"$(cat door.txt)\"");
    let listed = import(&script).await.unwrap();
    let listed: Value = serde_json::from_str(listed.get()).unwrap();
    assert_eq!(
        listed["issues"][0]["title"],
        json!("a red door"),
        "{listed}"
    );
    let refused = import("exit 3").await.unwrap_err();
    assert!(refused.contains("Script exited with code 3."), "{refused}");
}

/// The user's server and the app's were in the file when the agent read it.
fn has_both_servers(start: &Value) {
    let servers = &start["servers"];
    assert_eq!(servers["ladder"]["command"], json!("ladder"), "{start}");
    assert!(servers["kangentic"]["command"].is_string(), "{start}");
}

/// The agent that plans a workflow starts in the project's folder on the host, once the app can put
/// its server beside the user's. When it has ended, the file is the user's again.
async fn it_plans_a_workflow(core: &AgentRun, host: &Host, servers: &Value) {
    core.set(json!({ "workflows": { "agent": "droid" } })).await;
    let plan = plan(core).await;
    let size = json!({ "cols": 100, "rows": 30 });
    let mut asked = plan.place.clone();
    asked["cols"] = size["cols"].clone();
    asked["rows"] = size["rows"].clone();
    let before = host.starts().len();
    let file = host.project.path().join(SERVERS);
    fs::write(&file, WITH_COMMENT).unwrap();
    let refused = refusal::<workflows::AgentOpen>(core, asked).await;
    assert!(refused.contains("is not plain JSON"), "{refused}");
    assert_eq!(fs::read_to_string(&file).unwrap(), WITH_COMMENT);
    assert_eq!(host.starts().len(), before);

    fs::write(&file, servers.to_string()).unwrap();
    plan.ask("workflow:agentOpen", size).await;
    until("the planning agent runs on the host", NEXT_WRITE, || {
        host.starts().len() > before
    })
    .await;
    let start = host.starts().remove(before);
    assert_eq!(start["folder"], json!(host.folder()));
    has_both_servers(&start);
    plan.ask("workflow:agentPause", json!({})).await;
    until("the planning agent has ended", LIMIT, || {
        !runs(process_of(&start))
    })
    .await;
    until("only the user's server is left", LIMIT, || {
        let left = fs::read_to_string(&file).unwrap_or_default();
        serde_json::from_str::<Value>(&left).is_ok_and(|left| left == *servers)
    })
    .await;
}

/// The Design agent starts in the worktree on the host, and not before the app can put its server
/// there. Gives its process.
async fn it_designs(core: &AgentRun, host: &Host, afar: &Afar, servers: &Value) -> u64 {
    core.set(json!({ "artifacts": { "designAgent": { "agent": "droid" } } }))
        .await;
    let before = host.starts().len();
    let file = afar.folder.join(SERVERS);
    fs::write(&file, WITH_COMMENT).unwrap();
    let agent = Caller::of(&afar.here, Some(&afar.session_id)).await;
    let message = json!({
        "agent": "design", "message": "Draw the ladder.",
        "taskId": afar.task_id, "project": PROJECT_NAME,
    });
    let sent = agent.does("kangentic_send_session_message", message).await;
    assert!(sent.contains("Design agent is starting"), "{sent}");
    until("the message did not go in", NEXT_WRITE, || {
        let log = fs::read_to_string(&core.log).unwrap();
        let mut lines = log.lines();
        lines.any(|line| line.contains("did not go in") && line.contains("is not plain JSON"))
    })
    .await;
    assert_eq!(fs::read_to_string(&file).unwrap(), WITH_COMMENT);
    assert_eq!(host.starts().len(), before);

    fs::write(&file, servers.to_string()).unwrap();
    let start = a_design_agent_starts_there(host, &afar.here, afar).await;
    assert_eq!(start["folder"], json!(afar.folder));
    has_both_servers(&start);
    process_of(&start)
}

/// A repository on the host brings its board, and a file that agents read when they start. The app
/// adds its server to that file and leaves the user's part alone. A script for the backlog runs
/// there too.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_project_on_a_host_has_the_board_of_its_file_and_agents_with_the_users_tools() {
    let _alone = HOST.lock().await;
    let host = Host::furnish(TestBox::here().unwrap());
    host.write_agent("droid", DROID);
    let servers = a_board_and_a_server(&host);
    let (mut core, _) = app_with(&host).await;
    let afar = works_afar(&core, &host).await;
    let columns = core
        .send::<swimlanes::List>(json!({ "projectId": null }))
        .await;
    let names: Vec<_> = columns.iter().map(|column| column.name.as_str()).collect();
    assert_eq!(names, ["To Do", "Sand", "Executing", "Done"]);

    a_script_runs_there(&core).await;
    it_plans_a_workflow(&core, &host, &servers).await;
    let designer = it_designs(&core, &host, &afar, &servers).await;
    move_to(&core, &afar.project_id, &afar.task_id, "Done").await;
    until("all agents have ended", LIMIT, || {
        !runs(afar.agent) && !runs(designer)
    })
    .await;
    core.finish_run().await;
}
