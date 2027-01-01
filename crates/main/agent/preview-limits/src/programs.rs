//! What a preview starts, when its launcher has put it in a job.
//!
//! - **Programs** ([`PreviewPrograms`]): Git as `OnlyGit` lets it, the question which scripts PowerShell runs, and the
//!   agent. That is the mock agent, or with `--real-agents` the real one for a question that no model answers. So no title and
//!   no summary is ever asked of a real one. Everything else counts as a program that could not start: `gh`, a user's script
//!   and WSL, whose programs would run outside the job.
//! - **Terminals** ([`PreviewTerminals`]): a shell, with no agent among its arguments.
//! - **Sessions** ([`PreviewGate`]): the command that starts an agent in such a shell, checked before the terminal opens.
//!
//! A person can still type any command in a terminal. It runs in the job like the rest.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kangentic_agent_claude::claude::launch::cheap_start::{
    is_cheap_line, is_named_in, is_probe, is_program,
};
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_pty_host::core::terminal::{
    StartFailure, StartedTerminal, TerminalStart, TerminalStarter,
};
use kangentic_pty_host::protocol::RawArguments;
use kangentic_pty_lifecycle::spawn::start_gate::{AskedStart, StartGate};
use kangentic_pty_lifecycle::spawn::typed_launch::split_head;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_domain::utils::quote_cmd_executable;

use super::agents::PreviewAgents;
use kangentic_git_worktrees::git::only_git::{OnlyGit, never_started, not_permitted};

/// So many real agents run at once.
const REAL_AT_ONCE: usize = 2;
/// A start that was let through has its terminal by then, or never gets one.
const HAS_STARTED: Duration = Duration::from_secs(30);

const SHELLS: [&str; 9] = [
    "powershell",
    "pwsh",
    "cmd",
    "bash",
    "sh",
    "zsh",
    "fish",
    "nu",
    "dash",
];
const POWERSHELLS: [&str; 2] = ["powershell", "pwsh"];
/// `probe_execution_policy` of `agent-launch`.
const POLICY_QUESTION: [&str; 4] = [
    "-NoProfile",
    "-NonInteractive",
    "-Command",
    "Get-ExecutionPolicy",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Refused {
    #[error("only the mock agent starts here. The real one needs `preview --real-agents`")]
    OnlyTheMock,
    #[error(
        "a real agent starts only on the cheapest model at the lowest effort, and in the mode Accept Edits or Don't Ask, because others ask a larger model"
    )]
    NotCheap,
    #[error("two real agents run already, and more do not start here")]
    TooMany,
    #[error("a terminal that belongs to no agent may not start one by itself")]
    AgentInATerminal,
    #[error("it opens shells and nothing else")]
    NoShell,
    #[error("a program in WSL or on another computer would not end with it")]
    Elsewhere,
}

/// The name of a program, without its folder and `.exe`.
fn file_name(program: &str) -> String {
    let name = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    name.strip_suffix(".exe")
        .map_or(name.clone(), str::to_owned)
}

/// Whether this `bash` opens WSL. Windows has one in its own folder, and looks there first for one without a folder.
fn is_bash_of_wsl(shell: &str) -> bool {
    if file_name(shell) != "bash" {
        return false;
    }
    let mut parts = shell.rsplit(['/', '\\']).skip(1);
    parts.next().map_or(cfg!(windows), |folder| {
        ["System32", "Sysnative", "WindowsApps"]
            .iter()
            .any(|of_windows| of_windows.eq_ignore_ascii_case(folder))
    })
}

/// A path as every shell's spelling of it: `/c/a/b`, `C:/a/b` and `c:\a\b` are the same.
fn spelled_plainly(path: &str) -> String {
    let path = path.replace('\\', "/").to_lowercase();
    match path.as_bytes() {
        [b'/', drive, b'/', ..] if drive.is_ascii_alphabetic() => {
            format!("{}:{}", char::from(*drive), &path[2..])
        }
        _ => path,
    }
}

/// Whether cmd reads this as arguments and as nothing else. A caret counts only before a percent, which is how the app writes
/// one. Before a quote it would hide where the quoted text ends.
fn is_only_arguments(text: &str) -> bool {
    let mut is_quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\r' | '\n' => return false,
            '"' => is_quoted = !is_quoted,
            '&' | '|' | '<' | '>' if !is_quoted => return false,
            '^' if !is_quoted && letters.peek() != Some(&'%') => return false,
            _ => {}
        }
    }
    !is_quoted
}

/// See the module.
pub struct PreviewPrograms {
    pub git: OnlyGit,
    pub agents: PreviewAgents,
    /// The program of the mock agent.
    pub mock: PathBuf,
    pub start: Arc<dyn Processes>,
}

impl PreviewPrograms {
    fn is_let_through(&self, command: &str, args: &[String], options: &SpawnOptions) -> bool {
        if options.shell {
            return args.is_empty() && self.is_line_of_the_agent(command);
        }
        let asks_for_policy =
            POWERSHELLS.contains(&&*file_name(command)) && args == POLICY_QUESTION;
        asks_for_policy
            || match self.agents {
                PreviewAgents::Mock => Path::new(command) == self.mock,
                PreviewAgents::Real => is_program(command) && is_probe(args),
            }
    }

    /// A line for cmd, which is how the app starts a `.cmd`.
    fn is_line_of_the_agent(&self, line: &str) -> bool {
        match self.agents {
            PreviewAgents::Mock => line
                .strip_prefix(&quote_cmd_executable(&self.mock.to_string_lossy()))
                .is_some_and(|rest| {
                    (rest.is_empty() || rest.starts_with(' ')) && is_only_arguments(rest)
                }),
            PreviewAgents::Real => {
                let (program, rest) = split_head(line);
                let words: Vec<String> = rest.split_whitespace().map(str::to_owned).collect();
                is_program(program) && is_probe(&words) && is_only_arguments(line)
            }
        }
    }
}

impl Processes for PreviewPrograms {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        if self.git.is_git(command) {
            return self.git.spawn(command, args, options);
        }
        if self.is_let_through(command, args, options) {
            return self.start.spawn(command, args, options);
        }
        // Without its arguments, which can hold a person's text.
        let program = if options.shell {
            split_head(command).0
        } else {
            command
        };
        tracing::info!("[preview] {program} does not start in a preview");
        never_started(not_permitted(
            command,
            &"a preview starts only Git, shells and its own agent",
        ))
    }

    /// Through the fence, which ends nothing outside this preview.
    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        self.start.signal(target, signal)
    }

    fn end_tree(&self, pid: u32) -> Child {
        self.start.end_tree(pid)
    }
}

/// See the module.
pub struct PreviewTerminals<T>(pub T);

fn check_terminal(file: &str, args: &RawArguments) -> Result<(), Refused> {
    if !SHELLS.contains(&&*file_name(file)) {
        return Err(Refused::NoShell);
    }
    if is_bash_of_wsl(file) {
        return Err(Refused::Elsewhere);
    }
    let names_an_agent = match args {
        RawArguments::List(words) => words.iter().any(|word| is_named_in(word)),
        RawArguments::Line(line) => is_named_in(line),
    };
    if names_an_agent {
        return Err(Refused::AgentInATerminal);
    }
    Ok(())
}

impl<T: TerminalStarter> TerminalStarter for PreviewTerminals<T> {
    fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
        check_terminal(start.file, start.args).map_err(|refused| {
            tracing::warn!("[preview] a terminal was refused: {refused}");
            StartFailure::Refused(RemoteError::new(format!(
                "This preview does not open it: {refused}"
            )))
        })?;
        self.0.start(start)
    }
}

/// See the module.
pub struct PreviewGate {
    agents: PreviewAgents,
    mock: String,
    /// The sessions of real agents that were let through, and when.
    started: RefCell<HashMap<String, Instant>>,
}

impl PreviewGate {
    pub fn new(agents: PreviewAgents, mock: &Path) -> Self {
        Self {
            agents,
            mock: spelled_plainly(&mock.to_string_lossy()),
            started: RefCell::default(),
        }
    }

    fn check(&self, start: AskedStart<'_>) -> Result<(), Refused> {
        if start.is_remote
            || parse_wsl_shell_spec(start.shell).is_some()
            || is_bash_of_wsl(start.shell)
        {
            return Err(Refused::Elsewhere);
        }
        let command = start.command.unwrap_or_default();
        if !start.has_agent {
            return if is_named_in(command) {
                Err(Refused::AgentInATerminal)
            } else {
                Ok(())
            };
        }
        let (program, _) = split_head(command);
        match self.agents {
            PreviewAgents::Mock if spelled_plainly(program) == self.mock => Ok(()),
            PreviewAgents::Mock => Err(Refused::OnlyTheMock),
            PreviewAgents::Real if !(is_program(program) && is_cheap_line(command)) => {
                Err(Refused::NotCheap)
            }
            PreviewAgents::Real => {
                let mut started = self.started.borrow_mut();
                started.retain(|id, since| {
                    id != start.session_id
                        && ((start.is_running)(id) || since.elapsed() < HAS_STARTED)
                });
                if started.len() >= REAL_AT_ONCE {
                    return Err(Refused::TooMany);
                }
                started.insert(start.session_id.to_owned(), Instant::now());
                Ok(())
            }
        }
    }
}

impl StartGate for PreviewGate {
    fn refusal(&self, start: AskedStart<'_>) -> Option<String> {
        self.check(start).err().map(|refused| refused.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Mutex;

    use kangentic_agent_common::shared::child_env::Environment;
    use kangentic_run_guard::RunGuard;

    use super::*;

    const MOCK: &str = r"C:\data\mock-agent\claude.cmd";
    const CHEAP: &str = r#""C:\bin\claude.exe" --model "haiku" --effort "low" --permission-mode acceptEdits "--" "hello""#;

    fn asked<'a>(
        session_id: &'a str,
        command: &'a str,
        is_running: &'a dyn Fn(&str) -> bool,
    ) -> AskedStart<'a> {
        AskedStart {
            session_id,
            shell: "pwsh",
            command: Some(command),
            has_agent: true,
            is_remote: false,
            is_running,
        }
    }

    #[test]
    fn only_the_agent_of_the_preview_starts_in_a_session() {
        let nobody = |_: &str| false;
        let mock = PreviewGate::new(PreviewAgents::Mock, Path::new(MOCK));
        for (command, expected) in [
            (r#""C:\data\mock-agent\claude.cmd" --model opus"#, Ok(())),
            ("/c/data/mock-agent/claude.cmd --resume 1", Ok(())),
            ("'C:/data/mock-agent/claude.cmd'", Ok(())),
            (CHEAP, Err(Refused::OnlyTheMock)),
            (
                r"C:\data\mock-agent\claude.cmd.exe",
                Err(Refused::OnlyTheMock),
            ),
            ("codex", Err(Refused::OnlyTheMock)),
            ("", Err(Refused::OnlyTheMock)),
        ] {
            assert_eq!(
                mock.check(asked("1", command, &nobody)),
                expected,
                "{command}"
            );
        }
        let refused = mock.refusal(asked("1", CHEAP, &nobody)).unwrap();
        assert_eq!(refused, Refused::OnlyTheMock.to_string());
        let own = asked("1", "'C:/data/mock-agent/claude.cmd'", &nobody);
        assert_eq!(mock.refusal(own), None);
        let real = PreviewGate::new(PreviewAgents::Real, Path::new(MOCK));
        for (command, expected) in [
            (CHEAP, Ok(())),
            (
                r#""C:\bin\claude.exe" --model "opus" --effort "low""#,
                Err(Refused::NotCheap),
            ),
            ("claude", Err(Refused::NotCheap)),
            (
                "claude --model haiku --effort low --permission-mode plan",
                Err(Refused::NotCheap),
            ),
            (
                "codex --model haiku --effort low --permission-mode acceptEdits",
                Err(Refused::NotCheap),
            ),
        ] {
            assert_eq!(
                real.check(asked("1", command, &nobody)),
                expected,
                "{command}"
            );
        }
    }

    #[test]
    fn a_terminal_with_no_agent_names_none_and_stays_on_this_computer() {
        let nobody = |_: &str| false;
        let gate = PreviewGate::new(PreviewAgents::Mock, Path::new(MOCK));
        let without_agent = |shell, command| AskedStart {
            shell,
            command,
            has_agent: false,
            ..asked("1", "", &nobody)
        };
        assert_eq!(gate.check(without_agent("pwsh", None)), Ok(()));
        let git_bash = r"C:\Program Files\Git\bin\bash.exe";
        assert_eq!(
            gate.check(without_agent(git_bash, Some("npm run serve"))),
            Ok(())
        );
        let named = without_agent(git_bash, Some("cd /a && claude"));
        assert_eq!(gate.check(named), Err(Refused::AgentInATerminal));
        for of_wsl in ["wsl -d Ubuntu", r"C:\Windows\System32\bash.exe"] {
            let refused = gate.check(without_agent(of_wsl, None));
            assert_eq!(refused, Err(Refused::Elsewhere), "{of_wsl}");
        }
        let afar = AskedStart {
            is_remote: true,
            ..without_agent(git_bash, None)
        };
        assert_eq!(gate.check(afar), Err(Refused::Elsewhere));
    }

    #[test]
    fn two_real_agents_run_at_once() {
        let gate = PreviewGate::new(PreviewAgents::Real, Path::new(MOCK));
        let runs = Cell::new(true);
        let is_running = |_: &str| runs.get();
        let half_a_minute_passes = || {
            for since in gate.started.borrow_mut().values_mut() {
                *since = since.checked_sub(HAS_STARTED).unwrap();
            }
        };
        for (id, expected) in [
            ("1", Ok(())),
            ("2", Ok(())),
            ("3", Err(Refused::TooMany)),
            // The one that is paused and goes on.
            ("2", Ok(())),
        ] {
            assert_eq!(gate.check(asked(id, CHEAP, &is_running)), expected, "{id}");
        }
        runs.set(false);
        // They may be about to open their terminals.
        assert_eq!(
            gate.check(asked("3", CHEAP, &is_running)),
            Err(Refused::TooMany)
        );
        runs.set(true);
        half_a_minute_passes();
        assert_eq!(
            gate.check(asked("3", CHEAP, &is_running)),
            Err(Refused::TooMany)
        );
        runs.set(false);
        assert_eq!(gate.check(asked("3", CHEAP, &is_running)), Ok(()));
    }

    #[test]
    fn a_terminal_has_a_shell_in_it() {
        let words = |words: &[&str]| {
            RawArguments::List(words.iter().map(|&word| word.to_owned()).collect())
        };
        let none = words(&[]);
        for (file, args, expected) in [
            (r"C:\Program Files\PowerShell\7\pwsh.exe", &none, Ok(())),
            ("/bin/bash", &words(&["--login"]), Ok(())),
            (r"C:\Program Files\Git\bin\bash.exe", &none, Ok(())),
            (
                "C:/windows/system32/bash.exe",
                &none,
                Err(Refused::Elsewhere),
            ),
            ("wsl.exe", &none, Err(Refused::NoShell)),
            ("node", &none, Err(Refused::NoShell)),
            (r"C:\bin\claude.exe", &none, Err(Refused::NoShell)),
            (
                "cmd.exe",
                &words(&["/c", "claude"]),
                Err(Refused::AgentInATerminal),
            ),
            (
                "cmd.exe",
                &RawArguments::Line(r#"/c "C:\bin\claude.cmd" --help"#.to_owned()),
                Err(Refused::AgentInATerminal),
            ),
        ] {
            assert_eq!(check_terminal(file, args), expected, "{file} {args:?}");
        }
    }

    /// Notes what would open, and opens nothing.
    #[derive(Default)]
    struct Opened(RefCell<Vec<String>>);

    impl TerminalStarter for Opened {
        fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
            self.0.borrow_mut().push(start.file.to_owned());
            Err(StartFailure::NotStarted { code: 2 })
        }
    }

    // runs-here: What would open a terminal is the double above, which only writes the name down.
    #[test]
    fn a_refused_terminal_is_not_opened() {
        let terminals = PreviewTerminals(Opened::default());
        let environment = Environment::default();
        let open = |file: &str| {
            let started = terminals.start(TerminalStart {
                file,
                args: &RawArguments::List(Vec::new()),
                cwd: "/",
                env: &environment,
                columns: 80,
                rows: 24,
                name: "xterm-256color",
            });
            started.err().unwrap()
        };
        assert_eq!(open("pwsh.exe"), StartFailure::NotStarted { code: 2 });
        let StartFailure::Refused(refused) = open("node") else {
            panic!("it was opened");
        };
        assert!(refused.message.contains("it opens shells and nothing else"));
        assert_eq!(terminals.0.0.take(), ["pwsh.exe"]);
    }

    /// Notes what would start.
    #[derive(Default)]
    struct Started(Mutex<Vec<String>>);

    impl Processes for Started {
        fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
            self.0.lock().unwrap().push(command.to_owned());
            never_started(not_permitted(command, &"a test starts nothing"))
        }

        fn signal(
            &self,
            _target: SignalTarget,
            _signal: Option<Signal>,
        ) -> Result<(), SignalError> {
            Err(SignalError::NoSuchProcess)
        }
    }

    // runs-here: what would start or stop a program is a fake that only notes it.
    #[test]
    fn no_program_starts_but_the_agent_of_the_preview() {
        let folder = tempfile::tempdir().unwrap();
        let mock_line = quote_cmd_executable(MOCK);
        let line = |rest: &str| format!("{mock_line}{rest}");
        let cases = [
            (line(" --version"), true, true),
            (line(r#" --print "a & b""#), true, false),
            (line(r#" --print "100"^%"""#), true, false),
            (line(" --version & calc"), false, false),
            (line(r#" ^" & calc ""#), false, false),
            (line(" a\ncalc"), false, false),
            (line(".exe"), false, false),
            (r#""C:\bin\claude.cmd" --version"#.to_owned(), false, true),
            (
                r#""C:\bin\claude.cmd" --version & calc"#.to_owned(),
                false,
                false,
            ),
            (r"calc&C:\bin\claude.cmd --version".to_owned(), false, false),
            (
                r#""C:\bin\claude.cmd" --print --model haiku"#.to_owned(),
                false,
                false,
            ),
            ("npm run build".to_owned(), false, false),
        ];
        for agents in [PreviewAgents::Mock, PreviewAgents::Real] {
            let started = Arc::new(Started::default());
            let guard = RunGuard::new(&folder.path().join("data")).unwrap();
            let programs = PreviewPrograms {
                git: OnlyGit::new(guard, folder.path().join("texts"), started.clone()),
                agents,
                mock: PathBuf::from(MOCK),
                start: started.clone(),
            };
            let starts = |command: &str, args: &[&str], shell: bool| {
                let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
                let options = SpawnOptions {
                    shell,
                    ..SpawnOptions::default()
                };
                programs.spawn(command, &args, &options);
                started.0.lock().unwrap().pop().is_some()
            };
            let is_real = agents == PreviewAgents::Real;
            for (line, by_the_mock, by_the_real) in &cases {
                let expected = if is_real { *by_the_real } else { *by_the_mock };
                assert_eq!(starts(line, &[], true), expected, "{line}");
            }
            let claude = r"C:\bin\claude.exe";
            assert_eq!(starts(claude, &["auth", "status"], false), is_real);
            assert!(!starts(
                claude,
                &["--print", "--model", "haiku", "--effort", "low"],
                false
            ));
            assert!(starts("pwsh.exe", &POLICY_QUESTION, false));
            for other in ["pwsh.exe", "gh", "wsl", "node", "taskkill", "bash"] {
                assert!(!starts(other, &["--version"], false), "{other}");
            }
            // They go on to whoever started it. Git's own part would refuse both.
            let ended = programs.signal(SignalTarget::Process(1), Some(Signal::Terminate));
            assert_eq!(ended, Err(SignalError::NoSuchProcess));
            programs.end_tree(1);
            let last = started.0.lock().unwrap().pop();
            assert_eq!(last.as_deref(), Some("taskkill"));
        }
    }
}
