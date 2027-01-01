use super::*;
use crate::files::MemoryFiles;
use kangentic_port_fixtures::{Case, load};
use serde_json::json;

fn cases(name: &str) -> impl Iterator<Item = Case> {
    load(env!("CARGO_MANIFEST_DIR"), name).into_iter()
}

pub(crate) fn platform_named(name: &str) -> Platform {
    let named = Platform::ALL
        .iter()
        .find(|platform| platform.as_str() == name);
    *named.unwrap()
}

pub(crate) fn hook_on(platform: Platform) -> AgentHook {
    AgentHook::new(r"C:\app\agent-hook.exe", platform)
}

/// The port's command as the original writes it. Only the program differs, on purpose: the recordings call
/// `C:/app/<script>.js` with node.
pub(crate) fn as_original(
    hook: &AgentHook,
    shell: HookShell,
    script: HookScript,
    command: Result<String, HookCommandError>,
) -> Result<String, HookCommandError> {
    let ours = hook.command(shell, script, &[])?;
    let original = hook.quote_path(&format!("C:/app/{script}.js"), shell)?;
    command.map(|command| format!("node {original}{}", command.strip_prefix(&ours).unwrap()))
}

#[test]
fn reads_an_event_line_as_the_original() {
    for case in cases("bridge-event-line") {
        case.assert_returns(&parse_bridge_event_line(&case.argument::<String>(0)));
    }
    // The original hands this one on. The bridge never leaves `ts` out.
    assert_eq!(parse_bridge_event_line(r#"{"type":"idle"}"#), None);
}

#[test]
fn quotes_a_path_as_the_original() {
    for case in cases("hook-path") {
        let platform = platform_named(&case.argument::<String>(2));
        let quoted = quote_bridge_path(&case.argument::<String>(0), case.argument(1), platform);
        case.assert_result(&quoted);
    }
}

#[test]
fn encodes_a_spec_as_the_original() {
    for case in cases("hook-spec") {
        case.assert_returns(&encode_hook_spec(&case.argument::<Value>(0)));
    }
}

#[test]
fn writes_an_event_command_as_the_original_but_for_the_program() {
    for (name, platform) in [
        ("hook-command-win32", Platform::Windows),
        ("hook-command-linux", Platform::Linux),
    ] {
        let hook = hook_on(platform);
        for case in cases(name) {
            let shell = case.argument(0);
            let directives: Vec<String> = (4..)
                .map_while(|index| case.raw_argument(index)?.as_str().map(str::to_owned))
                .collect();
            let command = hook.event_command(
                shell,
                &case.argument::<String>(2),
                &case.argument::<String>(3),
                &directives,
            );
            case.assert_result(&as_original(&hook, shell, HookScript::Event, command));
        }
    }
}

#[test]
fn spells_the_program_for_each_shell() {
    let spelled = |program: &str, shell: HookShell, platform: Platform| {
        let hook = AgentHook::new(program, platform);
        let command = hook.command(shell, HookScript::Status, &["x".to_owned()]);
        command.map_err(|error| error.to_string())
    };
    let windows = |program: &str, shell: HookShell| spelled(program, shell, Platform::Windows);
    let ok = |command: &str| Ok(format!("{command} status-bridge x"));
    let installed = r"C:\Program Files\App\agent-hook.exe";
    assert_eq!(
        windows(installed, HookShell::ShOrPowerShell),
        ok(r#"C:"/Program Files/App/agent-hook.exe""#)
    );
    assert_eq!(
        windows(installed, HookShell::Cmd),
        ok(r#""C:/Program Files/App/agent-hook.exe""#)
    );
    assert_eq!(
        windows(installed, HookShell::BareTokens),
        Err(
            "A bare-tokens bridge command cannot carry this path: C:/Program Files/App/agent-hook.exe"
                .to_owned()
        )
    );
    assert_eq!(
        windows("C:/$x/agent-hook.exe", HookShell::ShOrPowerShell),
        ok(r#"C:"/"'$'"x/agent-hook.exe""#)
    );
    assert_eq!(
        windows("C:/a/agent-hook.exe", HookShell::BareTokens),
        ok("C:/a/agent-hook.exe")
    );
    // A folder in another alphabet, quoted as hook-path.json has such a path.
    let accented = r"C:\Zoé\agent-hook.exe";
    assert_eq!(
        windows(accented, HookShell::ShOrPowerShell),
        ok(r#"C:"/Zoé/agent-hook.exe""#)
    );
    assert_eq!(
        windows(accented, HookShell::Cmd),
        ok(r#""C:/Zoé/agent-hook.exe""#)
    );
    assert_eq!(
        windows(accented, HookShell::BareTokens),
        Err(
            "A bare-tokens bridge command cannot carry this path: C:/Zoé/agent-hook.exe".to_owned()
        )
    );
    let copy = ".kangentic/agent-hook.exe";
    assert_eq!(
        windows(copy, HookShell::BareTokens),
        ok(r".kangentic\agent-hook.exe")
    );
    assert_eq!(windows(copy, HookShell::ShOrPowerShell), ok(copy));
    assert_eq!(
        windows("a b/agent-hook.exe", HookShell::ShOrPowerShell),
        Err(
            "Cannot quote a Windows bridge path with no drive for PowerShell: a b/agent-hook.exe"
                .to_owned()
        )
    );
    for shell in HookShell::ALL {
        assert_eq!(
            spelled("/opt/My App/agent-hook", *shell, Platform::Linux),
            ok(r#""/opt/My App/agent-hook""#)
        );
    }
}

/// Every command here runs this test program, asked for tests whose name holds a word no test has.
#[test]
// runs-here: each shell starts only a copy of this test program, which finds no test to run and ends
fn starts_in_the_real_shells() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().join("a $client b");
    std::fs::create_dir(&folder).unwrap();
    let program = folder.join("agent-hook.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let hook = AgentHook::new(program.to_str().unwrap(), Platform::current());
    let line = |shell| {
        hook.event_command(shell, "C:/no $such/test", "no-such-test", &[])
            .unwrap()
    };
    let mut started = 0;
    let mut check = |shell: &mut std::process::Command| {
        // A shell this computer does not have is not a failure.
        let Ok(output) = shell.output() else { return };
        let printed = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            printed.contains("running 0 tests"),
            "{shell:?}: {printed}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        started += 1;
    };
    let quoted = line(HookShell::ShOrPowerShell);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        for powershell in ["powershell.exe", "pwsh.exe"] {
            let mut shell = std::process::Command::new(powershell);
            check(shell.args(["-NoProfile", "-NonInteractive", "-Command", &quoted]));
        }
        let git_bash = std::env::var("ProgramFiles").unwrap_or_default() + r"\Git\bin\bash.exe";
        check(std::process::Command::new(git_bash).args(["-c", &quoted]));
        let verbatim = format!("/d /s /c \"{}\"", line(HookShell::Cmd));
        check(std::process::Command::new("cmd.exe").raw_arg(verbatim));
    }
    #[cfg(not(windows))]
    check(std::process::Command::new("sh").args(["-c", &quoted]));
    assert!(started > 0);
}

#[test]
fn recognizes_a_hook_of_0_74_0_as_the_original() {
    for case in cases("hook-recognition") {
        let is_ours =
            hook_on(Platform::Windows).is_kangentic_hook_command(&case.argument::<String>(0));
        case.assert_returns(&is_ours);
    }
}

/// From 0.77.0 on it can lie in the home folder on Linux, and its hooks lead through a link there.
#[test]
fn knows_the_hooks_of_a_desktop_app_in_the_home_folder() {
    let hook = AgentHook::new("/usr/lib/Kangentic/agent-hook", Platform::Linux);
    let scripts = "/home/dev/.local/share/kangentic/versions/current/resources/app.asar.unpacked";
    for script in ["event-bridge.js", "plan-approval-bridge.js"] {
        let command = format!("node \"{scripts}/{script}\" \"/work/events.jsonl\" idle");
        assert!(hook.is_kangentic_hook_command(&command), "{command}");
    }
    let of_user = "node \"/home/dev/hooks/guard.js\"";
    assert!(!hook.is_kangentic_hook_command(of_user));
}

#[test]
fn recognizes_the_hooks_it_writes_itself() {
    let hook = AgentHook::new(
        "/Applications/Other.app/Contents/MacOS/agent-hook",
        Platform::MacOs,
    );
    let elsewhere = AgentHook::new(
        "/Applications/Moved.app/Contents/MacOS/agent-hook",
        Platform::MacOs,
    );
    let shell = HookShell::ShOrPowerShell;
    let events = hook
        .event_command(shell, EVENTS_PATH_FROM_ENVIRONMENT, "idle", &[])
        .unwrap();
    let spec = encode_hook_spec(&json!({ "reply": DESIGN_EDIT_SAVE_TOOL }));
    let edit = hook
        .command(shell, HookScript::DesignEdit, &[spec])
        .unwrap();
    for command in [&events, &edit] {
        assert!(hook.is_kangentic_hook_command(command));
        assert!(elsewhere.is_kangentic_hook_command(command));
    }
    // Only its own path marks this one.
    let approval = hook
        .command(shell, HookScript::PlanApproval, &["x".to_owned()])
        .unwrap();
    assert!(hook.is_kangentic_hook_command(&approval));
    assert!(!elsewhere.is_kangentic_hook_command(&approval));
    let windows = hook_on(Platform::Windows);
    for shell in HookShell::ALL {
        let approval = windows
            .command(*shell, HookScript::PlanApproval, &[])
            .unwrap();
        assert!(windows.is_kangentic_hook_command(&approval), "{approval}");
    }

    let kept = hook.filter_kangentic_hooks(
        vec![
            vec!["node guard.js".to_owned()],
            vec!["x".to_owned(), events],
            vec![],
        ],
        Clone::clone,
    );
    assert_eq!(kept, [vec!["node guard.js".to_owned()], vec![]]);
}

#[test]
fn updates_a_settings_file_as_the_original() {
    const SETTINGS: &str = "/p/.agent/settings.json";
    for case in cases("settings-update") {
        let transform: String = case.argument(0);
        let text: Option<String> = case.argument(1);
        // JavaScript takes a text and a list apart as an object, which no caller does.
        if transform == "without-hooks" && text.is_some_and(|text| text.starts_with(['[', '"'])) {
            continue;
        }
        let files = MemoryFiles::new(case.files());
        match case.argument::<Option<String>>(2).as_deref() {
            Some("write") => files.refuse_next_write(SETTINGS),
            Some("copy") => files.refuse_next_write(&format!("{SETTINGS}.kangentic-bak")),
            _ => {}
        }
        let change = |parsed: Value| match transform.as_str() {
            "keep" => Some(parsed),
            "emptied" => Some(json!({})),
            "no-items" => Some(json!([])),
            "without-hooks" => {
                let mut members = parsed.as_object().unwrap().clone();
                members.shift_remove("hooks");
                Some(Value::Object(members))
            }
            _ => None,
        };
        safely_update_settings_file(&files, Platform::Linux, SETTINGS, change, "test");
        case.assert_files(&files.left());
    }
}

#[test]
fn holds_the_texts_of_the_original() {
    use super::super::{
        background_shell_hint_hook as hint, browser_policy_hook as policy, mcp_relay_env as relay,
        wsl_hook_transport as wsl,
    };
    let texts = json!({
        "replacementTool": BROWSER_POLICY_REPLACEMENT_TOOL,
        "saveTool": DESIGN_EDIT_SAVE_TOOL,
        "eventsVariable": EVENTS_PATH_ENVIRONMENT_VARIABLE,
        "eventsFromEnvironment": EVENTS_PATH_FROM_ENVIRONMENT,
        "urlVariable": relay::KANGENTIC_MCP_URL_ENV,
        "tokenVariable": relay::KANGENTIC_MCP_TOKEN_ENV,
        "hintShellId": hint::BACKGROUND_SHELL_HINT_SHELL_ID,
        "hintText": hint::BACKGROUND_SHELL_HINT_TEXT,
        "toolPlaceholder": policy::BROWSER_POLICY_TOOL_PLACEHOLDER,
        "denyText": policy::BROWSER_POLICY_DENY_TEXT,
        "prompt": policy::BROWSER_POLICY_PROMPT,
        "serverTokens": policy::BROWSER_SERVER_NAME_TOKENS,
        "enabledPath": policy::BROWSER_AUTOMATION_ENABLED_PATH,
        "enabledDefault": policy::BROWSER_AUTOMATION_ENABLED_DEFAULT,
        "hookFolder": wsl::WSL_HOOK_DIRECTORY_NAME,
        "hookFolderVariable": wsl::WSL_HOOK_DIRECTORY_ENV,
        "recordVersion": wsl::WSL_HOOK_RECORD_VERSION,
        "requestHead": wsl::WSL_MCP_REQUEST_HEAD,
        "wslTokenVariable": wsl::WSL_MCP_TOKEN_ENV,
        "refused": wsl::WSL_REPLY_REFUSED_MESSAGE,
        "takeWaitSeconds": wsl::WSL_MCP_TAKE_WAIT_SECONDS,
        "answerWaitSeconds": wsl::WSL_MCP_ANSWER_WAIT_SECONDS,
        "requestMaxBytes": wsl::WSL_MCP_REQUEST_MAX_BYTES,
        "notTaken": wsl::WSL_MCP_NOT_TAKEN_MESSAGE,
        "noAnswer": wsl::WSL_MCP_NO_ANSWER_MESSAGE,
    });
    for case in cases("hook-texts") {
        case.assert_returns(&texts);
    }
}
