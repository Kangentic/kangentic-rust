//! What the program was asked to do.

use crate::dev::IS_DEV;
use crate::error::AppError;
use crate::preview::{self, Kind, KindArguments, PreviewWindow, is_launch_argument};

/// The words the core starts its workers with.
pub const SEARCH_WORKER: &str = "search-worker";
pub const EMBED_WORKER: &str = "embed-worker";
/// The word for the window that waits for the next start.
pub const WAITING_WINDOW: &str = "waiting-window";
pub const UNFOCUSED: &str = "--unfocused";
pub const LIKE_A_PERSON: &str = "--like-a-person";
pub const DICTATION_WORKER: &str = "dictation-worker";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// The window, with the screens inside the program.
    Open {
        unfocused: bool,
        minimized: bool,
        /// For a script that starts the app as a person does: one window at a time, and one that waits for the next start.
        like_a_person: bool,
    },
    /// The next window, which shows nothing until the core says so. The core starts it.
    WaitingWindow { unfocused: bool },
    /// The window with live updates, or the example pages of one crate.
    Live {
        pages: Option<String>,
        unfocused: bool,
    },
    /// Opens a preview of this worktree or the app that somebody works in, stops it, or watches it.
    Preview(preview::Asked),
    /// The process that holds a preview together. `preview` starts it.
    PreviewServer { port: u16, kind: Kind },
    /// Deletes the data that previews left. A preview that ends starts it.
    PreviewSweep,
    /// The window of a preview. The server starts it.
    PreviewWindow(PreviewWindow),
    /// The window with an empty page, which shows how long the browser alone takes to open.
    Empty,
    /// Builds the screens a program holds.
    Screens(Screens),
    /// Builds the installer of this system. It can go without Microsoft's C++ runtime, for this computer only, and
    /// with the screens that were built before, on a computer that has no `dx`.
    Package {
        without_runtime: bool,
        built_screens: bool,
    },
    /// Gives back the disk that builds take, in all worktrees, or only says how much that is.
    Clean { dry_run: bool, only_here: bool },
    /// The process behind the window. A window starts it, and says which build it is. A
    /// preview also says how it was started, which `facts` of the core reads.
    Core { build: String },
    /// The process that has the terminals. The core starts it.
    Terminals,
    /// The process that reads and writes the search index. The core starts it.
    SearchWorker,
    /// The process that holds the model of the search by meaning. The core starts it.
    EmbedWorker,
    /// The process that turns speech into text. The core starts it.
    DictationWorker,
    /// Asks the core to end.
    Stop,
}

/// How the screens are built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screens {
    Quick,
    /// Quickly too, and a profile of the page says in which functions its time went.
    WithNames,
    /// As small as they get, for a package.
    Small,
}

impl Command {
    pub fn parse(arguments: impl Iterator<Item = String>) -> Result<Self, AppError> {
        let mut arguments = arguments.peekable();
        let known = [
            "live",
            "preview",
            preview::SUPERVISOR,
            preview::SWEEPER,
            preview::WINDOW,
            "screens",
            "package",
            "clean",
            "stop",
            "core",
            "empty",
            "terminals",
            SEARCH_WORKER,
            EMBED_WORKER,
            WAITING_WINDOW,
            DICTATION_WORKER,
        ];
        let named = arguments.next_if(|argument| known.contains(&argument.as_str()));
        match named.as_deref() {
            Some("core") => return core(arguments),
            Some("preview") => return preview::Asked::parse(arguments).map(Self::Preview),
            // Neither can be there without the tools for developers.
            Some(preview::SUPERVISOR) if IS_DEV => return supervisor(arguments),
            Some(preview::WINDOW) if IS_DEV => {
                return PreviewWindow::parse(arguments).map(Self::PreviewWindow);
            }
            Some(part @ (preview::SUPERVISOR | preview::WINDOW)) => {
                return Err(AppError::UnknownArgument {
                    argument: part.to_owned(),
                });
            }
            _ => {}
        }
        let (mut pages, mut unfocused, mut minimized) = (None, false, false);
        let (mut without_runtime, mut built_screens) = (false, false);
        let (mut dry_run, mut only_here) = (false, false);
        let (mut screens, mut like_a_person) = (Screens::Quick, false);
        while let Some(argument) = arguments.next() {
            match (argument.as_str(), named.as_deref()) {
                (UNFOCUSED, None | Some("live" | WAITING_WINDOW)) => unfocused = true,
                (LIKE_A_PERSON, None) => like_a_person = true,
                // For a look through the tools for developers, as the original's preview in the background.
                ("--minimized", None) if IS_DEV => minimized = true,
                ("--small", Some("screens")) => screens = Screens::Small,
                ("--names", Some("screens")) => screens = Screens::WithNames,
                ("--without-runtime", Some("package")) => without_runtime = true,
                ("--built-screens", Some("package")) => built_screens = true,
                ("--dry-run", Some("clean")) => dry_run = true,
                ("--here", Some("clean")) => only_here = true,
                ("--pages", Some("live")) => {
                    pages = arguments.next_if(|name| !name.starts_with('-'));
                    if pages.is_none() {
                        return Err(AppError::UnknownArgument { argument });
                    }
                }
                _ => return Err(AppError::UnknownArgument { argument }),
            }
        }
        Ok(match named.as_deref() {
            Some("live") => Self::Live { pages, unfocused },
            Some("package") => Self::Package {
                without_runtime,
                built_screens,
            },
            Some("clean") => Self::Clean { dry_run, only_here },
            Some("stop") => Self::Stop,
            Some("empty") => Self::Empty,
            Some(preview::SWEEPER) => Self::PreviewSweep,
            Some("terminals") => Self::Terminals,
            Some(SEARCH_WORKER) => Self::SearchWorker,
            Some(EMBED_WORKER) => Self::EmbedWorker,
            Some(WAITING_WINDOW) => Self::WaitingWindow { unfocused },
            Some(DICTATION_WORKER) => Self::DictationWorker,
            Some(_) => Self::Screens(screens),
            None => Self::Open {
                unfocused: unfocused || minimized,
                minimized,
                like_a_person,
            },
        })
    }
}

fn core(mut arguments: impl Iterator<Item = String>) -> Result<Command, AppError> {
    let build = arguments.next().unwrap_or_else(|| "core".to_owned());
    if build == "core" || build.starts_with('-') {
        return Err(AppError::UnknownArgument { argument: build });
    }
    match arguments.find(|argument| !is_launch_argument(argument)) {
        Some(argument) => Err(AppError::UnknownArgument { argument }),
        None => Ok(Command::Core { build }),
    }
}

fn supervisor(arguments: impl Iterator<Item = String>) -> Result<Command, AppError> {
    let (mut port, mut kind) = (None, KindArguments::default());
    for argument in arguments {
        match argument.as_str() {
            preview::NO_ACTIVITY_HOLD => {}
            other if kind.take(other) => {}
            other => {
                port = preview::port_of(other);
                if port.is_none() {
                    return Err(AppError::UnknownArgument { argument });
                }
            }
        }
    }
    let port = port.ok_or_else(|| AppError::UnknownArgument {
        argument: preview::SUPERVISOR.to_owned(),
    })?;
    Ok(Command::PreviewServer {
        port,
        kind: kind.kind()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PreviewAgents;

    fn parse(line: &str) -> Result<Command, AppError> {
        Command::parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn knows_its_commands() {
        let window = |unfocused, minimized| Command::Open {
            unfocused,
            minimized,
            like_a_person: false,
        };
        assert_eq!(parse("").unwrap(), window(false, false));
        assert_eq!(parse("--unfocused").unwrap(), window(true, false));
        assert_eq!(
            parse("--minimized").ok(),
            IS_DEV.then(|| window(true, true))
        );
        let like_a_person = Command::Open {
            unfocused: true,
            minimized: false,
            like_a_person: true,
        };
        assert_eq!(parse("--like-a-person --unfocused").unwrap(), like_a_person);
        assert_eq!(parse("screens").unwrap(), Command::Screens(Screens::Quick));
        assert_eq!(
            parse("screens --small").unwrap(),
            Command::Screens(Screens::Small)
        );
        assert_eq!(
            parse("screens --names").unwrap(),
            Command::Screens(Screens::WithNames)
        );
        let package = |without_runtime, built_screens| Command::Package {
            without_runtime,
            built_screens,
        };
        assert_eq!(parse("package").unwrap(), package(false, false));
        assert_eq!(
            parse("package --without-runtime").unwrap(),
            package(true, false)
        );
        assert_eq!(
            parse("package --built-screens").unwrap(),
            package(false, true)
        );
        assert_eq!(parse("stop").unwrap(), Command::Stop);
        assert_eq!(parse("empty").unwrap(), Command::Empty);
        let asked = |dry_run, only_here| Command::Clean { dry_run, only_here };
        assert_eq!(parse("clean").unwrap(), asked(false, false));
        assert_eq!(parse("clean --here --dry-run").unwrap(), asked(true, true));
        assert!(parse("--dry-run").is_err());
        assert_eq!(parse("preview-sweep").unwrap(), Command::PreviewSweep);
        assert_eq!(parse("terminals").unwrap(), Command::Terminals);
        assert_eq!(parse("search-worker").unwrap(), Command::SearchWorker);
        assert_eq!(parse("embed-worker").unwrap(), Command::EmbedWorker);
        for (line, unfocused) in [
            ("waiting-window", false),
            ("waiting-window --unfocused", true),
        ] {
            assert_eq!(parse(line).unwrap(), Command::WaitingWindow { unfocused });
        }
        assert_eq!(parse("dictation-worker").unwrap(), Command::DictationWorker);
        let build = "1f-2e".to_owned();
        for line in ["core 1f-2e", "core 1f-2e --ephemeral --cwd=/a --carries-on"] {
            let build = build.clone();
            assert_eq!(parse(line).unwrap(), Command::Core { build }, "{line}");
        }
        let server = "preview-server --port=5174 --fresh --kangentic-no-activity-hold";
        let expected = Command::PreviewServer {
            port: 5174,
            kind: Kind::Preview {
                fresh: true,
                agents: PreviewAgents::Mock,
                as_live: false,
            },
        };
        assert_eq!(parse(server).ok(), IS_DEV.then_some(expected));
        let real = Command::PreviewServer {
            port: 5174,
            kind: Kind::Preview {
                fresh: false,
                agents: PreviewAgents::Real,
                as_live: false,
            },
        };
        let server = "preview-server --port=5174 --real-agents";
        assert_eq!(parse(server).ok(), IS_DEV.then_some(real));
        let live = Command::PreviewServer {
            port: 5174,
            kind: Kind::Live {
                in_background: false,
            },
        };
        let server = "preview-server --port=5174 --live";
        assert_eq!(parse(server).ok(), IS_DEV.then_some(live));
        let stop = Command::Preview(preview::Asked::Stop { port: None });
        assert_eq!(parse("preview --stop").unwrap(), stop);
        let window = parse("preview-window --server=127.0.0.1:5174 --program=app --ephemeral");
        assert_eq!(matches!(window, Ok(Command::PreviewWindow(_))), IS_DEV);
        let live = Command::Live {
            pages: Some("kangentic-ui-kit".to_owned()),
            unfocused: true,
        };
        assert_eq!(
            parse("live --pages kangentic-ui-kit --unfocused").unwrap(),
            live
        );
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        for line in [
            "lives",
            "live --page x",
            "live --pages",
            "live --pages --unfocused",
            "screens --unfocused",
            "package --small",
            "screens --without-runtime",
            "stop --unfocused",
            "terminals --unfocused",
            "embed-worker --unfocused",
            "waiting-window --like-a-person",
            "dictation-worker --unfocused",
            "live --small",
            "core",
            "core --help",
            "core 1f-2e --unfocused",
            "--pages x",
            "preview --unfocused",
            "preview-server",
            "preview-server --port=x",
            "preview-server --port=5174 --live --fresh",
            "preview-window --ephemeral",
        ] {
            let refused = parse(line);
            assert!(
                matches!(refused, Err(AppError::UnknownArgument { .. })),
                "{line}: {refused:?}"
            );
        }
    }
}
