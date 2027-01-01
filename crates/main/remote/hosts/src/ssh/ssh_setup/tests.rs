use super::keys::*;
use super::*;

use std::collections::BTreeMap;
use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD as STANDARD_KEY;
use indexmap::IndexMap;
use kangentic_agent_common::files::Files;
use kangentic_port_fixtures::{Case, load};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::ssh_run::SshTarget;
use kangentic_remote_link::process::{
    ProgramEvent, ProgramExit, ProgramStop, ProgramWrite, ProgramWriter, RunningProgram, StopMode,
};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::disk::MemoryDisk;
use crate::lock;
use crate::ssh::ssh_key_prompt::{
    KeyPromptDeps, capture_askpass_program, capture_key_prompt, prompting_args,
};
use crate::testing::outcome_of;

pub(crate) const PLATFORMS: [(&str, Platform); 2] =
    [("linux", Platform::Linux), ("win32", Platform::Windows)];
const PUBLIC_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOgIJuDZuvCDEVMrBvKoQm4R5vVmmcYCuZ1F8rK2mSyP kangentic";

pub(crate) fn place(platform: Platform, name: &str) -> String {
    let root = if platform.is_windows() {
        r"C:\data"
    } else {
        "/data"
    };
    platform.join(&[root, name])
}

#[test]
fn words() {
    for (name, platform) in PLATFORMS {
        for case in load(
            env!("CARGO_MANIFEST_DIR"),
            &format!("ssh-setup-words-{name}"),
        ) {
            let text = |index| case.argument::<String>(index);
            match text(0).as_str() {
                "parse" => case.assert_result(&parse_ssh_config_dump(&text(1), &text(2), platform)),
                "token" => case.assert_returns(&known_hosts_token(&text(1), case.argument(2))),
                "fingerprint" => case.assert_returns(&fingerprint_of(&text(1))),
                "pick" => case.assert_returns(&pick_known_hosts_entry(&text(1), &text(2))),
                "isPublicKey" => case.assert_returns(&is_valid_public_key(&text(1))),
                "keyDirectory" => {
                    case.assert_result(&host_key_directory(&text(1), &text(2), platform));
                }
                "isEncrypted" => case.assert_returns(&is_encrypted_openssh_key(&text(1))),
                "askpass" => case.assert_returns(&askpass_program(platform)),
                "capture" => case.assert_returns(&capture_askpass_program(platform)),
                "install" => case.assert_result(&install_key_command(&text(1))),
                "remove" => case.assert_result(&remove_key_command(&text(1))),
                "prompting" => {
                    case.assert_returns(&prompting_args(&case.argument::<Vec<String>>(1)))
                }
                other => panic!("no such function: {other}"),
            }
        }
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Answer {
    /// Missing is 0, and `null` is no code.
    #[serde(deserialize_with = "present")]
    code: Option<Option<i64>>,
    stdout: String,
    stderr: String,
    throws: Option<String>,
}

fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Setting {
    temporary: Option<String>,
    options: Vec<String>,
    env: IndexMap<String, String>,
    dump: Option<String>,
    #[serde(deserialize_with = "present")]
    learns: Option<Option<String>>,
    makes: Option<String>,
    answers: IndexMap<String, Answer>,
    #[serde(deserialize_with = "present")]
    prompts: Option<Option<String>>,
}

/// The `ssh`, `ssh-keygen` and `icacls` of `fixtures/sign-in.ts`.
pub(crate) struct Programs {
    pub(crate) setting: Setting,
    pub(crate) disk: Arc<MemoryDisk>,
    pub(crate) calls: Mutex<Vec<Value>>,
}

pub(crate) fn env_shown(env: &Environment) -> Value {
    let names = [
        "SSH_ASKPASS",
        "SSH_ASKPASS_REQUIRE",
        "DISPLAY",
        "KANGENTIC_SSH_PASSWORD",
        "KANGENTIC_ASKPASS_PROMPT_FILE",
        "CHROME_CRASHPAD_PIPE_NAME",
        "KEPT",
    ];
    let shown = names
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), json!(env.get(name)?))));
    Value::Object(shown.collect())
}

pub(crate) fn kind_of(program: &str, args: &[String]) -> &'static str {
    let has = |wanted: &str| args.iter().any(|argument| argument == wanted);
    match (program, args[0].as_str()) {
        (program, _) if program.contains("icacls") => "icacls",
        ("ssh-keygen", "-F") => "find",
        ("ssh-keygen", "-R") => "remove",
        ("ssh-keygen", _) => "make",
        _ if has("-V") => "version",
        _ if has("-G") => "config",
        _ if args
            .iter()
            .any(|argument| argument.starts_with("UserKnownHostsFile=")) =>
        {
            "probe"
        }
        _ => "install",
    }
}

fn done(code: i64, stdout: &str, stderr: &str) -> SshRunResult {
    SshRunResult {
        code: Some(code),
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
    }
}

impl Programs {
    fn run(&self, run: &ProgramRun) -> Result<SshRunResult> {
        let kind = kind_of(&run.program, &run.args);
        let file = if kind == "icacls" {
            run.args.first()
        } else {
            run.env.get("SSH_ASKPASS")
        };
        let text = file.map(|file| self.disk.read_text(file).unwrap());
        let timeout = u64::try_from(run.timeout.as_millis()).unwrap();
        let env = env_shown(&run.env);
        lock(&self.calls).push(json!([run.program, run.args, timeout, env, text]));
        let Some(own) = self.setting.answers.get(kind) else {
            return Ok(self.answer(kind, &run.args));
        };
        if let Some(message) = &own.throws {
            return Err(HostError::new(message.clone()));
        }
        Ok(SshRunResult {
            code: own.code.unwrap_or(Some(0)),
            stdout: own.stdout.clone(),
            stderr: own.stderr.clone(),
        })
    }

    pub(crate) fn answer(&self, kind: &str, args: &[String]) -> SshRunResult {
        let write = |path: &str, text: &str| self.disk.write(path, text.as_bytes()).unwrap();
        match kind {
            "version" => done(0, "", "OpenSSH_9.5p1, OpenSSL 3.2.0\r\nmore\n"),
            "config" => {
                let usual = "user dev\nhostname lab.example.test\nport 22\nuserknownhostsfile ~/.ssh/known_hosts\n";
                done(0, self.setting.dump.as_deref().unwrap_or(usual), "")
            }
            "probe" => {
                let mut options = args.iter();
                let file =
                    options.find_map(|argument| argument.strip_prefix("UserKnownHostsFile="));
                let key =
                    STANDARD_KEY.encode("a real looking public key blob, long enough to hash");
                let usual = format!("lab.example.test ssh-ed25519 {key}\n");
                let learns = self.setting.learns.clone().unwrap_or(Some(usual));
                if let Some(learns) = learns {
                    write(&file.unwrap().replace('"', ""), &learns);
                }
                done(255, "", "Permission denied (publickey).")
            }
            "make" => {
                let file = args.last().unwrap();
                write(file, "a private key");
                let usual = format!("{PUBLIC_KEY}\n");
                match self.setting.makes.as_deref() {
                    Some("") => {}
                    makes => write(&format!("{file}.pub"), makes.unwrap_or(&usual)),
                }
                done(0, "", "")
            }
            "find" | "remove" => {
                let Ok(text) = self.disk.read_text(&args[3]) else {
                    return done(1, "", &format!("{} not found", args[3]));
                };
                let lines = text.split('\n').filter(|line| !line.is_empty());
                let is_found = |line: &&str| line.split(' ').next() == Some(args[1].as_str());
                let (found, others): (Vec<_>, Vec<_>) = lines.partition(is_found);
                if kind == "remove" {
                    write(
                        &args[3],
                        &others
                            .iter()
                            .map(|line| format!("{line}\n"))
                            .collect::<String>(),
                    );
                    return done(0, "", "");
                }
                if found.is_empty() {
                    return done(1, "", "");
                }
                let told = format!("# Host {} found: line 1\n{}\n", args[1], found.join("\n"));
                done(0, &told, "")
            }
            _ => done(0, "", ""),
        }
    }

    /// The sign-in that asks: `create_ssh_runner`, held in memory.
    fn sign_in(
        &self,
        target: &SshTarget,
        env: &Environment,
        command: &str,
        timeout: Option<Duration>,
    ) -> bool {
        let helper = self.disk.read_text(&env["SSH_ASKPASS"]).unwrap();
        let timeout = timeout.map(|timeout| u64::try_from(timeout.as_millis()).unwrap());
        // The original's runner puts these on this app's environment, which is here already.
        let mut asked = env.clone();
        assert_eq!(asked.shift_remove("KEPT").as_deref(), Some("yes"));
        let call = json!([
            target.ssh_path,
            target.args,
            command,
            timeout,
            env_shown(&asked),
            helper
        ]);
        lock(&self.calls).push(call);
        match &self.setting.prompts {
            Some(None) => return false,
            Some(Some(prompts)) => {
                let file = &env["KANGENTIC_ASKPASS_PROMPT_FILE"];
                self.disk.write(file, prompts.as_bytes()).unwrap();
            }
            None => {}
        }
        true
    }
}

pub(crate) fn unnamed(value: &Map<String, Value>) -> Value {
    let name = Regex::new("kangentic-(probe|askpass|prompt)-[0-9a-f]{12}").unwrap();
    let text = serde_json::to_string(value).unwrap();
    serde_json::from_str(&name.replace_all(&text, "kangentic-$1-RANDOM")).unwrap()
}

async fn replay(case: &Case, platform: Platform) {
    let given: Vec<String> = case.argument(1);
    let setting: Setting = case.argument(2);
    let disk = Arc::new(MemoryDisk::new(case.files()));
    let programs = Arc::new(Programs {
        setting: setting.clone(),
        disk: disk.clone(),
        calls: Mutex::default(),
    });
    let mut own = Environment::from_iter(
        [("CHROME_CRASHPAD_PIPE_NAME", "pipe"), ("KEPT", "yes")]
            .map(|(name, value)| (name.to_owned(), value.to_owned())),
    );
    own.extend(setting.env.clone());
    let environment: ProgramEnv = Arc::new(move || own.clone());
    let temporary_directory = setting.temporary.unwrap_or_else(|| place(platform, "tmp"));
    let runs = programs.clone();
    let setup = SshSetup {
        ssh_path: "ssh".to_owned(),
        ssh_keygen_path: "ssh-keygen".to_owned(),
        ssh_options: setting.options,
        run: Arc::new(move |run| Box::pin(std::future::ready(runs.run(&run)))),
        disk: disk.clone(),
        environment: environment.clone(),
        user_name: Arc::new(|| Ok("dev".to_owned())),
        config_directory: place(platform, "config"),
        temporary_directory: temporary_directory.clone(),
        home_directory: place(platform, "home"),
        platform,
    };
    let argument = |index: usize| given.get(index).map_or("", String::as_str);
    let (first, second, third) = (argument(0), argument(1), argument(2));
    let mut told = match case.argument::<String>(0).as_str() {
        "detect" => outcome_of(&Ok(setup.detect_ssh_client().await)),
        "resolve" => outcome_of(&setup.resolve_target(first).await),
        "probe" => outcome_of(&setup.probe_host_key(first).await),
        "trust" => outcome_of(&setup.trust_host_key(first, second).await),
        "replace" => outcome_of(&setup.replace_host_key(first, second).await),
        "forget" => outcome_of(&setup.forget_host_key(first).await),
        "recorded" => outcome_of(&Ok(setup.read_recorded_fingerprint(first).await)),
        "create" => outcome_of(&setup.create_host_key(first).await),
        "check" => outcome_of(&setup.check_key_file(first).await),
        "import" => outcome_of(&setup.import_host_key(first, second).await),
        "delete" => outcome_of(&setup.delete_host_keys(first).await),
        "install" => outcome_of(
            &setup
                .install_public_key_with_password(first, second, third)
                .await,
        ),
        "prompt" => {
            let runs = programs.clone();
            let deps = KeyPromptDeps {
                ssh_path: "ssh".to_owned(),
                create_runner: Arc::new(move |target, env| {
                    let runs = runs.clone();
                    Arc::new(move |command, options| {
                        let signed_in = runs.sign_in(&target, &env(), &command, options.timeout);
                        let answer = done(255, "", "Permission denied (publickey).");
                        let answer = signed_in.then_some(answer);
                        let answer = answer.ok_or_else(|| RemoteError::new("spawn ssh ENOENT"));
                        Box::pin(std::future::ready(answer))
                    })
                }),
                environment,
                disk: disk.clone(),
                temporary_directory,
                platform,
            };
            outcome_of(&Ok(capture_key_prompt(&given, &deps).await))
        }
        other => panic!("no such step: {other}"),
    };
    told.insert(
        "calls".to_owned(),
        Value::Array(lock(&programs.calls).clone()),
    );
    case.assert_returns(&unnamed(&told));
    case.assert_files(&disk.left());
}

#[tokio::test]
async fn steps() {
    for (name, platform) in PLATFORMS {
        for case in load(
            env!("CARGO_MANIFEST_DIR"),
            &format!("ssh-setup-steps-{name}"),
        ) {
            replay(&case, platform).await;
        }
    }
}

/// The modes are the ones `ssh-setup.ts` names. The recorder's files have none.
#[tokio::test]
async fn keeps_a_copied_key_to_its_owner() {
    let key = "-----BEGIN PRIVATE KEY-----\nabc\n";
    let disk = Arc::new(MemoryDisk::new(&BTreeMap::from([(
        "/key".to_owned(),
        key.to_owned(),
    )])));
    let setup = SshSetup {
        ssh_path: "ssh".to_owned(),
        ssh_keygen_path: "ssh-keygen".to_owned(),
        ssh_options: Vec::new(),
        run: Arc::new(|_| panic!("only Windows runs a program here")),
        disk: disk.clone(),
        environment: Arc::new(Environment::default),
        user_name: Arc::new(|| panic!("only Windows asks for the user")),
        config_directory: "/config".to_owned(),
        temporary_directory: "/tmp".to_owned(),
        home_directory: "/home/dev".to_owned(),
        platform: Platform::Linux,
    };
    let copy = setup.import_host_key("12345678", "/key").await.unwrap();
    assert_eq!(copy, "/config/ssh/12345678/id_imported");
    assert_eq!(disk.mode_of(&copy), Some(0o600));
    assert_eq!(disk.mode_of("/config/ssh/12345678"), Some(0o700));
}

/// A password never shows in a log line about the run.
#[test]
fn does_not_print_the_environment() {
    let run = ProgramRun {
        program: "ssh".to_owned(),
        args: vec!["dev@lab".to_owned()],
        env: [("KANGENTIC_SSH_PASSWORD".to_owned(), "hunter2".to_owned())].into(),
        timeout: Duration::ZERO,
    };
    assert_eq!(
        format!("{run:?}"),
        r#"ProgramRun { program: "ssh", args: ["dev@lab"], .. }"#
    );
}

/// `ssh -V` on Windows, which ends when its input does.
struct WaitsForItsInput(ProgramExit);

struct Stopped(tokio::sync::mpsc::Sender<ProgramEvent>);

impl ProgramStop for Stopped {
    fn stop(&self, _: StopMode) {
        let ended = ProgramEvent::Closed(ProgramExit::Code(1));
        self.0.try_send(ended).unwrap();
    }
}

impl ProgramStarter for WaitsForItsInput {
    fn start(&self, start: ProgramStart) -> std::result::Result<RunningProgram, RemoteError> {
        let never_ends = start.args == ["hangs"];
        let (writer, mut writes) = ProgramWriter::new();
        let (sender, events) = tokio::sync::mpsc::channel(4);
        let (told, exit) = (sender.clone(), self.0.clone());
        tokio::spawn(async move {
            told.send(ProgramEvent::ErrorOutput("words".into()))
                .await
                .unwrap();
            assert_eq!(writes.next().await, Some(ProgramWrite::End));
            if !never_ends {
                told.send(ProgramEvent::Closed(exit)).await.unwrap();
            }
        });
        Ok(RunningProgram {
            events,
            input: (start.input == ProgramInput::Written).then_some(writer),
            stop: Arc::new(Stopped(sender)),
        })
    }
}

/// From `ssh-setup.test.ts`: the input is ended, and a program that was stopped has no code.
// runs-here: the program is a fake.
#[tokio::test(start_paused = true)]
async fn runs_a_program_to_its_end() {
    let run = run_program(Arc::new(WaitsForItsInput(ProgramExit::Code(3))));
    let program = |args: &str| ProgramRun {
        program: "ssh".to_owned(),
        args: vec![args.to_owned()],
        env: Environment::default(),
        timeout: Duration::from_secs(10),
    };
    let ended = run(program("-V")).await.unwrap();
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(3), "words"));
    let stopped = run(program("hangs")).await.unwrap();
    assert_eq!((stopped.code, stopped.stderr.as_str()), (None, "words"));
}

/// Outside the test container the running port starts Git alone, so its page cannot show this program of Windows.
// runs-here: ssh prints its version and ends by itself. It connects to nothing.
#[cfg(windows)]
#[tokio::test]
async fn finds_the_ssh_of_windows() {
    let disk = Arc::new(kangentic_agent_common::files::SystemFiles);
    let root = std::env::var("SystemRoot").unwrap();
    let clients =
        crate::ssh::ssh_client::default_ssh_client_paths(Platform::Windows, Some(&root), |path| {
            disk.stat(path).is_ok()
        });
    assert!(clients.ssh.ends_with(r"\System32\OpenSSH\ssh.exe"));
    let programs = kangentic_remote_link::system_programs::SystemPrograms::new(Arc::new(|_, _| {
        panic!("it ends by itself");
    }));
    let setup = SshSetup {
        ssh_path: clients.ssh,
        ssh_keygen_path: clients.ssh_keygen,
        ssh_options: Vec::new(),
        run: run_program(Arc::new(programs)),
        disk,
        environment: Arc::new(|| std::env::vars().collect()),
        user_name: Arc::new(|| panic!("nobody signs in")),
        config_directory: String::new(),
        temporary_directory: String::new(),
        home_directory: String::new(),
        platform: Platform::Windows,
    };
    let found = setup.detect_ssh_client().await;
    assert!(found.found);
    assert_eq!(found.error, None);
    assert!(found.version.unwrap().starts_with("OpenSSH_for_Windows_"));
}
