//! What the program was asked to do.

use crate::dev::IS_DEV;
use crate::error::AppError;

/// The words the core starts its workers with.
pub const SEARCH_WORKER: &str = "search-worker";
pub const EMBED_WORKER: &str = "embed-worker";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// The window, with the screens inside the program.
    Open { unfocused: bool, minimized: bool },
    /// The window with live updates, or the example pages of one crate.
    Live { pages: Option<String>, unfocused: bool },
    /// The window with an empty page, which shows how long the browser alone takes to open.
    Empty,
    /// Builds the screens a program holds: quickly, or as small as they get.
    Screens { small: bool },
    /// Builds the installer of this system. It can go without Microsoft's C++ runtime, for this computer only.
    Package { without_runtime: bool },
    /// The process behind the window. A window starts it, and says which build it is.
    Core { build: String },
    /// The process that has the terminals. The core starts it.
    Terminals,
    /// The process that reads and writes the search index. The core starts it.
    SearchWorker,
    /// The process that holds the model of the search by meaning. The core starts it.
    EmbedWorker,
    /// Asks the core to end.
    Stop,
}

impl Command {
    pub fn parse(arguments: impl Iterator<Item = String>) -> Result<Self, AppError> {
        let mut arguments = arguments.peekable();
        let known = [
            "live",
            "screens",
            "package",
            "stop",
            "core",
            "empty",
            "terminals",
            SEARCH_WORKER,
            EMBED_WORKER,
        ];
        let named = arguments.next_if(|argument| known.contains(&argument.as_str()));
        if named.as_deref() == Some("core") {
            return match (arguments.next(), arguments.next()) {
                (Some(build), None) if !build.starts_with('-') => Ok(Self::Core { build }),
                (None, _) => Err(AppError::UnknownArgument {
                    argument: "core".to_owned(),
                }),
                (Some(argument), None) | (_, Some(argument)) => Err(AppError::UnknownArgument { argument }),
            };
        }
        let (mut pages, mut unfocused, mut small, mut without_runtime) = (None, false, false, false);
        let mut minimized = false;
        while let Some(argument) = arguments.next() {
            match (argument.as_str(), named.as_deref()) {
                ("--unfocused", None | Some("live")) => unfocused = true,
                // For a look through the tools for developers, as the original's preview in the background.
                ("--minimized", None) if IS_DEV => minimized = true,
                ("--small", Some("screens")) => small = true,
                ("--without-runtime", Some("package")) => without_runtime = true,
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
            Some("package") => Self::Package { without_runtime },
            Some("stop") => Self::Stop,
            Some("empty") => Self::Empty,
            Some("terminals") => Self::Terminals,
            Some(SEARCH_WORKER) => Self::SearchWorker,
            Some(EMBED_WORKER) => Self::EmbedWorker,
            Some(_) => Self::Screens { small },
            None => Self::Open {
                unfocused: unfocused || minimized,
                minimized,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Command, AppError> {
        Command::parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn knows_its_commands() {
        let window = |unfocused, minimized| Command::Open { unfocused, minimized };
        assert_eq!(parse("").unwrap(), window(false, false));
        assert_eq!(parse("--unfocused").unwrap(), window(true, false));
        assert_eq!(parse("--minimized").ok(), IS_DEV.then(|| window(true, true)));
        assert_eq!(parse("screens").unwrap(), Command::Screens { small: false });
        assert_eq!(
            parse("screens --small").unwrap(),
            Command::Screens { small: true }
        );
        let package = |without_runtime| Command::Package { without_runtime };
        assert_eq!(parse("package").unwrap(), package(false));
        assert_eq!(parse("package --without-runtime").unwrap(), package(true));
        assert_eq!(parse("stop").unwrap(), Command::Stop);
        assert_eq!(parse("empty").unwrap(), Command::Empty);
        assert_eq!(parse("terminals").unwrap(), Command::Terminals);
        assert_eq!(parse("search-worker").unwrap(), Command::SearchWorker);
        assert_eq!(parse("embed-worker").unwrap(), Command::EmbedWorker);
        let build = "1f-2e".to_owned();
        assert_eq!(parse("core 1f-2e").unwrap(), Command::Core { build });
        let live = Command::Live {
            pages: Some("kangentic-ui-kit".to_owned()),
            unfocused: true,
        };
        assert_eq!(parse("live --pages kangentic-ui-kit --unfocused").unwrap(), live);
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
            "live --small",
            "core",
            "core --help",
            "core 1f-2e --unfocused",
            "--pages x",
        ] {
            let refused = parse(line);
            assert!(
                matches!(refused, Err(AppError::UnknownArgument { .. })),
                "{line}: {refused:?}"
            );
        }
    }
}
