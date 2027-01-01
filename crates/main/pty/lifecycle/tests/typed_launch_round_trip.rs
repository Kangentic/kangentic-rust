//! A typed launch through the real shells of this computer: what reaches the program is what the agent was
//! to be told, whatever the prompt holds.
//!
//! The program is `examples/write_arguments.rs`. No terminal takes part, so how a shell behaves while it
//! still starts is not covered here.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test stops where it goes wrong"
)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kangentic_agent_common::shared::paths::quote_multiline_arg;
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::spawn::typed_launch::{TypedLaunchInput, build_typed_launch};

/// What a shell or cmd would act on, and a command it must not run.
const AWKWARD: &str = r#"Fix %PATH% at 100% with %PROBE% and %NOTSET% a&b a|b a<b a>b a^b !bang! ; say "hi" C:\dir\%PROBE%\x it's $HOME & echo pwned> injected.txt & rem <task> </task> END"#;

fn long_prompt() -> String {
    format!("{AWKWARD} {}{AWKWARD}", "filler text ".repeat(760))
}

/// Says where two lists of arguments part, because a prompt is too long to print.
fn assert_arguments(actual: &[String], expected: &[&str], case: &str) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{case}: another number of arguments"
    );
    for (actual, expected) in actual.iter().zip(expected) {
        let same = actual
            .chars()
            .zip(expected.chars())
            .take_while(|(left, right)| left == right);
        let same = same.count();
        let after = |text: &str| text.chars().skip(same).take(40).collect::<String>();
        assert!(
            actual == expected,
            "{case}: {:?} should be {:?}",
            after(actual),
            after(expected)
        );
    }
}

fn receiver() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let folder = test.parent().unwrap().parent().unwrap().join("examples");
    let program = folder.join(format!("write_arguments{}", std::env::consts::EXE_SUFFIX));
    assert!(
        program.exists(),
        "`cargo test` with no `--test` builds {program:?}"
    );
    program
}

struct Rig {
    _root: tempfile::TempDir,
    folder: PathBuf,
    agent: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join(name);
        fs::create_dir_all(folder.join("session")).unwrap();
        let agent = folder.join(format!("agent{}", std::env::consts::EXE_SUFFIX));
        fs::copy(receiver(), &agent).unwrap();
        Self {
            _root: root,
            folder,
            agent,
        }
    }

    /// Runs the shell and returns what the program was given.
    fn arguments_from(&self, shell: &mut Command, typed_line: Option<&str>) -> Vec<String> {
        let file = self.folder.join("arguments.json");
        let mut running = shell
            .current_dir(&self.folder)
            .env("ARGUMENTS_FILE", &file)
            .env("PROBE", "EXPANDED")
            .env("MSYS2_ARG_CONV_EXCL", "*")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = running.stdin.take().unwrap();
        if let Some(line) = typed_line {
            writeln!(input, "{line}").unwrap();
        }
        drop(input);
        let output = running.wait_with_output().unwrap();
        assert!(
            !self.folder.join("injected.txt").exists(),
            "a command of the prompt ran"
        );
        let written = fs::read(&file).unwrap_or_else(|_| {
            let (out, err) = (&output.stdout, &output.stderr);
            panic!(
                "no program ran in {:?}: {} {}",
                self.folder,
                String::from_utf8_lossy(out),
                String::from_utf8_lossy(err)
            )
        });
        serde_json::from_slice(&written).unwrap()
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Git's own bash on Windows, never the one that starts WSL.
fn bash() -> Option<PathBuf> {
    let program = if cfg!(windows) {
        PathBuf::from(std::env::var_os("ProgramFiles")?).join(r"Git\bin\bash.exe")
    } else {
        PathBuf::from("/bin/bash")
    };
    program.exists().then_some(program)
}

// runs-here: bash only runs a program that writes its arguments to a file
#[test]
fn bash_reads_a_long_command_from_its_launcher() {
    let Some(bash) = bash() else {
        // Cargo hides what a passing test prints with `eprintln!`, so this writes past it.
        let _ = writeln!(std::io::stderr(), "SKIPPED: this computer has no bash");
        return;
    };
    let rig = Rig::new("two  spaces, it's $HOME");
    let prompt = format!("{}\nsecond line, café 日本語 \u{1F389}", long_prompt());
    let agent = text(&rig.agent).replace('\\', "/");
    let words = [agent.as_str(), "--flag", "", &prompt];
    let words = words.map(|word| quote_multiline_arg(word, Some("bash"), Platform::Linux));
    let session = text(&rig.folder).replace('\\', "/");
    let launch = build_typed_launch(&TypedLaunchInput {
        command: &words.join(" "),
        shell: "bash",
        session_directory: Some(&format!("{session}/session")),
        platform: Platform::Linux,
        batch_shim_launch: &|_| None,
        reassert_env: None,
        raw_command: false,
    });
    let launcher = launch.launcher.as_ref().unwrap();
    fs::write(&launcher.file_path, &launcher.contents).unwrap();
    let mut shell = Command::new(bash);
    let arguments = rig.arguments_from(
        shell.args(["--noprofile", "--norc", "-s"]),
        Some(&launch.typed_line),
    );
    assert_arguments(&arguments, &["--flag", "", &prompt], "bash");
}

#[cfg(windows)]
mod on_windows {
    use std::os::windows::process::CommandExt;

    use kangentic_agent_common::shared::paths::quote_arg;
    use kangentic_pty_lifecycle::spawn::typed_launch::{TypedLaunch, TypedLaunchRoute};

    use super::*;

    const SHIM: &str = "@echo off\r\n\"%~dp0agent.exe\" %*\r\n";
    /// A shim nobody can read past.
    const ODD_SHIM: &str =
        "@echo off\r\nif defined NEVER_SET set \"MODE=ci\"\r\n\"%~dp0agent.exe\" %*\r\n";
    /// cmd expands a whole line before it runs any of it, so the start reads the folder set above it.
    const VARIABLE_SHIM: &str = "@echo off\r\nset \"HERE=%~dp0\"\r\nset \"HERE=C:\\not-there\" & \"%here%agent.exe\" %*\r\n";
    /// What npm writes for a node script with no extension, short.
    const NO_EXTENSION_SHIM: &str = "@echo off\r\n\"%~dp0node.exe\"  \"%~dp0agent\" %*\r\n";

    impl Rig {
        fn launch(&self, command: &str, shell: &str, platform: Platform) -> TypedLaunch {
            let session = self.folder.join("session");
            let launch = build_typed_launch(&TypedLaunchInput {
                command,
                shell,
                session_directory: session.to_str(),
                platform,
                batch_shim_launch: &shim_launch,
                reassert_env: None,
                raw_command: false,
            });
            if let Some(launcher) = &launch.launcher {
                fs::write(&launcher.file_path, &launcher.contents).unwrap();
            }
            launch
        }
    }

    /// Reads the shims these tests write, and any other as the app does.
    fn shim_launch(
        shim: &str,
    ) -> Option<kangentic_agent_common::agent::cli::npm_shim_target::BatchShimLaunch> {
        use kangentic_agent_common::agent::cli::npm_shim_target::{
            NpmShims, batch_shim_environment_of,
        };
        let files = kangentic_agent_common::files::SystemFiles;
        NpmShims::new(&files, Platform::current())
            .direct_launch_of_batch_shim(shim, &batch_shim_environment_of(None))
    }

    fn run_cmd(rig: &Rig, launch: &TypedLaunch) -> Vec<String> {
        let mut cmd = Command::new("cmd.exe");
        rig.arguments_from(cmd.raw_arg(format!("/d /q /c {}", launch.typed_line)), None)
    }

    // runs-here: cmd only runs a program that writes its arguments to a file
    #[test]
    fn cmd_reads_a_long_command_from_its_launcher() {
        let prompt = format!("{} café 日本語 \u{1F389}", long_prompt());
        for name in ["plain", "two  spaces", "%PROBE%dir", "a^b & c", "café"] {
            let rig = Rig::new(name);
            let head = kangentic_shared_domain::utils::quote_cmd_executable(text(&rig.agent));
            let quoted = quote_arg(&prompt, Some("cmd.exe"), Platform::Windows);
            let launch = rig.launch(
                &format!("{head} --flag {quoted}"),
                "cmd.exe",
                Platform::Windows,
            );
            assert_eq!(launch.route, TypedLaunchRoute::Launcher);
            assert_arguments(
                &run_cmd(&rig, &launch),
                &["--flag", &prompt.replace('"', "'")],
                name,
            );
        }
    }

    // runs-here: cmd only runs a program that writes its arguments to a file
    #[test]
    fn cmd_gets_past_a_shim_with_a_long_command() {
        let prompt = long_prompt();
        for name in ["plain", "%PROBE%dir"] {
            let rig = Rig::new(name);
            let shim = rig.folder.join("agent.cmd");
            fs::write(&shim, SHIM).unwrap();
            let head = quote_arg(text(&shim), Some("cmd.exe"), Platform::Windows);
            let quoted = quote_arg(&prompt, Some("cmd.exe"), Platform::Windows);
            let launch = rig.launch(&format!("{head} {quoted}"), "cmd.exe", Platform::Windows);
            assert!(
                !launch
                    .launcher
                    .as_ref()
                    .unwrap()
                    .contents
                    .contains("agent.cmd")
            );
            assert_arguments(&run_cmd(&rig, &launch), &[&prompt.replace('"', "'")], name);
        }
    }

    /// The shells that take the typed line whole, with what starts each and whether a double quote survives.
    fn typing_shells() -> Vec<(String, Command, bool)> {
        let mut powershell = Command::new("powershell.exe");
        powershell.args(["-NoLogo", "-NoProfile", "-Command", "-"]);
        let mut shells = vec![("powershell.exe".to_owned(), powershell, false)];
        if let Some(program) = bash() {
            let mut shell = Command::new(&program);
            shell.args(["--noprofile", "--norc", "-s"]);
            shells.push((text(&program).to_owned(), shell, true));
        }
        shells
    }

    // runs-here: each shell only runs a program that writes its arguments to a file
    #[test]
    fn powershell_and_git_bash_get_past_a_shim() {
        for (prompt, name) in [(AWKWARD.to_owned(), "short"), (long_prompt(), "long")] {
            for (shell, mut command, keeps_quotes) in typing_shells() {
                let rig = Rig::new(name);
                let shim = rig.folder.join("agent.cmd");
                fs::write(&shim, SHIM).unwrap();
                let words = [text(&shim), &prompt];
                let words =
                    words.map(|word| quote_multiline_arg(word, Some(&shell), Platform::Windows));
                let launch = rig.launch(&words.join(" "), &shell, Platform::Windows);
                assert_eq!(launch.route, TypedLaunchRoute::ShimDirect);
                let arguments = rig.arguments_from(&mut command, Some(&launch.typed_line));
                let expected = if keeps_quotes {
                    prompt.clone()
                } else {
                    prompt.replace('"', "'")
                };
                assert_arguments(&arguments, &[&expected], &format!("{name} under {shell}"));
            }
        }
    }

    // runs-here: each shell only runs a program that writes its arguments to a file
    #[test]
    fn a_shim_reached_through_a_variable_starts_what_cmd_starts() {
        // The plain prompt goes through the shim, so a real cmd says which program that is.
        for (prompt, route) in [
            ("plain", TypedLaunchRoute::Typed),
            ("a<b&c|d^e", TypedLaunchRoute::ShimDirect),
        ] {
            for (shell, mut command, _) in typing_shells() {
                let rig = Rig::new("stayed variable");
                let shim = rig.folder.join("agent.cmd");
                fs::write(&shim, VARIABLE_SHIM).unwrap();
                let words = [text(&shim), prompt];
                let words =
                    words.map(|word| quote_multiline_arg(word, Some(&shell), Platform::Windows));
                let launch = rig.launch(&words.join(" "), &shell, Platform::Windows);
                assert_eq!(launch.route, route, "{prompt} under {shell}");
                let arguments = rig.arguments_from(&mut command, Some(&launch.typed_line));
                assert_arguments(&arguments, &[prompt], &format!("{prompt} under {shell}"));
            }
        }
    }

    // runs-here: each shell only runs a program that writes its arguments to a file
    #[test]
    fn a_node_script_with_no_extension_gets_what_cmd_would_act_on() {
        let prompt = "a<b&c|d^e";
        for (shell, mut command, _) in typing_shells() {
            let rig = Rig::new("no extension");
            let shim = rig.folder.join("tool.cmd");
            let script = rig.folder.join("agent");
            fs::write(&shim, NO_EXTENSION_SHIM).unwrap();
            fs::write(&script, "#!/usr/bin/env node\n").unwrap();
            // Stands in for node, and is told the script as node is.
            fs::copy(&rig.agent, rig.folder.join("node.exe")).unwrap();
            let words = [text(&shim), prompt];
            let words =
                words.map(|word| quote_multiline_arg(word, Some(&shell), Platform::Windows));
            let launch = rig.launch(&words.join(" "), &shell, Platform::Windows);
            assert_eq!(launch.route, TypedLaunchRoute::ShimDirect);
            let arguments = rig.arguments_from(&mut command, Some(&launch.typed_line));
            assert_arguments(&arguments, &[text(&script), prompt], &shell);
        }
    }

    // runs-here: each shell only runs a program that writes its arguments to a file
    #[test]
    fn a_shim_nobody_can_read_still_gets_what_cmd_leaves_alone() {
        let prompt = format!(
            "Fix the <task> & ship | it {}END",
            "filler text ".repeat(500)
        );
        for (shell, mut command, _) in typing_shells() {
            let rig = Rig::new("odd");
            let shim = rig.folder.join("agent.cmd");
            fs::write(&shim, ODD_SHIM).unwrap();
            let words = [text(&shim), &prompt];
            let words =
                words.map(|word| quote_multiline_arg(word, Some(&shell), Platform::Windows));
            let launch = rig.launch(&words.join(" "), &shell, Platform::Windows);
            assert!(launch.typed_line.contains("agent.cmd"));
            assert!(launch.refused_shim_path.is_none());
            let arguments = rig.arguments_from(&mut command, Some(&launch.typed_line));
            assert_arguments(&arguments, &[&prompt], &shell);
        }
    }
}
