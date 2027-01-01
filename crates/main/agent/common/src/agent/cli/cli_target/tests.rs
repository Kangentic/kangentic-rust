//! The recordings, and the cases of `cli-target.test.ts` and `ssh-cli-place.test.ts` that run something.

use super::*;
use crate::agent::fake_wsl::{TestTags, wsl_distros_with};
use crate::agent::host_files::{
    HostAnswer, HostCommandResult, HostFileContent, HostFileWrite, HostFilesChanged,
    JsonPatchRequest, JsonPatchResult, PathPresence, SshPlaceFiles,
};
use crate::lock;
use crate::process::fake::FakeProcesses;
use futures_util::FutureExt;
use kangentic_port_fixtures::{load, work_on_the_drive_of_the_recorder};
use serde::Deserialize;
use serde_json::json;
use std::sync::Mutex;

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");
const CLI_PATH: &str = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\claude";

fn facts() -> WslDistroFacts {
    WslDistroFacts {
        distro: "Ubuntu".to_owned(),
        home_linux: "/home/dev".to_owned(),
        home_unc: r"\\wsl.localhost\Ubuntu\home\dev".to_owned(),
        unc_root: r"\\wsl.localhost\Ubuntu".to_owned(),
        interactive_path: "/home/dev/.nvm/bin:/usr/bin".to_owned(),
        env: IndexMap::from([(
            "CODEX_HOME".to_owned(),
            "/home/dev/.config/codex".to_owned(),
        )]),
        networking_mode: NetworkingMode::Nat,
    }
}

/// A place as a recording holds it.
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum RecordedPlace {
    Wsl {
        distro: String,
        facts: WslDistroFacts,
        linux_cli_path: Option<String>,
    },
    Ssh {
        host_id: String,
        home: String,
        shell_name: String,
        local_home: String,
        roots: Vec<SshRoot>,
        linux_cli_path: Option<String>,
    },
}

impl From<RecordedPlace> for CliPlace {
    fn from(place: RecordedPlace) -> Self {
        match place {
            RecordedPlace::Wsl {
                distro,
                facts,
                linux_cli_path,
            } => Self::Wsl(WslCliPlace {
                distro,
                facts,
                linux_cli_path,
            }),
            RecordedPlace::Ssh {
                host_id,
                home,
                shell_name,
                local_home,
                roots,
                linux_cli_path,
            } => Self::Ssh(SshCliPlace {
                host_id,
                home,
                shell_name,
                local_home,
                roots,
                linux_cli_path,
                files: None,
            }),
        }
    }
}

fn place_json(place: &CliPlace) -> Value {
    let mut value = match place {
        CliPlace::Wsl(place) => {
            json!({ "kind": "wsl", "distro": place.distro, "facts": place.facts })
        }
        CliPlace::Ssh(place) => json!({
            "kind": "ssh",
            "hostId": place.host_id,
            "home": place.home,
            "shellName": place.shell_name,
            "localHome": place.local_home,
            "roots": place.roots,
        }),
    };
    if let Some(path) = place.linux_cli_path() {
        value["linuxCliPath"] = json!(path);
    }
    value
}

fn targets(platform: Platform, environment: Environment) -> (Arc<FakeProcesses>, CliTargets) {
    let processes = Arc::new(FakeProcesses::default());
    let off_main = Arc::new(OffMain::new(processes.clone(), platform, None));
    let distros = Arc::new(wsl_distros_with(facts()));
    let targets = CliTargets::new(off_main, distros, Arc::new(TestTags), platform);
    (
        processes,
        targets.with_environment(Arc::new(move || environment.clone())),
    )
}

#[test]
fn maps_each_path_as_the_original_on_each_platform() {
    work_on_the_drive_of_the_recorder();
    for platform in [Platform::Windows, Platform::Linux] {
        for case in load(FOLDER, &format!("place-paths-{platform}")) {
            let path: String = case.argument(0);
            let place = case
                .argument::<Option<RecordedPlace>>(1)
                .map(CliPlace::from);
            // Node gives such a path the drive of the working folder, and only Windows has one. With the drive it is
            // inside the home on `C:`, and without it is not.
            let is_by_drive = path.starts_with("/Users/dev/homes/a/")
                && matches!(&place, Some(CliPlace::Ssh(ssh)) if ssh.local_home.starts_with("C:"));
            if platform.is_windows() && is_by_drive && !cfg!(windows) {
                continue;
            }
            let there = cli_path_for_target(&path, place.as_ref(), platform);
            let here = host_path_for_target(&path, place.as_ref(), platform);
            let ssh = match &place {
                Some(CliPlace::Ssh(ssh)) => Some((
                    local_path_to_host(&path, &ssh.roots, platform),
                    is_under_local_root(&path, &ssh.roots, platform),
                    is_under_host_root(&path, &ssh.roots),
                    root_path_to_host(&path, ssh, platform),
                    host_path_to_local(&path, &ssh.roots, platform),
                    mirror_path_to_host(&path, ssh, platform),
                    host_path_to_mirror(&path, ssh, platform),
                )),
                _ => None,
            };
            case.assert_returns(&(there, here, drive_mount_to_windows_path(&path), ssh));
        }
    }
}

#[test]
fn stores_and_reads_a_place_as_the_original() {
    for case in load(FOLDER, "stored-places") {
        let raw: Option<String> = case.argument(0);
        let raw = raw.as_deref();
        let stored = parse_stored_cli_target(raw);
        let place = place_of_record(raw);
        let place = place.as_ref();
        case.assert_returns(&(
            &stored,
            place.map(place_json),
            serialize_cli_target(place),
            place
                .and_then(target_of_place)
                .map(|target| place_json(target.place())),
            stored.as_ref().map(stored_place_identity),
            is_same_cli_place(raw, place),
        ));
    }
}

#[test]
fn answers_about_a_place_as_the_original() {
    for case in load(FOLDER, "places") {
        let place = case
            .argument::<Option<RecordedPlace>>(0)
            .map(CliPlace::from);
        let place = place.as_ref();
        let platform = Platform::Windows;
        let session = "a1b2.c-d";
        let home = r"C:\Users\dev";
        case.assert_returns(&(
            serialize_cli_target(place),
            place.map(place_identity),
            shell_for_target(place),
            cli_platform_for_target(place, platform),
            if place.is_some() {
                cli_home_dir(place, home)
            } else {
                home
            },
            remote_export_path(place, "goose", Some(session), platform),
            (
                pulled_project_root("cwd", Some("root"), place),
                pulled_project_root("cwd", Some(""), place),
                pulled_project_root("cwd", None, place),
            ),
            (
                is_same_cli_place(None, place),
                is_same_cli_place(Some(r#"{"kind":"wsl","distro":"UBUNTU"}"#), place),
            ),
        ));
    }
}

#[test]
fn knows_an_id_and_a_path_into_a_distro_as_the_original() {
    for case in load(FOLDER, "wsl-cli-paths") {
        let text: String = case.argument(0);
        let parse = |platform| parse_wsl_cli_path(Some(&text), platform);
        case.assert_returns(&(
            is_plain_id_name(&text),
            parse(Platform::Windows),
            parse(Platform::Linux),
        ));
    }
}

#[test]
fn builds_a_run_in_a_distro_as_the_original() {
    for case in load(FOLDER, "wsl-invocations") {
        let place = CliPlace::from(case.argument::<RecordedPlace>(0));
        let environment: IndexMap<String, String> = case.argument(3);
        let (_, targets) = targets(Platform::Windows, environment);
        let target = CliTarget::new(place, "/home/dev/bin/claude");
        let variables: Vec<(String, Option<String>)> = case.argument(2);
        let args: Vec<String> = case.argument(1);
        let built =
            targets.cli_invocation_for_target(&target, &args, &variables.into_iter().collect());
        case.assert_result(&built.map_err(|error| error.to_string()));
    }
}

#[tokio::test]
async fn finds_the_place_only_for_a_path_and_an_adapter_that_has_one() {
    let (_, on_windows) = targets(Platform::Windows, Environment::new());
    assert_eq!(on_windows.peek_cli_target(Some(CLI_PATH), true), None);
    let found = on_windows
        .resolve_cli_target(Some(CLI_PATH), true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.linux_cli_path(), "/home/dev/.local/bin/claude");
    assert_eq!(
        found.place().linux_cli_path(),
        Some("/home/dev/.local/bin/claude")
    );
    assert!(found.place().is_wsl());
    assert_eq!(
        on_windows.peek_cli_target(Some(CLI_PATH), true),
        Some(found.clone())
    );
    assert_eq!(
        on_windows.resolve_cli_target(Some(CLI_PATH), false).await,
        Ok(None)
    );
    assert_eq!(
        on_windows
            .resolve_cli_target(Some(r"C:\bin\a.exe"), true)
            .await,
        Ok(None)
    );
    assert_eq!(on_windows.resolve_cli_target(None, true).await, Ok(None));
    let (_, on_linux) = targets(Platform::Linux, Environment::new());
    assert_eq!(
        on_linux.resolve_cli_target(Some(CLI_PATH), true).await,
        Ok(None)
    );
    // The list of the test names no distro as running.
    assert!(
        !on_windows
            .may_read_place_unattended(Some(found.place()))
            .await
    );
    assert!(on_windows.may_read_place_unattended(None).await);
}

#[tokio::test]
async fn runs_a_cli_in_its_distro() {
    let environment = Environment::from([
        ("SYSTEMROOT".to_owned(), r"D:\Win".to_owned()),
        ("CHROME_CRASHPAD_PIPE_NAME".to_owned(), "x".to_owned()),
    ]);
    let (processes, targets) = targets(Platform::Windows, environment);
    let place = CliPlace::Wsl(WslCliPlace {
        distro: "Ubuntu".to_owned(),
        facts: facts(),
        linux_cli_path: None,
    });
    let target = CliTarget::new(place, "/bin/claude");
    let run = tokio::spawn(async move {
        let options = ExecCliOptions {
            cwd: Some(r"C:\proj".to_owned()),
            timeout: Duration::from_secs(5),
            env: Some([("NO_COLOR".to_owned(), "1".to_owned())].into()),
            max_buffer: None,
        };
        let args = ["--help".to_owned()];
        targets.exec_cli_for_target(&target, &args, options).await
    });
    while processes.started().is_empty() {
        tokio::task::yield_now().await;
    }
    let child = processes.last();
    child.prints("usage");
    child.exits(0);
    assert_eq!(run.await.unwrap().unwrap().stdout, "usage");
    assert_eq!(child.command, r"D:\Win\System32\wsl.exe");
    assert_eq!(
        child.args[child.args.len() - 2..],
        ["/bin/claude", "--help"]
    );
    assert_eq!(child.options.cwd.as_deref(), Some(r"C:\proj"));
    let environment: Vec<(&str, &str)> = child
        .options
        .env
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        environment,
        [
            ("SYSTEMROOT", r"D:\Win"),
            ("WSL_UTF8", "1"),
            ("NO_COLOR", "1"),
            ("WSLENV", "NO_COLOR/u")
        ]
    );
}

/// A host that gives one answer to every command.
struct FakeHost {
    answer: HostCommandResult,
    asked: Mutex<Vec<HostCommandRequest>>,
}

fn unasked<'a, T: Send + 'a>() -> HostAnswer<'a, T> {
    async { panic!("the test asks for commands only") }.boxed()
}

impl SshPlaceFiles for FakeHost {
    fn read_file<'a>(&'a self, _host_path: &'a str) -> HostAnswer<'a, HostFileContent> {
        unasked()
    }
    fn json_patch(&self, _request: JsonPatchRequest) -> HostAnswer<'_, JsonPatchResult> {
        unasked()
    }
    fn write_files(&self, _files: Vec<HostFileWrite>) -> HostAnswer<'_, HostFilesChanged> {
        unasked()
    }
    fn remove_files(
        &self,
        _paths: Vec<String>,
        _expect: Option<IndexMap<String, String>>,
    ) -> HostAnswer<'_, HostFilesChanged> {
        unasked()
    }
    fn path_presence(&self, _paths: Vec<String>) -> HostAnswer<'_, Vec<PathPresence>> {
        unasked()
    }
    fn run_command(&self, request: HostCommandRequest) -> HostAnswer<'_, HostCommandResult> {
        lock(&self.asked).push(request);
        async { Ok(self.answer.clone()) }.boxed()
    }
    fn is_command_not_started(&self, error: &str) -> bool {
        error.contains("ENOENT")
    }
}

#[tokio::test]
async fn runs_a_cli_on_a_host_as_the_original() {
    let (_, targets) = targets(Platform::Windows, Environment::new());
    for case in load(FOLDER, "host-commands") {
        let host = Arc::new(FakeHost {
            answer: case.argument(0),
            asked: Mutex::default(),
        });
        let place = CliPlace::Ssh(SshCliPlace {
            host_id: "host-a".to_owned(),
            home: "/home/dev".to_owned(),
            shell_name: "bash".to_owned(),
            local_home: String::new(),
            roots: vec![SshRoot {
                local: r"C:\shells\p1".to_owned(),
                host: "/srv/api".to_owned(),
            }],
            linux_cli_path: None,
            files: Some(PlaceFiles(host.clone())),
        });
        let options = ExecCliOptions {
            cwd: case.argument(1),
            timeout: Duration::from_millis(case.argument(2)),
            env: case.argument(3),
            max_buffer: None,
        };
        let target = CliTarget::new(place, "probe-cli");
        let args = ["--version".to_owned()];
        let outcome = match targets.exec_cli_for_target(&target, &args, options).await {
            Ok(output) => json!({ "stdout": output.stdout, "stderr": output.stderr }),
            Err(CliRunError::Host(error)) => json!({
                "message": error.message,
                "stdout": error.stdout,
                "stderr": error.stderr,
                "code": error.exit_code.map_or_else(|| json!(error.code), |code| json!(code)),
                "killed": error.killed,
            }),
            Err(other) => panic!("not an answer of the host: {other:?}"),
        };
        case.assert_returns(&(outcome, lock(&host.asked).clone()));
    }
}

#[tokio::test]
async fn runs_nothing_on_a_host_without_a_connection() {
    let (_, targets) = targets(Platform::Windows, Environment::new());
    let raw = r#"{"kind":"ssh","hostId":"h"}"#;
    let target = CliTarget::new(place_of_record(Some(raw)).unwrap(), "claude");
    let error = targets
        .exec_cli_for_target(&target, &[], ExecCliOptions::default())
        .await;
    assert_eq!(error, Err(CliRunError::NoConnection));
    let error = targets.cli_invocation_for_target(&target, &[], &RunVariables::new());
    assert_eq!(error, Err(CliRunError::NotOnHost));
}

/// A place is the same only over the same connection: a new one has to be seen as a change.
#[test]
fn two_ways_to_a_host_are_the_same_only_when_they_are_one_connection() {
    let host = || {
        Arc::new(FakeHost {
            answer: HostCommandResult::default(),
            asked: Mutex::default(),
        })
    };
    let one = host();
    let files = PlaceFiles(one.clone());
    assert_eq!(files, PlaceFiles(one));
    assert_ne!(files, PlaceFiles(host()));
}
