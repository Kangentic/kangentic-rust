//! Asking Codex for its trust in the hooks, and keeping the answer: `tests/unit/codex-hook-overrides.test.ts` and
//! `codex-ssh-remote.test.ts`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_codex::codex::hook_manager::CodexHookSet;
use kangentic_agent_codex::codex::hook_trust::*;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, SshCliPlace};
use kangentic_agent_common::agent::host_files::{HostCommandRequest, HostCommandResult};
use kangentic_agent_common::process::NodeError;
use kangentic_shared_types::SpawnHookTrust;
use serde_json::{Value, json};

use crate::fake_disk::FakeDisk;
use crate::outside::{
    AppServers, Host, detection_of, failed, host_gone, host_printed, pretend_programs,
};
use crate::{Computer, target_named};

const CODEX: &str = "/bin/codex";
const BOUND: Duration = Duration::from_secs(60);
const FIVE_MINUTES: i64 = 5 * 60_000;

/// What Codex lists for the hooks in its arguments.
pub fn listing_for(args: &[String]) -> Value {
    let hooks: Vec<Value> = args
        .iter()
        .filter(|arg| arg.starts_with("hooks."))
        .enumerate()
        .map(|(index, arg)| {
            let (_, command) = arg.split_once("command='").unwrap();
            let (command, rest) = command.split_once("',timeout=").unwrap();
            let timeout: u64 = rest.split_once('}').unwrap().0.parse().unwrap();
            let event = &arg["hooks.".len()..arg.find('=').unwrap()];
            json!({
                "key": format!("/<session-flags>/config.toml:{event}:0:0"), "source": "sessionFlags",
                "command": command, "timeoutSec": timeout, "currentHash": format!("sha256:{index:064x}"),
            })
        })
        .collect();
    json!({ "data": [{ "cwd": "x", "hooks": hooks, "warnings": [], "errors": [] }] })
}

fn has_extended_hooks(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg.starts_with("hooks.SubagentStart="))
}

/// What Codex says to one list of hooks.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Says {
    Listed,
    /// An answer with none of the hooks.
    Unlisted,
    Error,
    Nothing,
}

/// A check, and the app-servers it starts. What each says is decided by `says`, from whether it has the extended
/// hooks.
struct Checked {
    computer: Computer,
    check: CodexHookTrustCheck,
    servers: AppServers,
}

fn checked_on(platform: Platform, says: impl Fn(bool) -> Says + Send + Sync + 'static) -> Checked {
    let computer = Computer::with(FakeDisk::default(), platform);
    computer.disk.put(CODEX, "codex 1");
    let (off_main, _) = pretend_programs(platform, |_| failed("not-started"));
    // The reply does not know its server, so the newest one's arguments are the ones it answers for.
    let servers: Arc<Mutex<Option<AppServers>>> = Arc::default();
    let known = Arc::clone(&servers);
    let played = AppServers::played_by(&off_main, move |method, _| {
        if method == "initialize" {
            return vec![json!({ "result": {} })];
        }
        if method != "hooks/list" {
            return Vec::new();
        }
        let server = Arc::clone(
            known
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .started()
                .last()
                .unwrap(),
        );
        let mut args = server.args.clone();
        if args.is_empty() {
            // cmd gets a script and its arguments as one line.
            args = server.command.split('"').map(str::to_owned).collect();
        }
        match says(has_extended_hooks(&args)) {
            Says::Listed => vec![json!({ "result": listing_for(&args) })],
            Says::Unlisted => vec![json!({ "result": listing_for(&[]) })],
            Says::Error => vec![json!({ "error": null })],
            Says::Nothing => Vec::new(),
        }
    });
    *servers.lock().unwrap() = Some(played.clone());
    let targets = Arc::clone(&detection_of(&computer, Arc::clone(&off_main)).targets);
    let runs = CliRuns::new(off_main, targets, Arc::clone(&computer.disk) as _, platform);
    let check = CodexHookTrustCheck::new(computer.machine.clone(), Arc::new(runs));
    Checked {
        computer,
        check,
        servers: played,
    }
}

fn checked(says: impl Fn(bool) -> Says + Send + Sync + 'static) -> Checked {
    checked_on(Platform::Linux, says)
}

impl Checked {
    async fn read(&self) -> SpawnHookTrust {
        self.check.start(CODEX, None);
        self.check.settle(BOUND).await;
        self.check.reading_for(CODEX).trust
    }

    /// The app-servers that got the extended hooks, and the others.
    fn asked(&self) -> (usize, usize) {
        let servers = self.servers.started();
        let extended = servers
            .iter()
            .filter(|server| has_extended_hooks(&server.args))
            .count();
        (extended, servers.len() - extended)
    }
}

/// Lets work nobody waits for go on.
pub async fn others_go_on() {
    tokio::time::sleep(Duration::from_millis(1)).await;
    for _ in 0..50 {
        tokio::task::yield_now().await;
        tokio::task::spawn_blocking(|| ()).await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn asks_codex_in_a_scratch_home() {
    let checked = checked(|_| Says::Listed);
    assert_eq!(
        checked.check.reading_for(CODEX).trust,
        SpawnHookTrust::Unread
    );
    assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
    let server = &checked.servers.started()[0];
    let scratch = "/tmp/kangentic-codex-hooks-000001";
    assert_eq!(
        (server.command.as_str(), server.args[0].as_str()),
        (CODEX, "app-server")
    );
    assert_eq!(server.args.iter().filter(|arg| *arg == "-c").count(), 10);
    assert_eq!(server.options.cwd, Some(format!("{scratch}/folder")));
    assert_eq!(
        server.options.env.get("CODEX_HOME"),
        Some(&format!("{scratch}/home"))
    );
    let messages = server.messages();
    assert_eq!(
        server.methods(),
        ["initialize", "initialized", "hooks/list"]
    );
    assert_eq!(
        messages[2]["params"],
        json!({ "cwds": [format!("{scratch}/folder")] })
    );
    let state = checked.check.reading_for(CODEX).state_override.unwrap();
    assert!(
        state.starts_with("hooks.state={") && state.contains("SubagentStart"),
        "{state}"
    );
    assert_eq!(
        checked.check.reading_for(CODEX).hook_set,
        CodexHookSet::Extended
    );
    assert!(server.is_stopped());
    others_go_on().await;
    assert_eq!(
        checked
            .computer
            .disk
            .files()
            .into_keys()
            .collect::<Vec<_>>(),
        [CODEX]
    );
}

#[tokio::test(start_paused = true)]
async fn reads_a_program_once_and_again_after_it_changed() {
    let checked = checked(|_| Says::Listed);
    checked.check.start(CODEX, None);
    assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
    assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
    assert_eq!(checked.asked(), (1, 0));
    checked.computer.disk.put(CODEX, "codex 1.1");
    assert_eq!(
        checked.check.reading_for(CODEX).trust,
        SpawnHookTrust::Stale
    );
    assert_eq!(checked.check.reading_for(CODEX).state_override, None);
    assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
    assert_eq!(checked.asked(), (2, 0));

    // A program that is not there is not read.
    checked.check.start("/bin/gone", None);
    assert_eq!(
        checked.check.reading_for("/bin/gone").trust,
        SpawnHookTrust::Unread
    );
}

#[tokio::test(start_paused = true)]
async fn answers_for_the_other_files_of_one_program() {
    let checked = checked_on(Platform::Windows, |_| Says::Listed);
    checked.computer.disk.put(r"C:\npm\codex.cmd", "x");
    checked.check.start(r"C:\npm\codex.cmd", None);
    checked.check.settle(BOUND).await;
    assert!(
        checked
            .check
            .reading_for(r"C:\npm\codex.ps1")
            .state_override
            .is_some()
    );
    assert!(
        checked
            .check
            .reading_for(r"C:\npm\codex")
            .state_override
            .is_some()
    );
    assert_eq!(
        checked
            .check
            .reading_for(r"C:\other\codex.ps1")
            .state_override,
        None
    );
    // Finding another of them is a new read.
    checked.computer.disk.put(r"C:\npm\codex.ps1", "x");
    checked.check.start(r"C:\npm\codex.cmd", None);
    assert_eq!(checked.servers.started().len(), 1);
    checked.check.start(r"C:\npm\codex.ps1", None);
    checked.check.settle(BOUND).await;
    assert_eq!(checked.servers.started().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn falls_back_to_the_base_hooks() {
    for otherwise in [Says::Unlisted, Says::Error] {
        let checked =
            checked(move |is_extended| if is_extended { otherwise } else { Says::Listed });
        assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
        assert_eq!(checked.asked(), (1, 1));
        assert_eq!(
            checked.check.reading_for(CODEX).hook_set,
            CodexHookSet::Base
        );
        let state = checked.check.reading_for(CODEX).state_override.unwrap();
        assert!(!state.contains("SubagentStart"), "{state}");
    }
}

#[tokio::test(start_paused = true)]
async fn tells_an_answer_without_the_hooks_from_a_read_that_failed() {
    for (says, state) in [
        (Says::Unlisted, SpawnHookTrust::NotConfirmed),
        (Says::Error, SpawnHookTrust::ReadFailed),
        (Says::Nothing, SpawnHookTrust::ReadFailed),
    ] {
        let checked = checked(move |_| says);
        assert_eq!(checked.read().await, state, "{says:?}");
        assert_eq!(checked.check.reading_for(CODEX).state_override, None);
    }
    // The answer for the base hooks counts.
    for (extended, base, state) in [
        (Says::Error, Says::Unlisted, SpawnHookTrust::NotConfirmed),
        (Says::Unlisted, Says::Error, SpawnHookTrust::ReadFailed),
    ] {
        let checked = checked(move |is_extended| if is_extended { extended } else { base });
        assert_eq!(checked.read().await, state, "{base:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn reads_again_five_minutes_after_a_failure() {
    let works = Arc::new(Mutex::new(false));
    let does = Arc::clone(&works);
    let checked = checked(move |_| {
        if *does.lock().unwrap() {
            Says::Listed
        } else {
            Says::Error
        }
    });
    assert_eq!(checked.read().await, SpawnHookTrust::ReadFailed);
    checked.computer.clock.move_by(FIVE_MINUTES - 1);
    assert_eq!(checked.read().await, SpawnHookTrust::ReadFailed);
    assert_eq!(checked.asked(), (1, 1));
    checked.computer.clock.move_by(1);
    assert_eq!(checked.read().await, SpawnHookTrust::ReadFailed);
    assert_eq!(checked.asked(), (2, 2));
    *works.lock().unwrap() = true;
    checked.computer.clock.move_by(FIVE_MINUTES - 1);
    assert_eq!(checked.read().await, SpawnHookTrust::ReadFailed);
    checked.computer.clock.move_by(1);
    assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
    assert_eq!(checked.asked(), (3, 2));
}

#[tokio::test(start_paused = true)]
async fn does_not_read_again_once_codex_answered() {
    for says in [Says::Unlisted, Says::Listed] {
        let checked = checked(move |_| says);
        let state = checked.read().await;
        let asked = checked.asked();
        checked.computer.clock.move_by(24 * 60 * 60_000);
        assert_eq!((checked.read().await, checked.asked()), (state, asked));
    }
}

#[tokio::test(start_paused = true)]
async fn asks_for_the_extended_hooks_again_after_their_read_failed() {
    let extended = Arc::new(Mutex::new(Says::Error));
    let says = Arc::clone(&extended);
    let checked = checked(move |is_extended| {
        if is_extended {
            *says.lock().unwrap()
        } else {
            Says::Listed
        }
    });
    let start_again = async |after: i64| {
        checked.computer.clock.move_by(after);
        checked.check.start(CODEX, None);
        // The base hooks stay while the others are asked for.
        assert_eq!(
            checked.check.reading_for(CODEX).trust,
            SpawnHookTrust::Confirmed
        );
        others_go_on().await;
        (checked.asked(), checked.check.reading_for(CODEX).hook_set)
    };
    assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
    assert_eq!(
        start_again(FIVE_MINUTES - 1).await,
        ((1, 1), CodexHookSet::Base)
    );
    assert_eq!(start_again(1).await, ((2, 1), CodexHookSet::Base));
    // It failed again, so it waits again.
    *extended.lock().unwrap() = Says::Listed;
    assert_eq!(
        start_again(FIVE_MINUTES - 1).await,
        ((2, 1), CodexHookSet::Base)
    );
    assert_eq!(start_again(1).await, ((3, 1), CodexHookSet::Extended));
    assert!(
        checked
            .check
            .reading_for(CODEX)
            .state_override
            .unwrap()
            .contains("SubagentStart")
    );
    assert_eq!(
        start_again(FIVE_MINUTES).await,
        ((3, 1), CodexHookSet::Extended)
    );
}

/// An answer without the extended hooks is an answer, so they are not asked for again.
#[tokio::test(start_paused = true)]
async fn asks_no_more_for_extended_hooks_codex_does_not_list() {
    for first in [Says::Unlisted, Says::Error] {
        let extended = Arc::new(Mutex::new(first));
        let says = Arc::clone(&extended);
        let checked = checked(move |is_extended| {
            if is_extended {
                *says.lock().unwrap()
            } else {
                Says::Listed
            }
        });
        assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
        *extended.lock().unwrap() = Says::Unlisted;
        for _ in 0..3 {
            checked.computer.clock.move_by(FIVE_MINUTES);
            checked.check.start(CODEX, None);
            others_go_on().await;
        }
        let retries = usize::from(first == Says::Error);
        assert_eq!(checked.asked(), (1 + retries, 1), "{first:?}");
        assert_eq!(
            checked.check.reading_for(CODEX).hook_set,
            CodexHookSet::Base
        );
    }
}

#[tokio::test(start_paused = true)]
async fn stops_waiting_at_the_bound() {
    let checked = checked(|_| Says::Nothing);
    checked.check.start(CODEX, None);
    let started = tokio::time::Instant::now();
    checked.check.settle(Duration::from_secs(2)).await;
    assert_eq!(started.elapsed(), Duration::from_secs(2));
    assert_eq!(
        checked.check.reading_for(CODEX).trust,
        SpawnHookTrust::Unread
    );
}

#[tokio::test(start_paused = true)]
async fn leaves_the_scratch_folder_to_a_server_that_still_runs() {
    let has_scratch = |checked: &Checked| {
        let folder = "/tmp/kangentic-codex-hooks-000001";
        kangentic_agent_common::files::Files::exists(&*checked.computer.disk, folder)
    };
    for exits in [true, false] {
        let checked = checked(|_| Says::Listed);
        checked.servers.linger();
        assert_eq!(checked.read().await, SpawnHookTrust::Confirmed);
        tokio::time::sleep(Duration::from_secs(9)).await;
        assert!(has_scratch(&checked));
        if exits {
            let server = &checked.servers.started()[0];
            // Output is not its end.
            server.tell(kangentic_agent_common::process::ChildEvent::Stdout(
                b"bye\n".to_vec(),
            ));
            others_go_on().await;
            assert!(has_scratch(&checked));
            server.exits(0);
        } else {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        others_go_on().await;
        assert!(!has_scratch(&checked));
    }
}

#[tokio::test(start_paused = true)]
async fn asks_the_codex_in_a_distro_about_the_script() {
    let checked = checked_on(Platform::Windows, |_| Says::Listed);
    let target = target_named("wsl", "codex").unwrap();
    let path = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\codex";
    let read = |version: &str| CodexTrustReadTarget {
        target: target.clone(),
        version: version.to_owned(),
    };
    checked.check.start(path, Some(read("1")));
    checked.check.settle(BOUND).await;
    // The file is behind the share, so its version stands for it.
    assert_eq!(
        checked.check.reading_for(path).trust,
        SpawnHookTrust::Confirmed
    );
    checked.check.start(path, Some(read("1")));
    assert_eq!(checked.asked(), (1, 0));
    let server = &checked.servers.started()[0];
    let hooks: Vec<&String> = server
        .args
        .iter()
        .filter(|arg| arg.starts_with("hooks."))
        .collect();
    assert!(
        hooks.len() == 10
            && hooks
                .iter()
                .all(|hook| hook.contains("command='sh .kangentic/codex-wsl-hook.sh event "))
    );
    let scratch = "/mnt/c/Temp/kangentic-codex-hooks-000001";
    assert_eq!(
        server.messages()[2]["params"]["cwds"],
        json!([format!("{scratch}/folder")])
    );
    checked.check.start(path, Some(read("2")));
    checked.check.settle(BOUND).await;
    assert_eq!(checked.asked(), (2, 0));
}

pub fn place_on(host: &Host) -> SshCliPlace {
    let target = target_named("ssh", "codex").unwrap();
    let CliPlace::Ssh(place) = target.place().clone() else {
        unreachable!()
    };
    SshCliPlace {
        files: Some(host.files()),
        ..place
    }
}

const HOST_SCRATCH: &str = "/tmp/kangentic-codex-hooks-a1B2c3";

/// A host whose Codex `codex` answers for.
fn host_with(
    codex: impl Fn(&HostCommandRequest) -> HostCommandResult + Send + Sync + 'static,
) -> Host {
    Host::that_answers(move |request| {
        Ok(match request.file.as_str() {
            "sh" => host_printed(HOST_SCRATCH),
            "rm" => host_printed(""),
            _ => codex(request),
        })
    })
}

fn listed_on_host(request: &HostCommandRequest) -> HostCommandResult {
    let answers = [
        json!({ "id": 1, "result": {} }),
        json!({ "id": 2, "result": listing_for(&request.args) }),
    ];
    host_printed(&answers.map(|answer| format!("{answer}\n")).concat())
}

async fn read_host(checked: &Checked, host: &Host, version: &str) -> SpawnHookTrust {
    checked.check.start_on_host(&place_on(host), version);
    checked.check.settle(BOUND).await;
    checked.check.reading_for_host("host-1").trust
}

#[tokio::test(start_paused = true)]
async fn asks_the_codex_of_a_host_once_for_each_version() {
    let checked = checked(|_| Says::Nothing);
    let host = host_with(listed_on_host);
    assert_eq!(
        checked.check.reading_for_host("host-1").trust,
        SpawnHookTrust::Unread
    );
    assert_eq!(
        checked.check.reading_for_host("host-1").hook_set,
        CodexHookSet::Base
    );
    assert_eq!(
        read_host(&checked, &host, "1").await,
        SpawnHookTrust::Confirmed
    );
    assert_eq!(
        checked.check.reading_for_host("host-1").hook_set,
        CodexHookSet::Extended
    );
    assert!(
        checked
            .check
            .reading_for_host("host-1")
            .state_override
            .is_some()
    );
    let [make, ask, remove] = &host.asked()[..] else {
        panic!("{:?}", host.asked())
    };
    assert_eq!(
        (make.file.as_str(), make.args[0].as_str(), make.timeout_ms),
        ("sh", "-c", 10_000)
    );
    assert!(make.args[1].contains("mktemp -d \"$base/kangentic-codex-hooks-XXXXXX\""));
    assert_eq!(
        (ask.file.as_str(), ask.args[0].as_str(), ask.timeout_ms),
        ("codex", "app-server", 20_000)
    );
    assert!(
        ask.args
            .iter()
            .any(|arg| arg.contains("sh .kangentic/codex-wsl-hook.sh event "))
    );
    assert_eq!(
        ask.env.as_ref().unwrap()["CODEX_HOME"],
        format!("{HOST_SCRATCH}/home")
    );
    assert_eq!(ask.stdin_close_after_reply_id, Some(2));
    let sent: Vec<Value> = ask
        .stdin
        .as_ref()
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        sent[2]["params"]["cwds"],
        json!([format!("{HOST_SCRATCH}/folder")])
    );
    assert_eq!(
        (remove.file.as_str(), &remove.args[..]),
        ("rm", &["-rf", "--", HOST_SCRATCH].map(str::to_owned)[..])
    );

    read_host(&checked, &host, "1").await;
    assert_eq!(host.asked().len(), 3);
    read_host(&checked, &host, "2").await;
    assert_eq!(host.asked().len(), 6);
    assert_eq!(
        checked.check.reading_for(CODEX).trust,
        SpawnHookTrust::Unread
    );
}

#[tokio::test(start_paused = true)]
async fn takes_only_a_whole_answer_from_a_host() {
    let failing = |change: fn(&mut HostCommandResult)| {
        host_with(move |request| {
            let mut result = listed_on_host(request);
            change(&mut result);
            result
        })
    };
    let unlisted = |result: &mut HostCommandResult| {
        result.stdout = json!({ "id": 2, "result": {} }).to_string()
    };
    let cases: [(Host, SpawnHookTrust); 7] = [
        (
            failing(|result| result.error = Some("not started".to_owned())),
            SpawnHookTrust::ReadFailed,
        ),
        (
            failing(|result| result.stdout = "no answer".to_owned()),
            SpawnHookTrust::ReadFailed,
        ),
        (
            failing(|result| result.stdout = json!({ "id": 2, "error": {} }).to_string()),
            SpawnHookTrust::ReadFailed,
        ),
        (failing(unlisted), SpawnHookTrust::NotConfirmed),
        (
            failing(|result| {
                *result = host_printed(r#"{"id":2,"result":{}}"#);
                result.timed_out = true;
            }),
            SpawnHookTrust::ReadFailed,
        ),
        (
            failing(|result| {
                *result = host_printed(r#"{"id":2,"result":{}}"#);
                result.code = Some(1);
            }),
            SpawnHookTrust::ReadFailed,
        ),
        // It listed them all, so how it ended does not matter.
        (
            failing(|result| result.code = None),
            SpawnHookTrust::Confirmed,
        ),
    ];
    for (index, (host, state)) in cases.into_iter().enumerate() {
        assert_eq!(
            read_host(&checked(|_| Says::Nothing), &host, "1").await,
            state,
            "case {index}"
        );
        assert_eq!(host.asked().last().unwrap().file, "rm");
    }
    for scratch in [
        "",
        "relative/kangentic-codex-hooks-a",
        "/tmp/a b/kangentic-codex-hooks-a",
        "/tmp/other",
    ] {
        let host = Host::that_answers(move |_| Ok(host_printed(scratch)));
        assert_eq!(
            read_host(&checked(|_| Says::Nothing), &host, "1").await,
            SpawnHookTrust::ReadFailed
        );
        assert!(
            host.asked().iter().all(|asked| asked.file == "sh"),
            "{scratch}"
        );
    }
    // A folder that is named is no folder when making it failed.
    let failures: [fn(&mut HostCommandResult); 2] = [
        |made| made.code = Some(1),
        |made| made.error = Some("not started".to_owned()),
    ];
    for fail in failures {
        let host = Host::that_answers(move |_| {
            let mut made = host_printed(HOST_SCRATCH);
            fail(&mut made);
            Ok(made)
        });
        let state = read_host(&checked(|_| Says::Nothing), &host, "1").await;
        assert_eq!(state, SpawnHookTrust::ReadFailed);
        assert!(host.asked().iter().all(|asked| asked.file == "sh"));
    }
}

#[tokio::test(start_paused = true)]
async fn clears_the_scratch_folder_of_a_host_that_did_not_answer() {
    let host = Host::that_answers(|request| match request.file.as_str() {
        "sh" => Ok(host_printed(HOST_SCRATCH)),
        "rm" => Ok(host_printed("")),
        _ => Err(host_gone()),
    });
    let state = read_host(&checked(|_| Says::Nothing), &host, "1").await;
    assert_eq!(state, SpawnHookTrust::ReadFailed);
    let files: Vec<String> = host.asked().into_iter().map(|asked| asked.file).collect();
    assert_eq!(files, ["sh", "codex", "rm", "sh", "codex", "rm"]);
}

#[tokio::test(start_paused = true)]
async fn a_host_without_a_connection_is_a_read_that_failed() {
    let checked = checked(|_| Says::Nothing);
    let host = Host::that_answers(|_| unreachable!());
    let place = SshCliPlace {
        files: None,
        ..place_on(&host)
    };
    checked.check.start_on_host(&place, "1");
    checked.check.settle(BOUND).await;
    let trust = checked.check.reading_for_host("host-1").trust;
    assert_eq!(trust, SpawnHookTrust::ReadFailed);
    assert_eq!(read_host_codex_version(&place).await.ok(), Some(None));
}

#[tokio::test(start_paused = true)]
async fn falls_back_to_the_base_hooks_on_a_host() {
    let host = host_with(|request| {
        if has_extended_hooks(&request.args) {
            return HostCommandResult {
                timed_out: true,
                ..HostCommandResult::default()
            };
        }
        listed_on_host(request)
    });
    let checked = checked(|_| Says::Nothing);
    assert_eq!(
        read_host(&checked, &host, "1").await,
        SpawnHookTrust::Confirmed
    );
    assert_eq!(
        checked.check.reading_for_host("host-1").hook_set,
        CodexHookSet::Base
    );
}

#[tokio::test]
async fn asks_a_host_for_its_version() {
    let version_of = async |answer: Result<HostCommandResult, NodeError>| {
        let answer = Mutex::new(Some(answer));
        let host = Host::that_answers(move |request| {
            assert_eq!(
                (request.file.as_str(), &request.args[..]),
                ("codex", &["--version".to_owned()][..])
            );
            answer.lock().unwrap().take().unwrap()
        });
        read_host_codex_version(&place_on(&host))
            .await
            .map_err(|error| error.to_string())
    };
    assert_eq!(
        version_of(Ok(host_printed(" codex-cli 0.172.0\n"))).await,
        Ok(Some("codex-cli 0.172.0".to_owned()))
    );
    assert_eq!(version_of(Ok(host_printed(" \n"))).await, Ok(None));
    let missing = HostCommandResult {
        code: Some(127),
        ..host_printed("x")
    };
    assert_eq!(version_of(Ok(missing)).await, Ok(None));
    let late = HostCommandResult {
        timed_out: true,
        ..host_printed("codex-cli 1")
    };
    assert_eq!(version_of(Ok(late)).await, Ok(None));
    let not_started = HostCommandResult {
        error: Some("not started".to_owned()),
        ..host_printed("codex-cli 1")
    };
    assert_eq!(version_of(Ok(not_started)).await, Ok(None));
    let gone = version_of(Err(host_gone())).await;
    assert_eq!(gone, Err("the host is gone".to_owned()));
}
