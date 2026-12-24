//! What the program was asked to do.

use crate::error::AppError;

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// The window, with the screens inside the program.
    Open { unfocused: bool },
    /// The window with live updates, or the example pages of one crate.
    Live { pages: Option<String>, unfocused: bool },
    /// Builds the screens a release program holds.
    Screens,
}

impl Command {
    pub fn parse(arguments: impl Iterator<Item = String>) -> Result<Self, AppError> {
        let mut arguments = arguments.peekable();
        let named = arguments.next_if(|argument| argument == "live" || argument == "screens");
        let (mut pages, mut unfocused) = (None, false);
        while let Some(argument) = arguments.next() {
            match (argument.as_str(), named.as_deref()) {
                ("--unfocused", None | Some("live")) => unfocused = true,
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
            Some(_) => Self::Screens,
            None => Self::Open { unfocused },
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
    fn knows_its_three_commands() {
        assert_eq!(parse("").unwrap(), Command::Open { unfocused: false });
        assert_eq!(parse("--unfocused").unwrap(), Command::Open { unfocused: true });
        assert_eq!(parse("screens").unwrap(), Command::Screens);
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
