use super::*;
use indexmap::IndexMap;
use kangentic_agent_common::agent::host_files as place;
use kangentic_port_fixtures::load;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, HostFileWrite, HostWriteResult, JsonPatchRefusal,
    JsonPatchRequest, JsonPatchResult, PathPresence, ReadFileResult, RemoveFilesResult,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Mutex;

use crate::files::host_transfer::HostCommandAccess;
use crate::lock;
use crate::testing::outcome_of;

#[derive(Clone, Deserialize)]
struct Detects {
    found: bool,
    path: Option<String>,
    version: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Detection {
    Fails(String),
    Finds(Detects),
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LaunchSetting {
    hosts: Vec<String>,
    probe: String,
    no_resolver: bool,
    detects: Detection,
    require_remote: bool,
    cli: Option<String>,
    #[serde(rename = "override")]
    cli_path_override: Option<String>,
}

impl Default for LaunchSetting {
    fn default() -> Self {
        Self {
            hosts: Vec::new(),
            probe: "found".to_owned(),
            no_resolver: false,
            detects: Detection::Finds(Detects {
                found: true,
                path: Some("/usr/bin/claude".to_owned()),
                version: Some("2.1.0".to_owned()),
            }),
            require_remote: false,
            cli: Some("claude".to_owned()),
            cli_path_override: None,
        }
    }
}

type Asked = Arc<Mutex<Vec<Value>>>;

fn now<T: Send + 'static>(value: T) -> Later<T> {
    Box::pin(std::future::ready(value))
}

/// The one host there is, and this computer's CLI.
struct FakeLaunch {
    asked: Asked,
    setting: LaunchSetting,
    platform: Platform,
}

impl FakeLaunch {
    fn has(&self, what: &str) -> bool {
        self.setting.hosts.iter().any(|entry| entry == what)
    }

    fn project(&self) -> &'static str {
        if self.platform.is_windows() {
            r"C:\data\shell"
        } else {
            "/data/shell"
        }
    }
}

struct FakeFiles {
    asked: Asked,
    host_id: String,
}

impl FakeFiles {
    fn answer<T: Send + 'static>(
        &self,
        name: &str,
        given: &[Value],
        result: T,
    ) -> Later<Result<T>> {
        let mut asked = vec![json!(name), json!(self.host_id)];
        asked.extend_from_slice(given);
        lock(&self.asked).push(Value::Array(asked));
        now(Ok(result))
    }
}

impl HostCommandAccess for FakeFiles {
    fn run_command(&self, request: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        let result = HostCommandResult {
            code: None,
            stdout: "out".to_owned(),
            stderr: "err".to_owned(),
            timed_out: true,
            error: Some("spawn x ENOENT".to_owned()),
        };
        self.answer("runCommand", &[json!(request)], result)
    }
}

impl HostFiles for FakeFiles {
    fn read_file(&self, host_path: &str) -> Later<Result<ReadFileResult>> {
        let result = ReadFileResult {
            exists: true,
            content: Some("{}".to_owned()),
        };
        self.answer("readFile", &[json!(host_path)], result)
    }

    fn json_patch(&self, request: &JsonPatchRequest) -> Later<Result<JsonPatchResult>> {
        let refused = JsonPatchResult::refused(JsonPatchRefusal::NotAnObject);
        self.answer("jsonPatch", &[json!(request)], refused)
    }

    fn write_files(&self, files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>> {
        let result = HostWriteResult {
            written: 1,
            conflicts: Some(vec!["/x".to_owned()]),
        };
        self.answer("writeFiles", &[json!(files)], result)
    }

    fn remove_files_as(
        &self,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        let result = RemoveFilesResult {
            removed: 2,
            conflicts: None,
        };
        self.answer("removeFiles", &[json!(paths), json!(expect)], result)
    }

    fn presence_of(&self, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        let result = vec![PathPresence::Present, PathPresence::Absent];
        self.answer("pathPresence", &[json!(paths)], result)
    }
}

impl LaunchHosts for FakeLaunch {
    fn remote_of_project_path(&self, project_path: &str) -> Result<Option<ProjectRemote>> {
        Ok((project_path == self.project()).then(|| ProjectRemote {
            host_id: "host-a".to_owned(),
            path: "/home/dev/api".to_owned(),
        }))
    }

    fn host_info(&self, host_id: &str) -> Later<Result<HostInfo>> {
        lock(&self.asked).push(json!(["hostInfo", host_id]));
        now(if self.has("info-fails") {
            Err(HostError::new("Lab box is not connected."))
        } else {
            Ok(HostInfo {
                home: "/home/dev".to_owned(),
                shell_path: "/usr/bin/fish".to_owned(),
                shell_name: "fish".to_owned(),
            })
        })
    }

    fn files(&self, host_id: &str) -> Arc<dyn HostFiles> {
        Arc::new(FakeFiles {
            asked: self.asked.clone(),
            host_id: host_id.to_owned(),
        })
    }

    fn home_mirror(&self, host_id: &str) -> String {
        let mirror = if self.platform.is_windows() {
            r"C:\data\mirror"
        } else {
            "/data/mirror"
        };
        self.platform.join(&[mirror, host_id])
    }

    fn probe_agent(&self, host_id: &str, cli_name: &str) -> Later<HostAgentProbe> {
        lock(&self.asked).push(json!(["probe", host_id, cli_name]));
        now(HostAgentProbe {
            status: match self.setting.probe.as_str() {
                "missing" => HostAgentStatus::Missing,
                "unknown" => HostAgentStatus::Unknown,
                _ => HostAgentStatus::Found,
            },
            version: None,
            detail: None,
        })
    }

    fn host_name(&self, _host_id: &str) -> Result<Option<String>> {
        Ok((!self.has("unnamed")).then(|| "Lab box".to_owned()))
    }

    fn is_host_removed(&self, _host_id: &str) -> Result<bool> {
        Ok(self.has("removed"))
    }

    fn is_host_updating(&self, _host_id: &str) -> bool {
        self.has("updating")
    }
}

impl LocalCli for FakeLaunch {
    fn detect(&self, cli_path_override: Option<&str>) -> Later<Result<AgentInfo>> {
        lock(&self.asked).push(json!(["detect", cli_path_override]));
        now(match self.setting.detects.clone() {
            Detection::Fails(message) => Err(HostError::new(message)),
            Detection::Finds(found) => Ok(AgentInfo {
                found: found.found,
                path: found.path,
                version: found.version,
                ..AgentInfo::default()
            }),
        })
    }

    fn target_of<'a>(&'a self, _cli_path: &'a str) -> BoxFuture<'a, Result<Option<CliTarget>>> {
        now(Ok(None))
    }
}

/// Every call a place offers, once.
async fn use_files(files: &place::PlaceFiles) -> Vec<Value> {
    let at = |names: &[&str]| {
        names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
    };
    let read = files.read_file("/home/dev/a").await.unwrap();
    let request = place::JsonPatchRequest {
        path: "/home/dev/b".to_owned(),
        ops: vec![
            place::JsonPatchOp::Set {
                at: at(&["a"]),
                value: json!(1),
            },
            place::JsonPatchOp::SetDefault {
                at: at(&["b"]),
                value: json!([2]),
            },
            place::JsonPatchOp::AddToArray {
                at: at(&["c", "d"]),
                value: json!("x"),
            },
            place::JsonPatchOp::CopyIfAbsent {
                from: at(&["a"]),
                at: at(&["e"]),
                fallback: json!([]),
            },
        ],
        lock_directory: Some("/home/dev/b.lock".to_owned()),
    };
    let patched = files.json_patch(request).await.unwrap();
    let write = |path: &str, content: &str| place::HostFileWrite {
        path: path.to_owned(),
        content: content.to_owned(),
        mode: None,
        expect: None,
        keep_existing_mode: None,
    };
    let whole = place::HostFileWrite {
        mode: Some(0o600),
        expect: Some(None),
        keep_existing_mode: Some(true),
        ..write("/x", "c")
    };
    let written = files
        .write_files(vec![whole, write("/y", "")])
        .await
        .unwrap();
    let expect = IndexMap::from_iter([("/x".to_owned(), "c".to_owned())]);
    let removed = files
        .remove_files(at(&["/x", "/y"]), Some(expect))
        .await
        .unwrap();
    let presence = files.path_presence(at(&["/x", "/y"])).await.unwrap();
    let command = place::HostCommandRequest {
        file: "claude".to_owned(),
        args: at(&["-p"]),
        cwd: Some("/home/dev".to_owned()),
        env: Some(IndexMap::from_iter([("A".to_owned(), "1".to_owned())])),
        stdin: Some("in".to_owned()),
        stdin_close_after_reply_id: Some(3),
        timeout_ms: 1500,
    };
    let ran = files.run_command(command).await.unwrap();
    assert!(files.is_command_not_started(ran.error.as_deref().unwrap()));
    assert_eq!(removed.conflicts, None);
    vec![
        json!(read),
        json!(patched),
        json!({ "written": written.count, "conflicts": written.conflicts }),
        json!({ "removed": removed.count }),
        json!(presence),
        json!(ran),
    ]
}

fn place_of(launch: &RemoteLaunch) -> &SshCliPlace {
    match launch.target.place() {
        CliPlace::Ssh(place) => place,
        CliPlace::Wsl(_) => panic!("a host is reached over SSH"),
    }
}

struct Start<'a> {
    kind: String,
    project_path: Option<&'a str>,
    cwd: &'a str,
}

async fn launch(fake: &Arc<FakeLaunch>, start: Start<'_>) -> Result<Value> {
    let resolver = RemoteLaunchResolver {
        hosts: fake.clone(),
        platform: fake.platform,
    };
    let agent = LaunchAgent {
        display_name: "Claude Code",
        remote_cli_name: fake.setting.cli.as_deref(),
    };
    let Start {
        kind,
        project_path,
        cwd,
    } = start;
    if kind == "shell" {
        return Ok(json!(resolver.resolve_shell(project_path, cwd).await?));
    }
    if kind == "cli" {
        let input = SpawnCliInput {
            project_path,
            cwd,
            agent,
            cli_path_override: fake.setting.cli_path_override.as_deref(),
            require_remote: fake.setting.require_remote,
        };
        let resolver = (!fake.setting.no_resolver).then_some(&resolver);
        let Some(cli) = resolve_spawn_cli(resolver, &**fake, input).await? else {
            return Ok(Value::Null);
        };
        let on_host = cli.cli_target.map(|target| {
            if target.place().is_ssh() {
                "ssh"
            } else {
                "wsl"
            }
        });
        return Ok(json!({
            "cliPath": cli.cli_path, "onHost": on_host,
            "remote": cli.remote_launch.map(|launch| launch.remote), "version": cli.version,
        }));
    }
    let Some(launch) = resolver.resolve(project_path, cwd, agent).await? else {
        return Ok(Value::Null);
    };
    let place = place_of(&launch);
    let answers = use_files(place.files.as_ref().unwrap()).await;
    let shown = json!({
        "kind": "ssh", "hostId": place.host_id, "home": place.home, "shellName": place.shell_name,
        "localHome": place.local_home, "roots": place.roots, "linuxCliPath": launch.target.linux_cli_path(),
    });
    Ok(json!({ "launch": { "place": shown, "remote": launch.remote }, "answers": answers }))
}

async fn launches_as_the_original_does(fixture: &str, platform: Platform) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let asked = Asked::default();
        let fake = Arc::new(FakeLaunch {
            asked: asked.clone(),
            setting: case.argument(3),
            platform,
        });
        let (project_path, cwd): (Option<String>, String) = (case.argument(1), case.argument(2));
        let start = Start {
            kind: case.argument(0),
            project_path: project_path.as_deref(),
            cwd: &cwd,
        };
        let mut result: Map<String, Value> = outcome_of(&launch(&fake, start).await);
        result.insert("asked".to_owned(), json!(*lock(&asked)));
        case.assert_returns(&result);
    }
}

// runs-here: a start is only worked out, and nothing starts.
#[tokio::test]
async fn sends_a_start_to_its_host_from_linux() {
    launches_as_the_original_does("remote-launch-linux", Platform::Linux).await;
}

// runs-here: a start is only worked out, and nothing starts.
#[tokio::test]
async fn sends_a_start_to_its_host_from_windows() {
    launches_as_the_original_does("remote-launch-win32", Platform::Windows).await;
}
