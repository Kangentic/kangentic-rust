//! What a preview was asked to do.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kangentic_agent_common::shared::inherited_session::is_of_a_session;
use kangentic_startup::program::LaunchArguments;
use kangentic_startup::relaunch::DEV_RESTART_FILE_FLAG;
use kangentic_startup::start::BACKGROUND_LAUNCH_ARG;

use super::agents::PreviewAgents;
use super::ask::{PATIENCE, Question};
use crate::core::CARRIES_ON;
use crate::error::AppError;
use crate::place::{COPIED_FROM, DATA_DIR};

/// Tells the app whose agent started a watcher that the watcher is no work of that agent. It is only read there.
pub const NO_ACTIVITY_HOLD: &str = "--kangentic-no-activity-hold";

/// Picks the real agent in place of the mock one.
const REAL_AGENTS: &str = "--real-agents";

const FRESH: &str = "--fresh";
/// The app that a person works in, in place of a preview.
const LIVE: &str = "--live";
/// A preview that takes a change as the app somebody works in does. So its agents show what a restart there does to them.
const AS_LIVE: &str = "--as-live";
const UNFOCUSED: &str = "--unfocused";

const FOLDER: &str = "--cwd=";
const EPHEMERAL: &str = "--ephemeral";
const SERVER: &str = "--server=";
const PROGRAM: &str = "--program=";

/// What would end a quoted text in the original's terminal command, or mean something else in it.
const NOT_IN_A_VALUE: [char; 11] = ['"', '\'', '\r', '\n', '&', '|', '<', '>', '^', '%', '\0'];

/// By these the preview finds its data, its log and its locks, and the app the folder of the daily app that it must not
/// touch. The original takes them too, but there no other program looks for the log.
const DECIDES_WHERE: [&str; 11] = [
    "TEMP",
    "TMP",
    "TMPDIR",
    "LOCALAPPDATA",
    "APPDATA",
    "USERPROFILE",
    "HOME",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    DATA_DIR,
    COPIED_FROM,
];

#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Open(Open),
    /// Every preview of the worktree, or the one on this port.
    Stop {
        port: Option<u16>,
    },
    Wait {
        port: Option<u16>,
    },
    /// Whether the last save is on the screen, or a restart that ends with the same answer.
    Question(Question),
}

/// What runs with live updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// On data of its own that goes when it ends. An agent looks at its work in it.
    Preview {
        /// The first start of a new user, with no project and none of the seeds.
        fresh: bool,
        /// Real ones cost the owner tokens.
        agents: PreviewAgents,
        as_live: bool,
    },
    /// The app that a person works in, on the lasting data of the checkout.
    Live {
        /// For a script, which must not take the screen from whoever works there.
        in_background: bool,
    },
}

impl Default for Kind {
    fn default() -> Self {
        Self::Preview {
            fresh: false,
            agents: PreviewAgents::Mock,
            as_live: false,
        }
    }
}

impl Kind {
    pub fn is_live(self) -> bool {
        matches!(self, Self::Live { .. })
    }

    pub fn is_fresh(self) -> bool {
        matches!(self, Self::Preview { fresh: true, .. })
    }

    /// Whether what cannot be patched waits until somebody starts the app again. Else it is there at once.
    pub fn waits_for_the_restart(self) -> bool {
        matches!(
            self,
            Self::Live { .. } | Self::Preview { as_live: true, .. }
        )
    }

    /// Whether the first window opens in the background.
    pub fn opens_in_background(self) -> bool {
        match self {
            Self::Preview { .. } => true,
            Self::Live { in_background } => in_background,
        }
    }

    /// For the supervisor.
    pub fn arguments(self) -> Vec<&'static str> {
        let named = match self {
            Self::Preview {
                fresh,
                agents,
                as_live,
            } => vec![
                (fresh, FRESH),
                (agents == PreviewAgents::Real, REAL_AGENTS),
                (as_live, AS_LIVE),
            ],
            Self::Live { in_background } => vec![(true, LIVE), (in_background, UNFOCUSED)],
        };
        let given = named.into_iter().filter(|(is_given, _)| *is_given);
        given.map(|(_, argument)| argument).collect()
    }
}

/// Hears the arguments of a kind, one by one.
#[derive(Debug, Default)]
pub struct KindArguments(Vec<&'static str>);

impl KindArguments {
    /// Whether it is one of them.
    pub fn take(&mut self, argument: &str) -> bool {
        let known = [FRESH, REAL_AGENTS, AS_LIVE, LIVE, UNFOCUSED];
        let named = known.into_iter().find(|known| *known == argument);
        self.0.extend(named);
        named.is_some()
    }

    pub fn kind(&self) -> Result<Kind, AppError> {
        let has = |argument| self.0.contains(&argument);
        let is_live = has(LIVE);
        // A preview always opens in the background.
        let of_the_other = if is_live {
            &[FRESH, REAL_AGENTS, AS_LIVE][..]
        } else {
            &[UNFOCUSED]
        };
        if let Some(wrong) = of_the_other.iter().find(|argument| has(argument)) {
            return Err(AppError::UnknownArgument {
                argument: (*wrong).to_owned(),
            });
        }
        if is_live {
            return Ok(Kind::Live {
                in_background: has(UNFOCUSED),
            });
        }
        Ok(Kind::Preview {
            fresh: has(FRESH),
            agents: if has(REAL_AGENTS) {
                PreviewAgents::Real
            } else {
                PreviewAgents::Mock
            },
            as_live: has(AS_LIVE),
        })
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Open {
    pub kind: Kind,
    pub env: Vec<(String, String)>,
    /// Nobody is going to watch it, so the command for that is not printed.
    pub without_watcher: bool,
}

impl Asked {
    pub fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Self, AppError> {
        let (mut open, mut stop, mut wait, mut port) = (Open::default(), false, false, None);
        let (mut status, mut restarts, mut patience) = (false, false, PATIENCE);
        let mut kind = KindArguments::default();
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--stop" => stop = true,
                "--wait" => wait = true,
                "--status" => status = true,
                "--restart" => restarts = true,
                "--no-watch" => open.without_watcher = true,
                NO_ACTIVITY_HOLD => {}
                "--env" => open
                    .env
                    .push(variable(&arguments.next().unwrap_or_default())?),
                other if kind.take(other) => {}
                other => {
                    if let Some(assignment) = other.strip_prefix("--env=") {
                        open.env.push(variable(assignment)?);
                    } else if let Some(number) = port_of(other) {
                        port = Some(number);
                    } else if let Some(seconds) = other
                        .strip_prefix("--within=")
                        .and_then(|time| time.parse().ok())
                    {
                        patience = Duration::from_secs(seconds);
                    } else {
                        return Err(AppError::UnknownArgument { argument });
                    }
                }
            }
        }
        open.kind = kind.kind()?;
        if (status || restarts) && !stop {
            return Ok(Self::Question(Question {
                port,
                restarts,
                patience: (wait || restarts).then_some(patience),
            }));
        }
        Ok(match (stop, wait) {
            (true, _) => Self::Stop { port },
            (false, true) => Self::Wait { port },
            (false, false) => Self::Open(open),
        })
    }
}

pub fn port_of(argument: &str) -> Option<u16> {
    argument
        .strip_prefix("--port=")?
        .parse()
        .ok()
        .filter(|&port| port != 0)
}

/// `parseEnvArgs`, for one of them.
fn variable(assignment: &str) -> Result<(String, String), AppError> {
    let refused = |why: String| Err(AppError::Preview(why));
    let Some((key, value)) = assignment
        .split_once('=')
        .filter(|(key, _)| !key.is_empty())
    else {
        return refused(format!("--env expects KEY=VALUE, got {assignment:?}"));
    };
    let is_name = !key.starts_with(|first: char| first.is_ascii_digit())
        && key
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_');
    if !is_name {
        return refused(format!(
            "--env key {key:?} is not a valid environment variable name"
        ));
    }
    if DECIDES_WHERE
        .iter()
        .any(|name| name.eq_ignore_ascii_case(key))
    {
        return refused(format!(
            "--env cannot set {key}, because a preview finds its data and its log by it"
        ));
    }
    if is_of_a_session(key) {
        return refused(format!(
            "--env cannot set {key}, because the agents of a preview get nothing from another session"
        ));
    }
    if value.contains(NOT_IN_A_VALUE) {
        return refused(format!(
            "--env value for {key} may not contain quotes, newlines, or the characters & | < > ^ %"
        ));
    }
    Ok((key.to_owned(), value.to_owned()))
}

/// Whether the core of a preview takes it: the arguments of `LaunchArguments`.
pub fn is_launch_argument(argument: &str) -> bool {
    [EPHEMERAL, BACKGROUND_LAUNCH_ARG, CARRIES_ON].contains(&argument)
        || [FOLDER, DEV_RESTART_FILE_FLAG]
            .iter()
            .any(|name| argument.starts_with(name))
}

/// How the supervisor starts the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewWindow {
    /// Where the page comes from.
    pub server: SocketAddr,
    /// What the core is started from. A newer one takes its place before the window hears of it.
    pub program: PathBuf,
    /// Goes on to the core.
    pub launch: Vec<String>,
}

impl PreviewWindow {
    /// `folder` is the project of a preview. The app somebody works in opens the one that was open last.
    pub fn new(
        server: SocketAddr,
        program: &Path,
        (is_live, folder): (bool, Option<&str>),
        restart_file: &str,
        in_background: bool,
    ) -> Self {
        let folder = folder.map(|folder| format!("{FOLDER}{folder}"));
        let restart = format!("{DEV_RESTART_FILE_FLAG}{restart_file}");
        let background = in_background.then(|| BACKGROUND_LAUNCH_ARG.to_owned());
        let launch = [
            (!is_live).then(|| EPHEMERAL.to_owned()),
            Some(restart),
            folder,
            background,
        ];
        Self {
            server,
            program: program.to_owned(),
            launch: launch.into_iter().flatten().collect(),
        }
    }

    pub fn parse(arguments: impl Iterator<Item = String>) -> Result<Self, AppError> {
        let (mut server, mut program, mut launch) = (None, None, Vec::new());
        for argument in arguments {
            let named = argument
                .strip_prefix(SERVER)
                .and_then(|named| named.parse().ok());
            if named.is_some() {
                server = named;
            } else if let Some(named) = argument.strip_prefix(PROGRAM) {
                program = Some(PathBuf::from(named));
            } else if is_launch_argument(&argument) {
                launch.push(argument);
            } else {
                return Err(AppError::UnknownArgument { argument });
            }
        }
        let server = server.filter(|server: &SocketAddr| server.ip().is_loopback());
        let missing = |argument: &str| AppError::UnknownArgument {
            argument: argument.to_owned(),
        };
        Ok(Self {
            server: server.ok_or_else(|| missing(SERVER))?,
            program: program.ok_or_else(|| missing(PROGRAM))?,
            launch,
        })
    }

    pub fn arguments(&self) -> Vec<String> {
        let server = format!("{SERVER}{}", self.server);
        let program = format!("{PROGRAM}{}", self.program.display());
        [server, program]
            .into_iter()
            .chain(self.launch.iter().cloned())
            .collect()
    }

    pub fn opens_in_background(&self) -> bool {
        LaunchArguments::parse(&self.launch).in_background
    }

    /// Whether it is the app that somebody works in, on lasting data.
    pub fn is_live(&self) -> bool {
        !LaunchArguments::parse(&self.launch).is_ephemeral
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Asked, AppError> {
        Asked::parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn knows_what_the_original_launcher_knows() {
        assert_eq!(parse("").unwrap(), Asked::Open(Open::default()));
        let open = Open {
            kind: Kind::Preview {
                fresh: true,
                agents: PreviewAgents::Real,
                as_live: false,
            },
            env: vec![
                ("ONE".to_owned(), "a=b".to_owned()),
                ("_two".to_owned(), String::new()),
            ],
            without_watcher: true,
        };
        assert_eq!(
            parse("--fresh --real-agents --env ONE=a=b --env=_two= --no-watch").unwrap(),
            Asked::Open(open)
        );
        assert_eq!(parse("--stop").unwrap(), Asked::Stop { port: None });
        assert_eq!(
            parse("--stop --port=5175").unwrap(),
            Asked::Stop { port: Some(5175) }
        );
        let watched = parse("--wait --port=5174 --kangentic-no-activity-hold");
        assert_eq!(watched.unwrap(), Asked::Wait { port: Some(5174) });
        for (line, restarts, patience) in [
            ("--status", false, None),
            ("--status --wait", false, Some(PATIENCE)),
            (
                "--status --wait --within=9",
                false,
                Some(Duration::from_secs(9)),
            ),
            ("--restart", true, Some(PATIENCE)),
        ] {
            let port = None;
            let question = Question {
                port,
                restarts,
                patience,
            };
            assert_eq!(parse(line).unwrap(), Asked::Question(question), "{line}");
        }
    }

    #[test]
    fn a_kind_reaches_the_supervisor_as_it_was_asked_for() {
        let preview = |fresh, agents, as_live| Kind::Preview {
            fresh,
            agents,
            as_live,
        };
        let live = |in_background| Kind::Live { in_background };
        let (mock, real) = (PreviewAgents::Mock, PreviewAgents::Real);
        // Whether a change waits, and whether the window opens in the background.
        for (line, kind, waits, in_background) in [
            ("", preview(false, mock, false), false, true),
            ("--fresh", preview(true, mock, false), false, true),
            ("--real-agents", preview(false, real, false), false, true),
            ("--as-live", preview(false, mock, true), true, true),
            ("--live", live(false), true, false),
            ("--live --unfocused", live(true), true, true),
        ] {
            let Asked::Open(open) = parse(line).unwrap() else {
                panic!("{line}");
            };
            assert_eq!(open.kind, kind, "{line}");
            assert_eq!(kind.arguments().join(" "), line);
            assert_eq!(kind.waits_for_the_restart(), waits, "{line}");
            assert_eq!(kind.opens_in_background(), in_background, "{line}");
        }
        for line in [
            "--unfocused",
            "--live --fresh",
            "--live --as-live",
            "--live --real-agents",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn a_variable_that_would_get_lost_is_refused() {
        for line in [
            "--env",
            "--env NAME",
            "--env =value",
            "--env 1ST=value",
            "--env NA-ME=value",
            "--env NAME=100%",
            "--env=NAME=a&b",
            "--env TEMP=elsewhere",
            "--env LocalAppData=elsewhere",
            "--env KANGENTIC_DATA_DIR=elsewhere",
            "--env CLAUDE_CONFIG_DIR=elsewhere",
            "--env kangentic_preview_agents=real",
            "--port=x",
            "--port=0",
            "--status --within=x",
            "--terminal",
            "5174",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn a_window_gets_what_the_supervisor_says() {
        let server = SocketAddr::from(([127, 0, 0, 1], 5174));
        let program = Path::new("newest/app one");
        let window = PreviewWindow::new(
            server,
            program,
            (false, Some("C:/repo/a b")),
            "C:/repo/dev-5174.restart",
            true,
        );
        assert!(!window.is_live());
        assert_eq!(window.program, program);
        assert_eq!(
            PreviewWindow::parse(window.arguments().into_iter()).unwrap(),
            window
        );
        let launch = LaunchArguments::parse(&window.launch);
        assert!(launch.is_ephemeral && launch.in_background);
        assert_eq!(launch.named_folder(), Some("C:/repo/a b"));
        assert_eq!(
            launch.dev_restart_file.as_deref(),
            Some("C:/repo/dev-5174.restart")
        );
        let fresh = PreviewWindow::new(server, program, (false, None), "file", false);
        assert!(!fresh.opens_in_background());
        assert_eq!(LaunchArguments::parse(&fresh.launch).folder, None);
        let live = PreviewWindow::new(server, program, (true, None), "file", false);
        assert!(live.is_live());
        assert_eq!(live.launch, ["--dev-restart-file=file"]);
    }

    #[test]
    fn a_window_takes_no_page_from_another_computer() {
        for line in [
            "--server=192.168.1.2:80 --program=app",
            "--program=app --ephemeral",
            "--server=here --program=app",
            "--server=127.0.0.1:5174 --program=app --unfocused",
            "--server=127.0.0.1:5174",
        ] {
            let window = PreviewWindow::parse(line.split(' ').map(str::to_owned));
            assert!(window.is_err(), "{line}");
        }
    }
}
