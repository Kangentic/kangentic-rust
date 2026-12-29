//! What node-pty makes of a program and its arguments before Windows gets them.

use crate::protocol::RawArguments;

/// `argsToCommandLine(file, args)`
pub fn command_line(file: &str, args: &RawArguments) -> String {
    let mut line = String::new();
    push_quoted(&mut line, file);
    match args {
        RawArguments::Line(rest) if rest.is_empty() => file.to_owned(),
        RawArguments::Line(rest) => line + " " + rest,
        RawArguments::List(args) => {
            for arg in args {
                line.push(' ');
                push_quoted(&mut line, arg);
            }
            line
        }
    }
}

/// Quotes one argument when it is empty, or has a blank and no quotes around it already.
fn push_quoted(line: &mut String, arg: &str) {
    let has_blank = arg.contains([' ', '\t']);
    let is_enclosed = arg.starts_with('"') && arg.ends_with('"');
    let needs_quotes = arg.is_empty() || (has_blank && arg.len() > 1 && !is_enclosed);
    if needs_quotes {
        line.push('"');
    }
    let mut backslashes = 0;
    for character in arg.chars() {
        if character == '\\' {
            backslashes += 1;
            continue;
        }
        let is_quote = character == '"';
        let count = if is_quote {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        line.extend(std::iter::repeat_n('\\', count));
        line.push(character);
        backslashes = 0;
    }
    let count = if needs_quotes {
        backslashes * 2
    } else {
        backslashes
    };
    line.extend(std::iter::repeat_n('\\', count));
    if needs_quotes {
        line.push('"');
    }
}

/// The look for the program before the console is made. Says what is missing.
///
/// Two oddities are node-pty's: a program in the current folder counts as missing when it is named without a
/// path, and the last folder of `Path` is not looked in unless a `;` follows it. What is found is not used
/// either: Windows looks the program up again from the command line.
pub fn check_program(
    file: &str,
    search_path: Option<&str>,
    is_file: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    if !is_relative(file) {
        return if is_file(file) {
            Ok(())
        } else {
            Err(format!("File not found: {file}"))
        };
    }
    let folders = search_path.unwrap_or_default().rsplit_once(';');
    let is_found = !is_file(file)
        && folders.is_some_and(|(folders, _)| {
            folders.split(';').any(|folder| match folder {
                // `PathCombineW` gives the name alone.
                "" => is_file(file),
                folder => is_file(&format!("{}\\{file}", folder.trim_end_matches('\\'))),
            })
        });
    if is_found {
        Ok(())
    } else {
        Err("File not found: ".to_owned())
    }
}

/// `PathIsRelativeW`
fn is_relative(path: &str) -> bool {
    !path.starts_with('\\') && path.chars().nth(1) != Some(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_is_quoted_as_node_pty_quotes_it() {
        for fixture in ["command-lines", "random-command-lines"] {
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let file: String = case.argument(0);
                let args: RawArguments = case.argument(1);
                case.assert_returns(&command_line(&file, &args));
            }
        }
    }

    fn check(file: &str, search_path: &str, files: &[&str]) -> Result<(), String> {
        check_program(file, Some(search_path), &|path| files.contains(&path))
    }

    #[test]
    fn a_whole_path_has_to_be_there() {
        let shell = r"C:\Program Files\PowerShell\7\pwsh.exe";
        assert_eq!(check(shell, "", &[shell]), Ok(()));
        assert_eq!(
            check(shell, "", &[]),
            Err(format!("File not found: {shell}"))
        );
        assert_eq!(
            check(r"\\host\share\a.exe", "", &[]),
            Err(r"File not found: \\host\share\a.exe".to_owned())
        );
    }

    #[test]
    fn a_name_is_looked_for_on_the_path_but_not_in_its_last_folder() {
        let cmd = r"C:\Windows\system32\cmd.exe";
        let missing = Err("File not found: ".to_owned());
        assert_eq!(
            check("cmd.exe", r"C:\a;C:\Windows\system32;C:\b", &[cmd]),
            Ok(())
        );
        assert_eq!(check("cmd.exe", r"C:\Windows\system32\;", &[cmd]), Ok(()));
        assert_eq!(
            check("cmd.exe", r"C:\a;C:\Windows\system32", &[cmd]),
            missing
        );
        assert_eq!(
            check("cmd.exe", r"C:\Windows\system32;", &[cmd, "cmd.exe"]),
            missing
        );
        // An empty folder is not the root of the drive.
        assert_eq!(check("cmd.exe", r";C:\a;", &[r"\cmd.exe"]), missing);
        assert_eq!(check_program("cmd.exe", None, &|_| false), missing);
    }
}
