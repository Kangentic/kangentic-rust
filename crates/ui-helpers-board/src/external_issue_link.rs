//! What a click on an imported issue's link opens: a page in the browser, or a note on this computer.

use url::Url;

/// `decodeURIComponent(text)`, or `None` where it throws: a `%` that is not an escape, or bytes that are no text.
fn decode_uri_component(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut left = text.bytes();
    while let Some(byte) = left.next() {
        bytes.push(if byte == b'%' {
            let mut digit = || char::from(left.next()?).to_digit(16);
            u8::try_from(digit()? * 16 + digit()?).ok()?
        } else {
            byte
        });
    }
    String::from_utf8(bytes).ok()
}

/// The path a `file:` link names, with forward slashes, or `None` for any other text.
#[must_use]
pub fn local_file_path_of(url: &str) -> Option<String> {
    if !url.starts_with("file:") {
        return None;
    }
    let parsed = Url::parse(url).ok()?;
    let mut path = parsed.path().to_owned();
    // A browser reads `D|` as `D:`, and the library leaves it.
    if let [b'/', drive, b'|'] | [b'/', drive, b'|', b'/', ..] = path.as_bytes()
        && drive.is_ascii_alphabetic()
    {
        path.replace_range(2..3, ":");
    }
    let path = decode_uri_component(&path)?;
    // `/D:/Notes/a.md` is a Windows path with a slash in front.
    let local = match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => &path[1..],
        _ => &path,
    };
    Some(match parsed.host_str() {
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
