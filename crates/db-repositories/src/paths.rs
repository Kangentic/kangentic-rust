//! The parts of Node's `path` module that end up in a stored path. A row holds the path as text, and the
//! Electron app compares it, so it has to come out letter for letter.
//!
//! Each function takes whether the path is a Windows one, so both kinds are tested on one computer.

const fn is_separator(character: char, windows: bool) -> bool {
    character == '/' || (windows && character == '\\')
}

/// The parts between separators, with `.` and empty parts taken out and `..` applied.
fn resolved(path: &str, absolute: bool, windows: bool) -> Vec<&str> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(|character| is_separator(character, windows)) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if absolute => {}
            _ => parts.push(part),
        }
    }
    parts
}

/// What a path starts with that no `..` can leave, as `path.win32` writes it: a drive or a share. Then whether
/// the path is absolute, and the rest of it.
fn windows_root(path: &str) -> (String, bool, &str) {
    let separator = |character| is_separator(character, true);
    let rest = path.trim_start_matches(separator);
    if path.len() - rest.len() == 2
        && let Some((server, rest)) = rest.split_once(separator)
    {
        let rest = rest.trim_start_matches(separator);
        let (share, rest) = rest.split_once(separator).unwrap_or((rest, ""));
        if !share.is_empty() {
            return (format!(r"\\{server}\{share}"), true, rest);
        }
    }
    if rest.len() < path.len() {
        return (String::new(), true, rest);
    }
    if has_drive(path) {
        let (drive, rest) = path.split_at(2);
        return (drive.to_owned(), rest.starts_with(separator), rest);
    }
    (String::new(), false, path)
}

/// `path.join(folder, ...parts)`. Node also puts `.\` before a relative Windows path with a colon in its first part.
/// That is left out, because a project's path is absolute.
pub(crate) fn join(folder: &str, parts: &[&str], windows: bool) -> String {
    let separator = if windows { "\\" } else { "/" };
    let mut joined = parts.join(separator);
    if !folder.is_empty() {
        joined = format!("{folder}{separator}{joined}");
    }
    let (root, absolute, rest) = if windows {
        // Only a folder that begins with exactly two separators is on a share.
        let name = folder.trim_start_matches(|character| is_separator(character, true));
        let leading = folder.len() - name.len();
        if leading > 0 && (leading != 2 || name.is_empty()) {
            joined.drain(..leading - 1);
            joined = joined
                .trim_start_matches(|character| is_separator(character, true))
                .to_owned();
            joined.insert_str(0, separator);
        }
        windows_root(&joined)
    } else {
        (String::new(), joined.starts_with('/'), joined.as_str())
    };
    let path = resolved(rest, absolute, windows).join(separator);
    let start = if absolute { separator } else { "" };
    format!("{root}{start}{path}")
}

/// Whether the path begins with a drive, such as `C:`.
fn has_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
}

/// `path.basename(path)`
pub(crate) fn base_name(path: &str, windows: bool) -> &str {
    let separator = |character| is_separator(character, windows);
    let path = if windows && has_drive(path) {
        &path[2..]
    } else {
        path
    };
    let path = path.trim_end_matches(separator);
    path.rsplit(separator).next().unwrap_or(path)
}

/// `path.dirname(path)`, where the answer is no drive or share by itself. A stored path has five parts below the
/// project's folder, and this is asked for the last two.
pub(crate) fn folder_of(path: &str, windows: bool) -> &str {
    let separator = |character| is_separator(character, windows);
    let path = path.trim_end_matches(separator);
    path.rfind(separator).map_or(".", |end| &path[..end])
}

/// The last part of a path that may come from another computer, so either separator ends a folder.
pub(crate) fn name_on_any_system(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;

    use super::*;

    #[test]
    fn joins_as_node_does() {
        for (fixture, windows) in [("path-join-windows", true), ("path-join-linux", false)] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let parts: Vec<String> = case.argument(1);
                let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                case.assert_returns(&join(&case.argument::<String>(0), &parts, windows));
            }
        }
    }

    #[test]
    fn splits_as_node_does() {
        for (fixture, windows) in [("path-split-windows", true), ("path-split-linux", false)] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let path: String = case.argument(0);
                case.assert_returns(&(folder_of(&path, windows), base_name(&path, windows)));
            }
        }
    }
}
