//! What Kilo is started with, what it prints, and what its server is asked.

use std::collections::BTreeMap;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::wsl_hook_transport::McpServerLaunch;
use kangentic_agent_kilo::SpawnCommandOptions;
use kangentic_agent_kilo::*;
use kangentic_agent_launch::hooks::KangenticMcpServer;
use kangentic_agent_launch::launch::FreshLaunch;
use kangentic_agent_opencode::opencode::{activity_plugin_url, packaged_plugin_script};
use kangentic_boards_shared::outside::HttpMethod;
use kangentic_shared_types::{AgentExecutionServer, PermissionMode, ResolvedExecutionTarget};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::bench::{Bench, variables};
use crate::fake_server::FakeServer;
use crate::load;

const SESSION: &str = "ses_f19901e1fffekSE4Do8fuQuTEb";

#[test]
fn reads_what_kilo_says() {
    for case in load("kilo-events") {
        let line: String = case.argument(0);
        let mut event = json!(parse_kilo_event(&line));
        // The original's event keeps this key, and nothing takes it from there: the app reads it from the line.
        let context = serde_json::from_str::<Value>(&line).ok();
        if let Some(context) = context.as_ref().and_then(|line| line.get("hookContext")) {
            event["hookContext"] = context.clone();
        }
        let sorted: Option<BTreeMap<String, Value>> = serde_json::from_value(event).unwrap();
        case.assert_returns(&sorted);
    }
    for case in load("kilo-session-ids-from-hooks") {
        let context: String = case.argument(0);
        let start = parse_kilo_session_start(&context);
        case.assert_returns(&(KiloAdapter::session_id_from_hook(&context), start));
    }
    for case in load("kilo-session-ids") {
        case.assert_returns(&is_kilo_session_id(&case.argument::<String>(0)));
    }
    for case in load("kilo-endings") {
        let output: String = case.argument(0);
        case.assert_returns(&(
            describe_kilo_startup_failure(&output),
            kilo_names_missing_conversation(&output, SESSION),
            kilo_names_missing_conversation(&output, "ses_short"),
        ));
    }
    for case in load("kilo-versions") {
        let version: Option<String> = case.argument(0);
        let version = version.as_deref();
        case.assert_returns(&(
            kilo_version_parts(version),
            kilo_supports_auto_approve(version),
        ));
    }
    for case in load("kilo-detected-versions") {
        case.assert_returns(&parse_kilo_version(&case.argument::<String>(0)));
    }
    for case in load("kilo-cleanup") {
        case.assert_returns(&clean_kilo_transcript(&case.argument::<String>(0)));
    }
}

#[test]
fn finds_kilos_files() {
    for (recording, platform) in [
        ("kilo-paths-linux", Platform::Linux),
        ("kilo-paths-win32", Platform::Windows),
    ] {
        for case in load(recording) {
            let data_home: String = case.argument(0);
            let mut environment = variables([("XDG_DATA_HOME", &data_home)]);
            environment.extend(
                case.argument::<Option<String>>(1)
                    .map(|own| ("KILO_DB".to_owned(), own)),
            );
            let paths = KiloPaths::new(&environment, platform, "/home/dev");
            case.assert_returns(&(paths.data_directory, paths.database, paths.logins));
        }
    }
    let paths = KiloPaths::new(&variables([]), Platform::Linux, "/home/dev");
    assert_eq!(paths.database, "/home/dev/.local/share/kilo/kilo.db");
}

fn starts_as_the_original_on(platform: Platform, recording: &str) {
    let bench = Bench::new(platform, variables([]));
    bench
        .disk
        .put("/app/plugins/opencode/kangentic-activity.mjs", "");
    let plugins = &bench.services.plugins;
    let script = packaged_plugin_script(&*bench.disk, platform, plugins, false).unwrap();
    let plugin = activity_plugin_url(&script, None, platform).unwrap();
    let place = KiloEnvironment {
        disk: &*bench.disk,
        platform,
        plugins,
    };
    for case in load(recording) {
        let options: SpawnCommandOptions = case.argument(0);
        let (version, failure): (Option<String>, Option<String>) =
            (case.argument(1), case.argument(2));
        let command =
            build_kilo_command(&options, version.as_deref(), failure.as_deref(), platform);
        let env = json!(build_kilo_env(&options, place))
            .to_string()
            .replace(&plugin, "PLUGIN");
        case.assert_returns(&json!({
            "command": match command {
                Ok(command) => json!(command),
                Err(error) => json!({ "error": error.to_string() }),
            },
            "env": serde_json::from_str::<Value>(&env).unwrap(),
        }));
    }
}

#[test]
fn starts_on_linux() {
    starts_as_the_original_on(Platform::Linux, "kilo-launch-linux");
}

#[test]
fn starts_on_windows() {
    starts_as_the_original_on(Platform::Windows, "kilo-launch-win32");
}

#[test]
fn starts_an_answer() {
    for case in load("kilo-answer-args") {
        let model: Option<String> = case.argument(0);
        case.assert_returns(&kilo_answer_args(model.as_deref()));
    }
    for case in load("kilo-answer-env") {
        let server: Value = case.argument(0);
        let text = |name: &str| server[name].as_str().unwrap().to_owned();
        let server = match server["kind"].as_str() {
            None => None,
            Some("http") => Some(KangenticMcpServer::Http {
                url: text("url"),
                token: text("token"),
            }),
            Some(_) => Some(KangenticMcpServer::Stdio {
                launch: McpServerLaunch {
                    command: text("command"),
                    args: serde_json::from_value(server["args"].clone()).unwrap(),
                },
                token_env: text("tokenEnv"),
                token: text("token"),
            }),
        };
        case.assert_returns(&kilo_answer_env(server.as_ref()));
    }
}

/// `Answer` of `fixtures/record/kilo.ts`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    Body(u16, String),
    None(String),
}

fn server(answers: Vec<Answer>) -> FakeServer {
    let server = FakeServer::default();
    for answer in answers {
        match answer {
            Answer::Body(status, body) => server.prints(status, &body),
            Answer::None(reason) if reason == "down" => server.is_down(),
            Answer::None(_) => server.answers_after(Duration::from_secs(11), 200, "{}"),
        };
    }
    server
}

fn asked(server: &FakeServer) -> Value {
    let requests = server.asked().into_iter().map(|request| {
        let method = match request.method {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Delete => "DELETE",
        };
        let headers = request.headers.into_iter();
        let headers: Map<_, _> = headers.map(|(name, value)| (name, value.into())).collect();
        json!({ "method": method, "url": request.url, "headers": headers, "body": request.body })
    });
    requests.collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Launch {
    permission_mode: PermissionMode,
    prompt: Option<String>,
}

#[tokio::test(start_paused = true)]
async fn asks_a_server_for_a_session() {
    for case in load("kilo-auth-headers") {
        let target: ResolvedExecutionTarget = case.argument(0);
        let headers: IndexMap<String, String> =
            kilo_auth_headers(&target.auth).into_iter().collect();
        case.assert_returns(&(headers, kilo_server_target(&target)));
    }
    for case in load("kilo-server-sessions") {
        let launch = case
            .argument::<Option<Launch>>(1)
            .map(|launch| FreshLaunch {
                permission_mode: launch.permission_mode,
                non_interactive: None,
                prompt: launch.prompt,
            });
        let server = server(case.argument(2));
        let made = create_kilo_server_session(&server, &case.argument(0), launch.as_ref()).await;
        let made = match made {
            Ok(id) => json!({ "sessionId": id, "failure": null }),
            Err(failure) => json!({ "sessionId": null, "failure": failure }),
        };
        case.assert_returns(&json!({ "made": made, "asked": asked(&server), "left": 0 }));
    }
    for case in load("kilo-server-abandons") {
        let server = server(case.argument(2));
        abandon_kilo_server_session(&server, &case.argument(0), &case.argument::<String>(1)).await;
        case.assert_returns(&asked(&server));
    }
}

#[tokio::test(start_paused = true)]
async fn tests_the_connection_to_a_server() {
    for case in load("kilo-server-probes") {
        let asked_server: AgentExecutionServer = serde_json::from_value(
            json!({ "url": case.argument::<Option<String>>(0), "auth": case.raw_argument(1) }),
        )
        .unwrap();
        let server = server(case.argument(2));
        let status = probe_kilo_server(&server, &asked_server).await;
        case.assert_returns(&json!({ "status": status, "asked": asked(&server) }));
    }
}
