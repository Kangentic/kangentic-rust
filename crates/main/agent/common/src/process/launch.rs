//! What Node and its libuv make of a `spawn` before they ask the operating system for it.

use std::borrow::Cow;
use std::collections::HashSet;

use super::SpawnOptions;
use crate::Platform;
use crate::shared::child_env::Environment;

/// The program that really starts, and its arguments.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Launch<'a> {
    pub file: Cow<'a, str>,
    pub args: Vec<Cow<'a, str>>,
    /// The arguments are one command line already.
    pub verbatim: bool,
}

/// The shell part of `normalizeSpawnArguments`. `comspec` is this process's `%ComSpec%`.
pub(super) fn launch<'a>(
    command: &'a str,
    args: &'a [String],
    options: &SpawnOptions,
    platform: Platform,
    comspec: Option<&str>,
) -> Launch<'a> {
    if !options.shell {
        return Launch {
            file: command.into(),
            args: args.iter().map(|arg| arg.as_str().into()).collect(),
            verbatim: options.windows_verbatim_arguments,
        };
    }
    let mut line = command.to_owned();
    for arg in args {
        line.push(' ');
        line.push_str(arg);
    }
    if !platform.is_windows() {
        return Launch {
            file: "/bin/sh".into(),
            args: vec!["-c".into(), line.into()],
            verbatim: false,
        };
    }
    let shell = comspec
        .filter(|shell| !shell.is_empty())
        .unwrap_or("cmd.exe");
    let name = shell
        .rsplit('\\')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name == "cmd" || name == "cmd.exe" {
        Launch {
            file: shell.to_owned().into(),
            args: vec![
                "/d".into(),
                "/s".into(),
                "/c".into(),
                format!("\"{line}\"").into(),
            ],
            verbatim: true,
        }
    } else {
        Launch {
            file: shell.to_owned().into(),
            args: vec!["-c".into(), line.into()],
            verbatim: options.windows_verbatim_arguments,
        }
    }
}

/// Windows has one variable for names that differ only in case. Node keeps the first in the order of the
/// letters, so `PATH` wins over `Path`.
pub(super) fn windows_environment(environment: &Environment) -> Vec<(&str, &str)> {
    let mut variables: Vec<(&str, &str)> = environment
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    variables.sort_by(|left, right| left.0.encode_utf16().cmp(right.0.encode_utf16()));
    let mut seen = HashSet::new();
    variables.retain(|(key, _)| seen.insert(key.to_uppercase()));
    variables
}

/// What libuv adds from this process's environment when a child's own lacks it.
pub(super) const REQUIRED_WINDOWS_VARIABLES: [&str; 11] = [
    "HOMEDRIVE",
    "HOMEPATH",
    "LOGONSERVER",
    "PATH",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "USERDOMAIN",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];

/// `quote_cmd_arg` of libuv: one argument as the C runtime of the started program reads it back.
pub(super) fn quote_windows_argument(argument: &str) -> Cow<'_, str> {
    if argument.is_empty() {
        return "\"\"".into();
    }
    if !argument.contains([' ', '\t', '"']) {
        return argument.into();
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0;
    for character in argument.chars() {
        if character == '"' {
            // Those before a quote are doubled, and one more keeps the quote itself.
            quoted.extend(std::iter::repeat_n('\\', backslashes + 1));
        }
        backslashes = if character == '\\' {
            backslashes + 1
        } else {
            0
        };
        quoted.push(character);
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes));
    quoted.push('"');
    quoted.into()
}

/// Whether Node refuses the file without a shell, because a batch file reads its arguments in its own way.
pub(super) fn is_batch_file(file: &str) -> bool {
    let name = file
        .trim_end_matches(|character: char| character == '.' || character.is_ascii_whitespace());
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    })
}

/// `search_path` of libuv: the program a name stands for on Windows. It looks in the folder the program
/// starts in, and then in `path`. A name with an ending of its own is tried as it is first.
pub(super) fn find_windows_program(
    file: &str,
    cwd: &str,
    path: &str,
    search_cwd: bool,
    is_program: impl Fn(&str) -> bool,
) -> Option<String> {
    if file.is_empty() || file == "." {
        return None;
    }
    let name_start = file
        .rfind(['\\', '/', ':'])
        .map_or(0, |separator| separator + 1);
    let (directory, name) = file.split_at(name_start);
    let has_ending = name
        .split_once('.')
        .is_some_and(|(_, ending)| !ending.is_empty());
    let look_in = |directory: &str| {
        let as_named = has_ending.then(|| name.to_owned());
        let candidates = as_named
            .into_iter()
            .chain([format!("{name}.com"), format!("{name}.exe")]);
        candidates
            .map(|candidate| Platform::Windows.resolve_from(cwd, &[directory, &candidate]))
            .find(|candidate| is_program(candidate))
    };
    if name_start > 0 {
        return look_in(directory);
    }
    let here = search_cwd.then(|| look_in("")).flatten();
    here.or_else(|| {
        path_folders(path)
            .into_iter()
            .filter(|folder| !folder.is_empty())
            .find_map(look_in)
    })
}

/// The folders of `%PATH%`, where one in quotes may hold a semicolon.
fn path_folders(path: &str) -> Vec<&str> {
    let mut folders = Vec::new();
    let mut rest = path;
    loop {
        let quote = rest
            .chars()
            .next()
            .filter(|first| matches!(first, '"' | '\''));
        let quoted_to = quote
            .and_then(|quote| rest[1..].find(quote))
            .map_or(if quote.is_some() { rest.len() } else { 0 }, |end| end + 1);
        let end = rest[quoted_to..]
            .find(';')
            .map_or(rest.len(), |separator| quoted_to + separator);
        let folder = &rest[..end];
        let folder = folder.strip_prefix(['"', '\'']).unwrap_or(folder);
        folders.push(folder.strip_suffix(['"', '\'']).unwrap_or(folder));
        if end >= rest.len() {
            return folders;
        }
        rest = &rest[end + 1..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(shell: bool) -> SpawnOptions {
        SpawnOptions {
            shell,
            ..SpawnOptions::default()
        }
    }

    #[test]
    fn gives_a_shell_one_line() {
        let args = ["a b".to_owned(), "c".to_owned()];
        let on = |platform, comspec| {
            let launch = launch("run", &args, &options(true), platform, comspec);
            (
                launch.file.into_owned(),
                launch.args.join("|"),
                launch.verbatim,
            )
        };
        let expected =
            |file: &str, args: &str, verbatim| (file.to_owned(), args.to_owned(), verbatim);
        assert_eq!(
            on(Platform::Linux, None),
            expected("/bin/sh", "-c|run a b c", false)
        );
        assert_eq!(
            on(Platform::Windows, None),
            expected("cmd.exe", "/d|/s|/c|\"run a b c\"", true)
        );
        let system = r"C:\WINDOWS\system32\CMD.EXE";
        assert_eq!(
            on(Platform::Windows, Some(system)),
            expected(system, "/d|/s|/c|\"run a b c\"", true)
        );
        let other = r"C:\tools\sh.exe";
        assert_eq!(
            on(Platform::Windows, Some(other)),
            expected(other, "-c|run a b c", false)
        );
        let plain = launch("run", &args, &options(false), Platform::Windows, None);
        assert_eq!((plain.args.len(), plain.verbatim), (2, false));
    }

    /// The examples in the comment above `quote_cmd_arg` in libuv's `src/win/process.c`.
    #[test]
    fn quotes_an_argument_as_libuv() {
        let cases = [
            ("", r#""""#),
            ("hello", "hello"),
            (r#"hello"world"#, r#""hello\"world""#),
            (r#"hello""world"#, r#""hello\"\"world""#),
            (r"hello\world", r"hello\world"),
            (r"hello\\world", r"hello\\world"),
            (r#"hello\"world"#, r#""hello\\\"world""#),
            (r#"hello\\"world"#, r#""hello\\\\\"world""#),
            (r"hello world\", r#""hello world\\""#),
        ];
        for (argument, expected) in cases {
            assert_eq!(quote_windows_argument(argument), expected);
        }
    }

    #[test]
    fn keeps_the_first_spelling_of_a_variable() {
        let environment: Environment = [("Path", "a"), ("b", "1"), ("PATH", "c"), ("A", "2")]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into();
        assert_eq!(
            windows_environment(&environment),
            [("A", "2"), ("PATH", "c"), ("b", "1")]
        );
    }

    #[test]
    fn knows_a_batch_file_by_its_ending() {
        for file in ["claude.cmd", r"C:\x\run.BAT", "a.cmd. ", "x.y.bat"] {
            assert!(is_batch_file(file), "{file}");
        }
        for file in ["claude", "claude.exe", "cmd", "a.cmd.exe", "a.cmdx"] {
            assert!(!is_batch_file(file), "{file}");
        }
    }

    #[test]
    fn finds_a_program_where_libuv_looks() {
        let files = [
            r"C:\work\tool.exe",
            r"C:\bin\git.exe",
            r"C:\bin\claude.cmd",
            r"C:\a;b\odd.com",
            r"C:\bin\node.v2",
            r"C:\bin\node.v2.exe",
        ];
        let path = r#"C:\none;;"C:\a;b";C:\bin"#;
        let find = |file: &str, search_cwd| {
            find_windows_program(file, r"C:\work", path, search_cwd, |candidate| {
                files.contains(&candidate)
            })
        };
        assert_eq!(find("tool", true).as_deref(), Some(files[0]));
        assert_eq!(find("tool", false), None);
        assert_eq!(find("git", true).as_deref(), Some(files[1]));
        assert_eq!(find("claude", true), None);
        assert_eq!(find("claude.cmd", true).as_deref(), Some(files[2]));
        assert_eq!(find("odd", true).as_deref(), Some(files[3]));
        assert_eq!(find("node.v2", true).as_deref(), Some(files[4]));
        assert_eq!(find(r"..\bin\git", true).as_deref(), Some(files[1]));
        assert_eq!(find("C:/bin/git.exe", false).as_deref(), Some(files[1]));
        assert_eq!(find("", true), None);
        assert_eq!(find(".", true), None);
    }
}
