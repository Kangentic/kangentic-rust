//! Node's `path` module, for a named operating system.
//!
//! `std::path` answers differently (it keeps `..`, and it follows the rules of the computer it was built
//! for), and the original compares and prints what Node makes of a path. A Windows path is also read on
//! Linux here, and a Linux path on Windows, because an agent can run on another computer than the app.

use crate::platform::Platform;
use kangentic_shared_domain::js;

/// Where a relative path starts. Only a path that is not absolute asks.
pub trait WorkingDirectory {
    /// The working directory. On Windows `drive` is `Some("C:")` when a path names a drive and no root, and
    /// the answer is then the working directory of that drive.
    fn working_directory(&self, drive: Option<&str>) -> String;
}

/// The directory this process works in.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessDirectory;

impl WorkingDirectory for ProcessDirectory {
    fn working_directory(&self, drive: Option<&str>) -> String {
        // Windows keeps one working directory for each drive, in a variable such as `=C:`.
        drive
            .and_then(|drive| std::env::var(format!("={drive}")).ok())
            .filter(|directory| !directory.is_empty())
            .or_else(|| {
                let directory = std::env::current_dir().ok()?;
                Some(directory.to_string_lossy().into_owned())
            })
            .unwrap_or_default()
    }
}

/// A fixed directory, for a test.
impl WorkingDirectory for str {
    fn working_directory(&self, _drive: Option<&str>) -> String {
        self.to_owned()
    }
}

const RESERVED_NAMES: [&str; 28] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

impl Platform {
    /// `path.sep`
    #[must_use]
    pub const fn separator(self) -> &'static str {
        if self.is_windows() { "\\" } else { "/" }
    }

    const fn is_separator(self, byte: u8) -> bool {
        byte == b'/' || (self.is_windows() && byte == b'\\')
    }

    /// `path.isAbsolute(path)`
    #[must_use]
    pub fn is_absolute(self, path: &str) -> bool {
        let bytes = path.as_bytes();
        match bytes.first() {
            None => false,
            Some(&first) if self.is_separator(first) => true,
            _ => {
                self.is_windows()
                    && has_drive(bytes)
                    && bytes.len() > 2
                    && self.is_separator(bytes[2])
            }
        }
    }

    /// `path.resolve(...parts)`, from this process's working directory.
    #[must_use]
    pub fn resolve(self, parts: &[&str]) -> String {
        self.resolve_from(&ProcessDirectory, parts)
    }

    /// `path.resolve(...parts)`
    #[must_use]
    pub fn resolve_from<D: WorkingDirectory + ?Sized>(
        self,
        directory: &D,
        parts: &[&str],
    ) -> String {
        if self.is_windows() {
            resolve_windows(directory, parts)
        } else {
            resolve_posix(directory, parts)
        }
    }

    /// `path.normalize(path)`
    #[must_use]
    pub fn normalize(self, path: &str) -> String {
        if self.is_windows() {
            normalize_windows(path)
        } else {
            normalize_posix(path)
        }
    }

    /// `path.join(...parts)`
    #[must_use]
    pub fn join(self, parts: &[&str]) -> String {
        let parts: Vec<&str> = parts
            .iter()
            .copied()
            .filter(|part| !part.is_empty())
            .collect();
        if parts.is_empty() {
            ".".to_owned()
        } else if self.is_windows() {
            join_windows(&parts)
        } else {
            normalize_posix(&parts.join("/"))
        }
    }

    /// `path.relative(from, to)`, from this process's working directory when one of them is relative.
    #[must_use]
    pub fn relative(self, from: &str, to: &str) -> String {
        self.relative_from(&ProcessDirectory, from, to)
    }

    /// `path.relative(from, to)`
    #[must_use]
    pub fn relative_from<D: WorkingDirectory + ?Sized>(
        self,
        directory: &D,
        from: &str,
        to: &str,
    ) -> String {
        if from == to {
            return String::new();
        }
        let from = self.resolve_from(directory, &[from]);
        let to = self.resolve_from(directory, &[to]);
        if self.is_windows() {
            relative_windows(&from, &to)
        } else {
            relative_posix(&from, &to)
        }
    }

    /// `path.dirname(path)`
    #[must_use]
    pub fn dirname(self, path: &str) -> String {
        let bytes = path.as_bytes();
        if bytes.is_empty() {
            return ".".to_owned();
        }
        // Where the root ends, or `None` when there is none.
        let mut root_end = None;
        if self.is_windows() {
            if bytes.len() == 1 {
                return if self.is_separator(bytes[0]) {
                    path
                } else {
                    "."
                }
                .to_owned();
            }
            if self.is_separator(bytes[0]) {
                root_end = Some(1);
                if let Some(unc) = unc_root(path) {
                    if unc.end == bytes.len() {
                        return path.to_owned();
                    }
                    root_end = Some(unc.end + 1);
                }
            } else if has_drive(bytes) {
                let rooted = bytes.len() > 2 && self.is_separator(bytes[2]);
                root_end = Some(if rooted { 3 } else { 2 });
            }
        } else if bytes[0] == b'/' {
            root_end = Some(1);
        }
        let start = if self.is_windows() {
            root_end.unwrap_or(0)
        } else {
            1
        };
        match self.last_part_start(bytes, start) {
            Some(end) if !self.is_windows() && end == 1 && bytes[0] == b'/' => "//".to_owned(),
            Some(end) => path[..end].to_owned(),
            None => root_end.map_or(".", |end| &path[..end]).to_owned(),
        }
    }

    /// The separator before the last part of a path, looking no further back than `start`.
    fn last_part_start(self, bytes: &[u8], start: usize) -> Option<usize> {
        let mut in_part = false;
        for index in (start..bytes.len()).rev() {
            if !self.is_separator(bytes[index]) {
                in_part = true;
            } else if in_part {
                return Some(index);
            }
        }
        None
    }

    /// Where the last part of a path starts and ends.
    fn name_bounds(self, path: &str) -> (usize, usize) {
        let first = if self.is_windows() && has_drive(path.as_bytes()) {
            2
        } else {
            0
        };
        let is_separator =
            |character: char| u8::try_from(character).is_ok_and(|byte| self.is_separator(byte));
        let end = first + path[first..].trim_end_matches(is_separator).len();
        let start = path[first..end]
            .rfind(is_separator)
            .map_or(first, |separator| first + separator + 1);
        (start, end)
    }

    /// `path.basename(path)`
    #[must_use]
    pub fn basename(self, path: &str) -> &str {
        let (start, end) = self.name_bounds(path);
        &path[start..end]
    }

    /// `path.basename(path, suffix)`
    #[must_use]
    pub fn basename_without<'path>(self, path: &'path str, suffix: &str) -> &'path str {
        if suffix == path {
            return "";
        }
        let (start, end) = self.name_bounds(path);
        let name = &path[start..end];
        let length = js::length(suffix);
        if length > js::length(name) && length <= js::length(path) && suffix.ends_with(name) {
            // Node is still inside the suffix when the name ends, and then keeps the slashes after the name.
            return &path[start..];
        }
        match name.strip_suffix(suffix) {
            // A name that is only the suffix keeps it.
            Some("") | None => name,
            Some(stem) => stem,
        }
    }

    /// `path.extname(path)`
    #[must_use]
    pub fn extname(self, path: &str) -> &str {
        let name = self.basename(path);
        match name.rfind('.') {
            None | Some(0) => "",
            Some(_) if name == ".." => "",
            Some(dot) => &name[dot..],
        }
    }
}

fn has_drive(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

const fn is_either_slash(byte: u8) -> bool {
    byte == b'/' || byte == b'\\'
}

/// A path's parts, with `.` gone and `..` applied. `..` above the start stays only in a relative path.
fn tidy(path: &str, relative: bool, separator: &str, is_separator: fn(u8) -> bool) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for part in path.split(|character: char| u8::try_from(character).is_ok_and(is_separator)) {
        match part {
            "" | "." => {}
            ".." if kept.last().is_some_and(|last| *last != "..") => {
                kept.pop();
            }
            ".." if !relative => {}
            _ => kept.push(part),
        }
    }
    kept.join(separator)
}

/// The start of a network path, `\\server\share`, or of a device path, `\\.\name`.
struct UncRoot<'path> {
    server: &'path str,
    share_start: usize,
    end: usize,
}

fn unc_root(path: &str) -> Option<UncRoot<'_>> {
    let bytes = path.as_bytes();
    if bytes.len() < 2 || !is_either_slash(bytes[0]) || !is_either_slash(bytes[1]) {
        return None;
    }
    let run = |from: usize, separators: bool| {
        bytes[from..]
            .iter()
            .position(|byte| is_either_slash(*byte) != separators)
            .map_or(bytes.len(), |length| from + length)
    };
    let server_end = run(2, false);
    if server_end == bytes.len() || server_end == 2 {
        return None;
    }
    let share_start = run(server_end, true);
    (share_start < bytes.len()).then(|| UncRoot {
        server: &path[2..server_end],
        share_start,
        end: run(share_start, false),
    })
}

/// Node takes the text before the colon. With no colon it takes all but the last UTF-16 unit, so `CONx`
/// counts as reserved too, and an emoji there leaves half of it behind.
fn is_reserved_name(path: &str, colon: Option<usize>) -> bool {
    let name = match colon {
        Some(colon) => &path[..colon],
        None => path
            .char_indices()
            .next_back()
            .filter(|(_, last)| last.len_utf16() == 1)
            .map_or("", |(last, _)| &path[..last]),
    };
    let name = name.to_uppercase();
    RESERVED_NAMES.contains(&name.as_str())
}

fn resolve_windows<D: WorkingDirectory + ?Sized>(directory: &D, parts: &[&str]) -> String {
    let mut device = String::new();
    let mut tail = String::new();
    let mut absolute = false;
    let given = parts.iter().rev().map(|part| Some((*part).to_owned()));
    for part in given.chain([None]) {
        let path = match part {
            Some(part) if part.is_empty() => continue,
            Some(part) => part,
            None if device.is_empty() => directory.working_directory(None),
            None => {
                let current = directory.working_directory(Some(&device));
                let other_drive = current
                    .get(..2)
                    .is_none_or(|drive| drive.to_lowercase() != device.to_lowercase());
                if other_drive && current.as_bytes().get(2) == Some(&b'\\') {
                    format!("{device}\\")
                } else {
                    current
                }
            }
        };
        let bytes = path.as_bytes();
        let mut root_end = 0;
        let mut path_device = String::new();
        let mut path_absolute = false;
        if bytes.first().copied().is_some_and(is_either_slash) {
            path_absolute = true;
            if bytes.len() == 1 || !is_either_slash(bytes[1]) {
                root_end = 1;
            } else if let Some(root) = unc_root(&path) {
                if root.server == "." || root.server == "?" {
                    path_device = format!("\\\\{}", root.server);
                    root_end = 4;
                } else {
                    path_device =
                        format!("\\\\{}\\{}", root.server, &path[root.share_start..root.end]);
                    root_end = root.end;
                }
            }
        } else if has_drive(bytes) {
            path[..2].clone_into(&mut path_device);
            path_absolute = bytes.len() > 2 && is_either_slash(bytes[2]);
            root_end = if path_absolute { 3 } else { 2 };
        }
        if !path_device.is_empty() {
            if device.is_empty() {
                device = path_device;
            } else if path_device.to_lowercase() != device.to_lowercase() {
                continue;
            }
        }
        if absolute {
            if !device.is_empty() {
                break;
            }
        } else {
            tail = format!("{}\\{tail}", &path[root_end..]);
            absolute = path_absolute;
            if absolute && !device.is_empty() {
                break;
            }
        }
    }
    let tail = tidy(&tail, !absolute, "\\", is_either_slash);
    let resolved = if absolute {
        format!("{device}\\{tail}")
    } else {
        format!("{device}{tail}")
    };
    if resolved.is_empty() {
        ".".to_owned()
    } else {
        resolved
    }
}

fn resolve_posix<D: WorkingDirectory + ?Sized>(directory: &D, parts: &[&str]) -> String {
    let mut resolved = String::new();
    let mut absolute = false;
    for part in parts.iter().rev().filter(|part| !part.is_empty()) {
        resolved = format!("{part}/{resolved}");
        absolute = part.starts_with('/');
        if absolute {
            break;
        }
    }
    if !absolute {
        let current = directory.working_directory(None);
        absolute = current.starts_with('/');
        resolved = format!("{current}/{resolved}");
    }
    let resolved = tidy(&resolved, !absolute, "/", |byte| byte == b'/');
    match (absolute, resolved.is_empty()) {
        (true, _) => format!("/{resolved}"),
        (false, true) => ".".to_owned(),
        (false, false) => resolved,
    }
}

fn normalize_posix(path: &str) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }
    let absolute = path.starts_with('/');
    let trailing = path.ends_with('/');
    let mut tail = tidy(path, !absolute, "/", |byte| byte == b'/');
    if tail.is_empty() {
        return match (absolute, trailing) {
            (true, _) => "/",
            (false, true) => "./",
            (false, false) => ".",
        }
        .to_owned();
    }
    if trailing {
        tail.push('/');
    }
    if absolute { format!("/{tail}") } else { tail }
}

fn normalize_windows(path: &str) -> String {
    let bytes = path.as_bytes();
    if bytes.is_empty() {
        return ".".to_owned();
    }
    // One UTF-16 unit, and not one byte: Node hands such a path back as it is.
    if path.chars().map(char::len_utf16).sum::<usize>() == 1 {
        return if path == "/" { "\\" } else { path }.to_owned();
    }
    let colon = path.find(':');
    let mut root_end = 0;
    let mut device: Option<String> = None;
    let mut absolute = false;
    if is_either_slash(bytes[0]) {
        absolute = true;
        if !is_either_slash(bytes[1]) {
            root_end = 1;
        } else if let Some(root) = unc_root(path) {
            if root.server == "." || root.server == "?" {
                device = Some(format!("\\\\{}", root.server));
                root_end = 4;
                let name = colon
                    .and_then(|colon| path.get(4..=colon))
                    .unwrap_or_default();
                if !name.is_empty() && is_reserved_name(name, Some(name.len() - 1)) {
                    device = Some(format!("\\\\?\\{name}"));
                    root_end = 4 + name.len();
                }
            } else if root.end == bytes.len() {
                return format!("\\\\{}\\{}\\", root.server, &path[root.share_start..]);
            } else {
                let share = &path[root.share_start..root.end];
                device = Some(format!("\\\\{}\\{share}", root.server));
                root_end = root.end;
            }
        }
    } else if let Some(colon) = colon.filter(|colon| *colon > 0) {
        if has_drive(bytes) {
            device = Some(path[..2].to_owned());
            absolute = bytes.len() > 2 && is_either_slash(bytes[2]);
            root_end = if absolute { 3 } else { 2 };
        } else if is_reserved_name(path, Some(colon)) {
            device = Some(path[..=colon].to_owned());
            root_end = colon + 1;
        }
    }
    let mut tail = tidy(&path[root_end..], !absolute, "\\", is_either_slash);
    if tail.is_empty() && !absolute {
        tail.push('.');
    }
    if !tail.is_empty() && bytes.last().copied().is_some_and(is_either_slash) {
        tail.push('\\');
    }
    // A relative path must not turn into one that Windows reads as a drive.
    if !absolute && device.is_none() && colon.is_some() {
        let before_separator = |(index, byte): (usize, &u8)| {
            *byte == b':' && bytes.get(index + 1).copied().is_none_or(is_either_slash)
        };
        if has_drive(tail.as_bytes()) || bytes.iter().enumerate().any(before_separator) {
            return format!(".\\{tail}");
        }
    }
    let device_text = device.as_deref().unwrap_or_default();
    if is_reserved_name(path, colon) {
        return format!(".\\{device_text}{tail}");
    }
    if absolute {
        format!("{device_text}\\{tail}")
    } else {
        format!("{device_text}{tail}")
    }
}

fn join_windows(parts: &[&str]) -> String {
    let mut joined = parts.join("\\");
    // A network path only when the first part was one. Otherwise its slashes become one.
    let slashes = |text: &str| {
        text.bytes()
            .take_while(|byte| is_either_slash(*byte))
            .count()
    };
    let first = parts.first().copied().unwrap_or_default();
    if !(slashes(first) == 2 && first.len() > 2) {
        let leading = slashes(&joined);
        if leading >= 2 {
            joined = format!("\\{}", &joined[leading..]);
        }
    }
    let reserved = |part: &str| {
        part.find(':')
            .is_some_and(|colon| is_reserved_name(part, Some(colon)))
    };
    if joined.split('\\').any(reserved) {
        return joined.replace('/', "\\");
    }
    normalize_windows(&joined)
}

/// UTF-16, because Node compares the lower-case texts and cuts the original ones at the same index.
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn relative_windows(from_path: &str, to_path: &str) -> String {
    let (from_lower, to_lower) = (from_path.to_lowercase(), to_path.to_lowercase());
    if from_path == to_path || from_lower == to_lower {
        return String::new();
    }
    let (from, to) = (units(&from_lower), units(&to_lower));
    let to_original = units(to_path);
    if units(from_path).len() != from.len() || to_original.len() != to.len() {
        return relative_by_part(from_path, to_path);
    }
    const SLASH: u16 = b'\\' as u16;
    let bounds = |path: &[u16]| {
        let start = path.iter().take_while(|unit| **unit == SLASH).count();
        let mut end = path.len();
        while end > start + 1 && path[end - 1] == SLASH {
            end -= 1;
        }
        (start, end)
    };
    let (from_start, from_end) = bounds(&from);
    let (to_start, to_end) = bounds(&to);
    let (from_length, to_length) = (from_end - from_start, to_end - to_start);
    let length = from_length.min(to_length);
    let mut common_separator: Option<usize> = None;
    let mut same = 0;
    while same < length && from[from_start + same] == to[to_start + same] {
        if from[from_start + same] == SLASH {
            common_separator = Some(same);
        }
        same += 1;
    }
    let text = |range: std::ops::Range<usize>| String::from_utf16_lossy(&to_original[range]);
    if same != length {
        if common_separator.is_none() {
            return to_path.to_owned();
        }
    } else {
        if to_length > length {
            if to[to_start + same] == SLASH {
                return text(to_start + same + 1..to_original.len());
            }
            if same == 2 {
                return text(to_start + same..to_original.len());
            }
        }
        if from_length > length {
            if from[from_start + same] == SLASH {
                common_separator = Some(same);
            } else if same == 2 {
                common_separator = Some(3);
            }
        }
    }
    let common = common_separator.unwrap_or(0);
    // One `..` for each folder left in `from`.
    let left = from.get(from_start + common + 1..from_end);
    let folders = left.map_or(0, |left| {
        1 + left.iter().filter(|unit| **unit == SLASH).count()
    });
    let mut rest = to_start + common;
    if folders == 0 && to_original.get(rest) == Some(&SLASH) {
        rest += 1;
    }
    vec![".."; folders].join("\\") + &text(rest.min(to_end)..to_end)
}

/// For a path whose length changes in lower case, such as one with a dotted capital I.
fn relative_by_part(from: &str, to: &str) -> String {
    let split = |path: &str| {
        let mut parts: Vec<String> = path.split('\\').map(str::to_owned).collect();
        if parts.last().is_some_and(String::is_empty) {
            parts.pop();
        }
        parts
    };
    let (from_parts, to_parts) = (split(from), split(to));
    let length = from_parts.len().min(to_parts.len());
    let same = (0..length)
        .find(|index| from_parts[*index].to_lowercase() != to_parts[*index].to_lowercase())
        .unwrap_or(length);
    if same == 0 {
        return to.to_owned();
    }
    let rest = to_parts[same..].join("\\");
    if same == length {
        if to_parts.len() > length {
            return rest;
        }
        if from_parts.len() > length {
            return "..\\".repeat(from_parts.len() - 1 - same) + "..";
        }
        return String::new();
    }
    "..\\".repeat(from_parts.len() - same) + &rest
}

fn relative_posix(from: &str, to: &str) -> String {
    let split = |path: &str| -> Vec<String> {
        let parts = path.split('/').filter(|part| !part.is_empty());
        parts.map(str::to_owned).collect()
    };
    let (from_parts, to_parts) = (split(from), split(to));
    let same = from_parts
        .iter()
        .zip(&to_parts)
        .take_while(|(from, to)| from == to)
        .count();
    let up = std::iter::repeat_n("..", from_parts.len() - same);
    let down = to_parts[same..].iter().map(String::as_str);
    up.chain(down).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    const PLATFORMS: [Platform; 2] = [Platform::Windows, Platform::Linux];

    #[test]
    fn takes_one_path_apart_as_node() {
        for platform in PLATFORMS {
            for case in load(env!("CARGO_MANIFEST_DIR"), &format!("node-path-{platform}")) {
                let path: String = case.argument(0);
                case.assert_returns(&(
                    platform.normalize(&path),
                    platform.is_absolute(&path),
                    platform.dirname(&path),
                    platform.basename(&path),
                    platform.extname(&path),
                    platform.basename_without(&path, ".gz"),
                    platform.basename_without(&path, "app"),
                ));
            }
        }
    }

    #[test]
    fn takes_a_suffix_off_as_node() {
        for platform in PLATFORMS {
            for case in load(
                env!("CARGO_MANIFEST_DIR"),
                &format!("node-path-suffix-{platform}"),
            ) {
                let (path, suffix): (String, String) = (case.argument(0), case.argument(1));
                case.assert_returns(&platform.basename_without(&path, &suffix));
            }
        }
    }

    #[test]
    fn compares_two_paths_as_node() {
        for platform in PLATFORMS {
            for case in load(
                env!("CARGO_MANIFEST_DIR"),
                &format!("node-path-relative-{platform}"),
            ) {
                let directory: String = case.argument(0);
                let (from, to): (String, String) = (case.argument(1), case.argument(2));
                case.assert_returns(&(
                    platform.relative_from(directory.as_str(), &from, &to),
                    platform.relative_from(directory.as_str(), &to, &from),
                ));
            }
        }
    }

    #[test]
    fn joins_and_resolves_parts_as_node() {
        for platform in PLATFORMS {
            for case in load(
                env!("CARGO_MANIFEST_DIR"),
                &format!("node-path-join-{platform}"),
            ) {
                let directory: String = case.argument(0);
                let parts: Vec<String> = (1..)
                    .map_while(|index| case.raw_argument(index)?.as_str().map(str::to_owned))
                    .collect();
                let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                case.assert_returns(&(
                    platform.join(&parts),
                    platform.resolve_from(directory.as_str(), &parts),
                ));
            }
        }
    }

    /// A working directory that is not absolute is what is left when the system names none. The answers are
    /// Node's, with `process.cwd` held to the same text.
    #[test]
    fn resolves_and_compares_from_a_working_directory_that_has_no_root_as_node() {
        let windows = Platform::Windows;
        assert_eq!(windows.resolve_from("rel", &["C:a"]), r"C:rel\a");
        assert_eq!(windows.resolve_from("", &["."]), ".");
        for (from, to, expected) in [
            ("C:", "C:a", "a"),
            ("C:a", "C:", ""),
            (r"C:a\b", "C:", ".."),
            // Lower case makes this capital I longer, so the two are compared part by part.
            ("C:\\\u{130}\\", r"C:\", ".."),
            ("C:\\\u{130}", "C:\\\u{130}\\x", "x"),
            ("\\\\s\\\u{130}\\a", "\\\\s\\\u{130}", ".."),
        ] {
            let relative = windows.relative_from("", from, to);
            assert_eq!(relative, expected, "{from} to {to}");
        }
        // Two spellings of one folder, which resolving never leaves.
        assert_eq!(relative_by_part("C:\\\u{130}", "C:\\\u{130}\\"), "");
    }
}
