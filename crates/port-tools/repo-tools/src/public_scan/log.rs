//! What the output of `git log -p` shows, and where.

use regex::Regex;

use super::line::{Kind, LineReader};
use crate::patterns::{looking, pattern};

/// The folder of the private notes.
const FOLDER: &str = "port/";
/// The format that `LogReader` reads: a commit, its people and its text.
pub const LOG: &str = "--format=%x01%H%x1f%an %ae %cn %ce%n%B%n%x02";

/// Line 0 is the name of a file, or the people of a commit. `file` is none for the text of a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub commit: String,
    pub file: Option<String>,
    pub line: usize,
    pub kind: Kind,
    pub is_ref: bool,
    pub is_before: bool,
}

struct Shapes {
    key_line: Regex,
    hunk: Regex,
    both: fancy_regex::Regex,
    name: Regex,
}

/// Reads the output of `git log -p` line by line, with the format of `LOG`.
pub struct LogReader<'r> {
    read: &'r LineReader,
    is_before: bool,
    pub found: Vec<Finding>,
    shapes: Shapes,
    commit: String,
    file: Option<String>,
    name_above: String,
    line: usize,
    is_text: bool,
    /// How many lines the hunk still adds and takes. A line that looks like a header is content as long as one is left.
    added: usize,
    taken: usize,
    /// In how many more lines the key below a head may begin.
    lines_to_key: i32,
}

fn is_key_head(line: &str) -> bool {
    line.split("-----BEGIN ").skip(1).any(|rest| {
        rest.find("PRIVATE KEY-----").is_some_and(|end| {
            rest[..end]
                .bytes()
                .all(|one| one == b' ' || one.is_ascii_uppercase())
        })
    })
}

impl<'r> LogReader<'r> {
    pub fn new(read: &'r LineReader, is_before: bool) -> Self {
        Self {
            read,
            is_before,
            found: Vec::new(),
            shapes: Shapes {
                key_line: pattern(r#"^[\s"'`]*[A-Za-z0-9+/=]{60}"#),
                hunk: pattern(r"^@@ -[0-9]+(?:,([0-9]+))? \+([0-9]+)(?:,([0-9]+))? @@"),
                both: looking(r#"^diff --git "?a/(.*?)"? "?b/\1"?$"#),
                name: pattern(r#"^\+\+\+ "?b/(.*?)"?\t?$"#),
            },
            commit: String::new(),
            file: None,
            name_above: String::new(),
            line: 0,
            is_text: false,
            added: 0,
            taken: 0,
            lines_to_key: 0,
        }
    }

    fn is_left_out(&self) -> bool {
        self.is_before
            && self
                .file
                .as_deref()
                .is_some_and(|file| file.starts_with(FOLDER))
    }

    fn push(&mut self, line: usize, kind: Kind) {
        let (commit, file) = (self.commit.clone(), self.file.clone());
        self.found.push(Finding {
            commit,
            file,
            line,
            kind,
            is_ref: false,
            is_before: self.is_before,
        });
    }

    fn look_at(&mut self, text: &str) {
        let mut kinds = self.read.read(text, self.file.as_deref());
        self.lines_to_key -= 1;
        if is_key_head(text) {
            self.lines_to_key = 5;
        } else if self.lines_to_key > 0
            && self.shapes.key_line.is_match(text)
            && !self.read.in_order.is_match(text)
        {
            self.lines_to_key = 0;
            if !kinds.contains(&Kind::Key) {
                kinds.push(Kind::Key);
            }
        }
        for kind in kinds {
            self.push(self.line, kind);
        }
    }

    fn take_name(&mut self, name: String) {
        if self.file.as_ref() == Some(&name) {
            return;
        }
        self.file = Some(name.clone());
        if self.is_left_out() {
            return;
        }
        if name.starts_with(FOLDER) {
            self.push(0, Kind::NotesFile);
        }
        for kind in self.read.read(&name, Some(&name)) {
            if kind != Kind::Notes {
                self.push(0, kind);
            }
        }
    }

    pub fn take(&mut self, text: &str) {
        if let Some(head) = text.strip_prefix('\u{1}') {
            let mut parts = head.split('\u{1f}');
            self.commit = parts.next().unwrap_or_default().to_owned();
            (self.file, self.line, self.is_text, self.lines_to_key) = (None, 0, true, 0);
            // An address belongs to every commit, so only a name of the list counts here.
            if self
                .read
                .read(parts.next().unwrap_or_default(), None)
                .contains(&Kind::Name)
            {
                self.push(0, Kind::Name);
            }
        } else if self.is_text {
            if text == "\u{2}" {
                self.is_text = false;
            } else {
                self.line += 1;
                self.look_at(text);
            }
        } else if self.added > 0 && text.starts_with('+') {
            if !self.is_left_out() {
                self.look_at(&text[1..]);
            }
            self.added -= 1;
            self.line += 1;
        } else if self.taken > 0 && text.starts_with('-') {
            self.taken -= 1;
        } else {
            self.take_header(text);
        }
    }

    fn take_header(&mut self, text: &str) {
        if let Some(hunk) = self.shapes.hunk.captures(text) {
            let number = |index: usize, other| {
                hunk.get(index)
                    .map_or(other, |one| one.as_str().parse().unwrap_or(other))
            };
            (self.taken, self.added, self.line, self.lines_to_key) =
                (number(1, 1), number(3, 1), number(2, 0), 0);
        } else if text.starts_with("diff --git ") {
            if let Ok(Some(both)) = self.shapes.both.captures(text) {
                self.name_above = both.get(1).map_or("", |one| one.as_str()).to_owned();
            }
        } else if text.starts_with("new file mode ") {
            // A picture and an empty file have no line with their name but the first.
            self.take_name(self.name_above.clone());
        } else if let Some(name) = self
            .shapes
            .name
            .captures(text)
            .map(|found| found[1].to_owned())
        {
            self.take_name(name);
        }
    }
}
