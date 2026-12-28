//! `agent-tab-auth-warning.spec.ts`, `agent-tab-force-refresh.spec.ts`, `agent-tab-launch-options.spec.ts`,
//! `agent-tab-remote-execution.spec.ts`, `agent-tab-wsl-status.spec.ts`, and the Agent tab of
//! `settings-project-target.spec.ts`.

use serde_json::{Value, json};

use super::config_tabs::{agent, answer, value};
use super::driver::TabPage;
use super::{ALPHA, BETA, open_project, saved, saved_in_alpha, with};

const REFRESH: &str = "aria-label=Re-detect agent";
const URL: &str = "execution-server-url-opencode";
const TEST: &str = "execution-test-connection-opencode";

/// The first project of `open_project`, with these of its fields.
fn row(place: usize, more: Value) -> Value {
    with(open_project()["projects"][place].clone(), more)
}

/// The first project starts sessions with this agent.
fn starting(name: &str, agents: Value) -> Value {
    let projects = json!([row(0, json!({ "default_agent": name })), row(1, json!({}))]);
    with(
        open_project(),
        json!({ "projects": projects, "agents": agents }),
    )
}

fn open(name: &str, more: Value) -> TabPage {
    TabPage::open(
        "agent",
        starting(name, json!([agent(name, more)])),
        json!({}),
    )
}

fn opencode(answers: Value) -> TabPage {
    let remote = json!({
        "urlPlaceholder": "http://10.0.0.5:4096", "authKind": "basic", "workingDirectoryScope": "per-invocation",
        "remoteModeCaveat": "The server is the authority for providers, models, and MCP tools in remote mode.",
    });
    let agents = json!([agent("opencode", json!({ "remoteExecution": remote }))]);
    TabPage::open("agent", starting("opencode", agents), answers)
}

fn has_text(page: &TabPage, text: &str) -> bool {
    page.elements().iter().any(|element| element.text == text)
}

#[test]
fn an_agent_that_is_not_signed_in_shows_how_to_sign_in() {
    for (name, command) in [("kimi", "kimi login"), ("opencode", "opencode auth login")] {
        let page = open(name, json!({ "authenticated": false }));
        assert!(has_text(&page, "Not signed in"), "{name}");
        assert!(
            has_text(
                &page,
                &format!("Run {command} in your terminal to authenticate.")
            ),
            "{name}"
        );
        let copy = page.get(&format!("agent-tab-copy-login-{name}"));
        let label = format!("Copy \"{command}\" to clipboard");
        assert_eq!(
            (copy.text.as_str(), copy.attribute("aria-label")),
            ("Copy", Some(label.as_str()))
        );
    }
}

#[test]
fn a_copied_command_says_so() {
    let mut page = open("kimi", json!({ "authenticated": false }));
    page.click("agent-tab-copy-login-kimi");
    assert_eq!(page.get("agent-tab-copy-login-kimi").text, "Copied!");
}

#[test]
fn an_agent_that_is_signed_in_or_was_not_asked_shows_no_warning() {
    for more in [
        json!({ "authenticated": true }),
        json!({ "authenticated": null }),
        json!({}),
    ] {
        let page = open("kimi", more.clone());
        assert!(!has_text(&page, "Not signed in"), "{more}");
        assert!(page.find("agent-tab-copy-login-kimi").is_none(), "{more}");
    }
}

#[test]
fn only_the_button_looks_for_the_agents_anew() {
    let mut page = open("claude", json!({}));
    assert!(page.asked().is_empty());
    page.click(REFRESH);
    assert_eq!(page.asked(), [json!(["agents.list", [true]])]);
    assert!(page.get(REFRESH).is_disabled());
    page.click(REFRESH);
    assert!(page.asked().is_empty());
}

#[test]
fn the_button_can_be_used_again_after_the_answer() {
    let mut page = open("claude", json!({}));
    answer(
        &mut page,
        json!({ "agents.list": { "ok": [agent("claude", json!({ "version": "9.9.9" }))] } }),
    );
    page.click(REFRESH);
    assert!(!page.get(REFRESH).is_disabled());
    assert_eq!(page.get("agent-cli-status-claude").text, "v9.9.9");
}

/// A bug of the original, which leaves the button turning.
#[test]
fn the_button_stays_off_when_the_agents_cannot_be_listed() {
    let mut page = open("claude", json!({}));
    answer(&mut page, json!({ "agents.list": { "error": "no" } }));
    page.click(REFRESH);
    assert!(page.get(REFRESH).is_disabled());
}

#[test]
fn the_path_is_saved_for_the_project_with_each_letter() {
    let mut page = open("claude", json!({}));
    page.type_in("agent-cli-path-claude", "/opt/project/claude");
    let path = |path: Value| saved_in_alpha(json!({ "agent": { "cliPaths": { "claude": path } } }));
    assert_eq!(page.asked()[0], path(json!("/opt/project/claude")));
    assert_eq!(value(&page, "agent-cli-path-claude"), "/opt/project/claude");
    page.type_in("agent-cli-path-claude", "");
    assert_eq!(page.asked()[0], path(json!(null)));
}

#[test]
fn the_path_of_a_tool_on_a_host_cannot_be_typed() {
    let page = open(
        "claude",
        json!({ "hostId": "build-box", "path": "/usr/bin/claude" }),
    );
    let field = page.get("agent-cli-path-claude");
    assert!(field.is_disabled());
    assert_eq!(field.attribute("placeholder"), Some("/usr/bin/claude"));
}

fn with_options(stored: Value) -> TabPage {
    let options = json!([
        { "id": "disableApps", "label": "Disable ChatGPT Apps", "description": "Without apps.", "default": true },
        { "id": "quiet", "label": "Quiet", "description": "Says less.", "default": false },
    ]);
    let state = starting(
        "codex",
        json!([agent("codex", json!({ "launchOptions": options }))]),
    );
    let state = with(
        state,
        json!({ "global": { "agent": { "launchOptions": stored } } }),
    );
    TabPage::open("agent", state, json!({}))
}

const APPS: &str = "aria-label=Disable ChatGPT Apps";
const QUIET: &str = "aria-label=Quiet";

#[test]
fn a_startup_switch_shows_what_is_stored_or_else_its_default() {
    let page = with_options(json!({}));
    assert_eq!(
        (page.is_checked(APPS), page.is_checked(QUIET)),
        (true, false)
    );
    let page = with_options(json!({ "codex": { "disableApps": false } }));
    assert_eq!(
        (page.is_checked(APPS), page.is_checked(QUIET)),
        (false, false)
    );
    let page = open("claude", json!({}));
    assert!(page.find("setting-row-agent.launchOptions").is_none());
}

#[test]
fn a_startup_switch_leaves_the_others_as_they_are() {
    let mut page = with_options(json!({ "codex": { "quiet": true }, "other": { "x": true } }));
    page.click(APPS);
    let all = json!({ "codex": { "quiet": true, "disableApps": false }, "other": { "x": true } });
    assert_eq!(
        page.asked()[0],
        saved(json!({ "agent": { "launchOptions": all } }))
    );
}

#[test]
fn an_agent_starts_here_until_it_is_told_to_run_on_a_server() {
    let mut page = opencode(json!({}));
    assert!(page.is_checked("execution-mode-opencode-local"));
    assert!(page.find(URL).is_none());
    page.click("execution-mode-opencode-remote");
    let usage = |mode: &str| json!({ "agent": { "execution": { "opencode": { "mode": mode, "workingDirectory": null } } } });
    assert_eq!(page.asked()[0], saved_in_alpha(usage("remote")));
    assert_eq!(
        page.get(URL).attribute("placeholder"),
        Some("http://10.0.0.5:4096")
    );
    for part in ["server-username", "server-password", "working-directory"] {
        page.get(&format!("execution-{part}-opencode"));
    }
    assert_eq!(
        page.get("setting-row-agent.executionServerUrl").text,
        "Server URLTest connection"
    );
    assert!(
        page.get("setting-row-agent.executionServerAuth")
            .text
            .contains("Optional")
    );
    assert!(
        page.get("setting-row-agent.executionWorkingDirectory")
            .text
            .contains("Optional")
    );
    let caveat = "The server is the authority for providers, models, and MCP tools in remote mode.";
    assert!(has_text(&page, caveat));
    page.click("execution-mode-opencode-local");
    assert_eq!(page.asked()[0], saved_in_alpha(usage("local")));
    assert!(page.find(URL).is_none());
    assert!(!has_text(&page, caveat));
}

#[test]
fn an_agent_that_only_runs_here_has_no_choice() {
    let page = open("claude", json!({}));
    assert!(page.find("execution-mode-claude").is_none());
}

#[test]
fn the_server_is_saved_for_every_project_and_its_folder_for_this_one() {
    let mut page = opencode(json!({}));
    page.click("execution-mode-opencode-remote");
    page.asked();
    let server =
        |server: Value| saved(json!({ "agent": { "executionServers": { "opencode": server } } }));
    let url = "http://10.0.0.5:4096";
    page.type_in(URL, url);
    assert_eq!(
        page.asked()[0],
        server(json!({ "url": url, "auth": { "kind": "none" } }))
    );
    page.type_in("execution-server-password-opencode", "secret");
    let auth =
        |username: &str| json!({ "kind": "basic", "username": username, "password": "secret" });
    assert_eq!(
        page.asked()[0],
        server(json!({ "url": url, "auth": auth("") }))
    );
    page.type_in("execution-server-username-opencode", "dev");
    assert_eq!(
        page.asked()[0],
        server(json!({ "url": url, "auth": auth("dev") }))
    );
    page.type_in(URL, "");
    assert_eq!(
        page.asked()[0],
        server(json!({ "url": null, "auth": auth("dev") }))
    );
    page.type_in("execution-working-directory-opencode", "/home/dev/one");
    let usage = json!({ "mode": "remote", "workingDirectory": "/home/dev/one" });
    assert_eq!(
        page.asked()[0],
        saved_in_alpha(json!({ "agent": { "execution": { "opencode": usage } } }))
    );
}

#[test]
fn a_test_of_the_server_says_how_it_went() {
    let mut page = opencode(json!({}));
    page.click("execution-mode-opencode-remote");
    assert!(page.get(TEST).is_disabled());
    page.type_in(URL, "http://10.0.0.5:4096");
    page.asked();
    page.click(TEST);
    assert_eq!(
        page.asked(),
        [json!(["agents.probeExecutionServer", ["opencode"]])]
    );
    assert!(page.get(TEST).is_disabled());

    let mut page = opencode(json!({}));
    page.click("execution-mode-opencode-remote");
    page.type_in(URL, "http://10.0.0.5:4096");
    let says = |status: Value| json!({ "agents.probeExecutionServer": { "ok": status } });
    let label = |page: &TabPage| page.get("setting-row-agent.executionServerUrl").text;
    answer(
        &mut page,
        says(json!({ "reachable": true, "version": "1.14.25" })),
    );
    page.click(TEST);
    assert_eq!(label(&page), "Server URLv1.14.25Test connection");
    answer(
        &mut page,
        says(json!({ "reachable": true, "version": null })),
    );
    page.click(TEST);
    assert_eq!(label(&page), "Server URLReachableTest connection");
    answer(
        &mut page,
        says(json!({ "reachable": false, "reason": "ECONNREFUSED" })),
    );
    page.click(TEST);
    assert_eq!(label(&page), "Server URLUnreachableTest connection");
    // The last answer stays when the test itself fails, and the button can be used again.
    answer(
        &mut page,
        json!({ "agents.probeExecutionServer": { "error": "no" } }),
    );
    page.click(TEST);
    assert_eq!(label(&page), "Server URLUnreachableTest connection");
    assert!(!page.get(TEST).is_disabled());
}

#[test]
fn a_tool_in_wsl_shows_where_it_was_found_or_why_not() {
    let wsl = json!({ "kind": "wsl", "distro": "Ubuntu" });
    let page = open(
        "claude",
        json!({ "cliTarget": wsl, "version": "2.1.311", "supportsWslCli": true }),
    );
    assert_eq!(
        page.get("agent-cli-status-claude").text,
        "WSL: Ubuntuv2.1.311"
    );
    assert!(page.find("agent-cli-detail-claude").is_none());

    let error = "/usr/bin/env: 'node': No such file or directory";
    let failed =
        json!({ "found": false, "version": null, "cliTarget": wsl, "detectionError": error });
    let page = open("claude", failed.clone());
    assert_eq!(
        page.get("agent-cli-status-claude").text,
        "WSL: UbuntuNot found"
    );
    assert_eq!(page.get("agent-cli-detail-claude").text, error);

    let page = open(
        "claude",
        with(
            failed.clone(),
            json!({ "detectionError": "the file does not exist on disk" }),
        ),
    );
    assert_eq!(
        page.get("agent-cli-detail-claude").text,
        "The file does not exist on disk"
    );

    let page = open("claude", with(failed, json!({ "unsupportedTarget": true })));
    assert_eq!(page.get("agent-cli-status-claude").text, "No WSL support");
    assert!(page.find("agent-cli-detail-claude").is_none());
}

fn capable(name: &str, more: Value) -> Value {
    let capabilities = json!({ "supportsModelOverride": true, "models": ["opus", "sonnet", "haiku"], "effortLevels": ["low", "high"] });
    agent(name, with(json!({ "capabilities": capabilities }), more))
}

/// Two projects with starts of their own. The board shows the first and the settings the second.
fn two_projects() -> Value {
    let projects = json!([
        row(
            0,
            json!({ "default_model": "opus", "default_effort": "high" })
        ),
        row(
            1,
            json!({ "default_model": "sonnet", "default_effort": "low" })
        ),
    ]);
    let agents = json!([
        capable("claude", json!({})),
        capable("kimi", json!({ "defaultPermission": "default" }))
    ]);
    with(
        open_project(),
        json!({ "projects": projects, "agents": agents, "settingsPath": BETA }),
    )
}

fn writes_projects() -> Value {
    let written = row(1, json!({ "default_agent": "kimi" }));
    json!({
        "projects.setDefaultAgent": { "ok": written }, "projects.setDefaultModel": { "ok": written },
        "projects.setDefaultEffort": { "ok": written },
    })
}

#[test]
fn the_starts_are_those_of_the_project_whose_settings_show() {
    let mut page = TabPage::open("agent", two_projects(), json!({}));
    assert_eq!(value(&page, "project-default-effort"), "low");
    // It asks for the agents as that project has them.
    assert_eq!(page.asked(), [json!(["agents.list", [false, BETA]])]);
    page.click("project-default-effort-toggle");
    page.click("project-default-effort-option-high");
    assert_eq!(
        page.asked(),
        [json!(["projects.setDefaultEffort", ["two", "high"]])]
    );
}

#[test]
fn the_agents_of_the_other_project_take_the_place_of_the_list() {
    let listed = json!([capable("claude", json!({ "version": "7.7.7" }))]);
    let answers = json!({ "agents.list": { "ok": listed } });
    let page = TabPage::open("agent", two_projects(), answers);
    assert_eq!(page.get("agent-cli-status-claude").text, "v7.7.7");
    let page = TabPage::open(
        "agent",
        two_projects(),
        json!({ "agents.list": { "error": "no" } }),
    );
    assert_eq!(page.get("agent-cli-status-claude").text, "v1.0.0");
}

#[test]
fn another_agent_takes_its_own_permissions_and_no_model() {
    let mut page = TabPage::open("agent", two_projects(), writes_projects());
    page.asked();
    page.click("project-default-agent-toggle");
    page.click("project-default-agent-option-kimi");
    let asked = page.asked();
    let written = json!(["config.setProjectOverridesByPath", [BETA, { "agent": { "permissionMode": "default" } }]]);
    assert_eq!(
        asked[0],
        json!(["projects.setDefaultAgent", ["two", "kimi"]])
    );
    assert!(asked.contains(&written), "{asked:?}");
    assert!(
        asked.contains(&json!(["projects.setDefaultModel", ["two", null]])),
        "{asked:?}"
    );
    assert!(
        asked.contains(&json!(["projects.setDefaultEffort", ["two", null]])),
        "{asked:?}"
    );
}

#[test]
fn an_agent_with_the_same_permissions_writes_none() {
    let state = with(
        two_projects(),
        json!({ "overrides": { "agent": { "permissionMode": "default" } } }),
    );
    let mut page = TabPage::open("agent", state, writes_projects());
    page.click("project-default-agent-toggle");
    page.click("project-default-agent-option-kimi");
    let asked = page.asked();
    assert!(
        !asked
            .iter()
            .any(|asked| asked[0] == "config.setProjectOverridesByPath"),
        "{asked:?}"
    );
    assert!(
        asked.contains(&json!(["projects.setDefaultAgent", ["two", "kimi"]])),
        "{asked:?}"
    );
}

/// The answer comes when the settings show another project, or no longer show at all.
#[test]
fn a_change_of_the_agent_stays_with_its_project() {
    for closes in [false, true] {
        let mut page = TabPage::open("agent", two_projects(), json!({}));
        page.click("project-default-agent-toggle");
        page.click("project-default-agent-option-kimi");
        page.asked();
        page.inside(|tabs| tabs.app.configs.open_project_settings(ALPHA, "Alpha", None));
        if closes {
            page.close();
        }
        answer(&mut page, writes_projects());
        let written = writes_projects()["projects.setDefaultAgent"]["ok"].clone();
        page.inside(|tabs| tabs.main.release("projects.setDefaultAgent", written));
        let asked = page.asked();
        let written = asked
            .iter()
            .find(|asked| asked[0] == "config.setProjectOverridesByPath");
        let written = written.unwrap_or_else(|| panic!("closes {closes}: {asked:?}"));
        assert_eq!(
            written[1],
            json!([BETA, { "agent": { "permissionMode": "default" } }]),
            "closes {closes}"
        );
    }
}

#[test]
fn the_permissions_of_the_new_agent_are_not_saved_after_the_panel_closed() {
    for (refusal, body) in [
        (json!({ "error": "The disk is full" }), "The disk is full."),
        (
            json!({ "ok": { "persisted": false } }),
            "Kangentic could not write its settings file.",
        ),
    ] {
        let mut page = TabPage::open("agent", two_projects(), json!({}));
        page.click("project-default-agent-toggle");
        page.click("project-default-agent-option-kimi");
        page.close();
        answer(
            &mut page,
            json!({ "config.setProjectOverridesByPath": refusal }),
        );
        let written = writes_projects()["projects.setDefaultAgent"]["ok"].clone();
        page.inside(|tabs| tabs.main.release("projects.setDefaultAgent", written));
        assert_eq!(page.toasts(), [json!(["error", "Setting not saved", body])]);
    }
}

/// The original asks when it has a new object with the paths, whatever that holds.
#[test]
fn the_agents_of_the_other_project_are_asked_for_again() {
    let asks = |page: &TabPage| {
        let asked = page.asked().into_iter();
        asked
            .filter(|asked| *asked == json!(["agents.list", [false, BETA]]))
            .count()
    };
    let own_paths = json!({ "agent": { "cliPaths": { "claude": "C:\\claude.exe" } } });
    for (overrides, again) in [(json!(null), 0), (own_paths, 1)] {
        let planner = json!({ "permissions": [{ "mode": "plan", "label": "Plan" }] });
        let state = json!({ "overrides": overrides, "agents": [capable("claude", planner)] });
        let state = with(two_projects(), state);
        let mut page = TabPage::open("agent", state, json!({}));
        assert_eq!(asks(&page), 1);
        page.click("agent-permission-mode-toggle");
        page.click("agent-permission-mode-option-plan");
        assert_eq!(asks(&page), again);
        let patch = serde_json::from_value(json!({ "autoUpdate": false })).expect("a change");
        page.inside(|tabs| drop(tabs.app.configs.update_config(patch)));
        assert_eq!(asks(&page), 1);
    }
}

#[test]
fn a_target_that_is_no_project_has_no_starts_to_change() {
    let state = with(
        two_projects(),
        json!({ "settingsPath": "C:\\Users\\dev\\gone" }),
    );
    let page = TabPage::open("agent", state, json!({}));
    assert!(page.get("project-default-agent").is_disabled());
    assert_eq!(value(&page, "project-default-model"), "");
    assert_eq!(value(&page, "project-default-effort"), "");
}

#[test]
fn a_copied_command_still_says_so_when_its_agent_comes_back() {
    const COPY: &str = "agent-tab-copy-login-kimi";
    let kimi = json!([agent("kimi", json!({ "authenticated": false }))]);
    let mut page = TabPage::open("agent", starting("kimi", kimi.clone()), json!({}));
    page.click(COPY);
    page.inside(|tabs| tabs.fill(&json!({ "agents": [] })));
    assert!(page.find(COPY).is_none());
    page.inside(|tabs| tabs.fill(&json!({ "agents": kimi })));
    assert_eq!(page.get(COPY).text, "Copied!");
}

#[test]
fn a_sign_in_with_a_part_missing_shows_the_other() {
    for (auth, username, password) in [
        (
            json!({ "kind": "basic", "username": "dev" }),
            Some("dev"),
            None,
        ),
        (
            json!({ "kind": "basic", "password": "secret" }),
            None,
            Some("secret"),
        ),
    ] {
        let mut page = opencode(json!({}));
        page.click("execution-mode-opencode-remote");
        let servers =
            |auth: Value| json!({ "opencode": { "url": "http://10.0.0.5:4096", "auth": auth } });
        let stored = servers(auth.clone());
        let global = json!({ "agent": { "executionServers": stored } });
        page.inside(|tabs| tabs.fill(&json!({ "global": global })));
        let shown = |name: &str| {
            let field = page.get(&format!("execution-server-{name}-opencode"));
            field.attribute("value").map(str::to_owned)
        };
        assert_eq!(shown("username").as_deref(), username);
        assert_eq!(shown("password").as_deref(), password);
        page.asked();
        let there = if username.is_some() {
            "username"
        } else {
            "password"
        };
        page.type_in(&format!("execution-server-{there}-opencode"), "new");
        let mut kept = auth;
        kept[there] = json!("new");
        assert_eq!(
            page.asked()[0],
            saved(json!({ "agent": { "executionServers": servers(kept) } }))
        );
    }
}

#[test]
fn a_change_of_where_an_agent_runs_keeps_its_folder() {
    let mut page = opencode(json!({}));
    page.click("execution-mode-opencode-remote");
    page.type_in("execution-working-directory-opencode", "/home/dev/one");
    page.asked();
    page.click("execution-mode-opencode-local");
    let usage = json!({ "mode": "local", "workingDirectory": "/home/dev/one" });
    assert_eq!(
        page.asked()[0],
        saved_in_alpha(json!({ "agent": { "execution": { "opencode": usage } } }))
    );
}
