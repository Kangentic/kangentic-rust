//! What a click on an imported issue's link opens: a page in the browser, or a note on this computer.

use url::Url;

use kangentic_shared_domain::js::decode_uri_component;

/// Whether a part of a path is a drive, `D:` or `D|`.
fn is_drive(part: &str) -> bool {
    matches!(part.as_bytes(), [letter, b':' | b'|'] if letter.is_ascii_alphabetic())
}

/// The path of a `file:` link with its `.` and `..` parts worked out, as a browser does it. The library reads
/// two things otherwise: it drops the empty parts at the front, and it never steps back over a drive.
fn resolved_path(path: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let last = path.matches('/').count();
    for (place, part) in path.split('/').enumerate() {
        let dots = part.replace("%2e", ".").replace("%2E", ".");
        if dots == ".." {
            // The drive a path starts with stays.
            if !matches!(&parts[..], [first] if is_drive(first)) {
                parts.pop();
            }
        } else if parts.is_empty() && is_drive(part) {
            parts.push(part.replace('|', ":"));
        } else if dots != "." {
            parts.push(part.to_owned());
        }
        if place == last && matches!(dots.as_str(), "." | "..") {
            parts.push(String::new());
        }
    }
    format!("/{}", parts.join("/"))
}

/// The path a `file:` link names, with forward slashes, or `None` for any other text.
#[must_use]
pub fn local_file_path_of(url: &str) -> Option<String> {
    let link = url.strip_prefix("file:")?;
    let link = link.trim_end_matches(|character| character <= ' ');
    let link = link.replace(['\t', '\n', '\r'], "").replace('\\', "/");
    let link = link.split(['?', '#']).next()?;
    let (host, path) = match link.strip_prefix("//") {
        None => ("", link.strip_prefix('/').unwrap_or(link)),
        Some(rest) => match rest.split_once('/').unwrap_or((rest, "")) {
            (drive, _) if is_drive(drive) => ("", rest),
            parts => parts,
        },
    };
    let host = Url::parse(&format!("file://{host}/")).ok()?;
    let path = decode_uri_component(&resolved_path(path))?;
    // `/D:/Notes/a.md` is a Windows path with a slash in front.
    let local = match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => &path[1..],
        _ => &path,
    };
    Some(match host.host_str() {
        Some(host) if !host.is_empty() => format!("//{host}{local}"),
        _ => local.to_owned(),
    })
}

/// Whether the link is a Markdown note on this computer.
#[must_use]
pub fn is_local_note_link(url: &str) -> bool {
    note_path(url).is_some()
}

fn note_path(url: &str) -> Option<String> {
    local_file_path_of(url).filter(|path| path.to_lowercase().ends_with(".md"))
}

/// Opens things outside the app.
pub trait Shell {
    /// Opens a file with the program the system has for it.
    fn open_path(&self, path: &str);
    /// Opens a page in the browser.
    fn open_external(&self, url: &str);
}

/// Opens an issue's link. A local file that is not a note opens nothing, because it could be a program.
pub fn open_external_issue_link(url: &str, shell: &dyn Shell) {
    if !url.starts_with("file:") {
        shell.open_external(url);
    } else if let Some(path) = note_path(url) {
        shell.open_path(&path);
    }
}
