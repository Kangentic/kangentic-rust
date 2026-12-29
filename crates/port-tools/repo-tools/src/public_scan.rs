//! Reads what a commit or a push would show to everybody: the texts of the commits, the lines they add
//! and the names of the files. It stops what must not be public. A finding names the place and the kind,
//! and never prints what it found.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thiserror::Error;

use crate::git::answer;
use line::{Kind, LineReader, List, NoPattern};
use log::{Finding, LOG, LogReader};

pub mod line;
pub mod log;

pub const HELP: &str = "\
cargo tools public-scan --staged --message <file>       what the next commit would hold
cargo tools public-scan <from>..<to>                    the commits of a range
cargo tools public-scan --push                          what a push of main to origin would send, and whether it may go there
cargo tools public-scan --pre-push <remote> <address>   the same for .husky/pre-push, which hands in the refs

It ends with 0 when nothing stops, 1 when something does, and 2 when it could not look.

The names of other projects, and the sentences that tell of a weak spot, are in no file of this repo, because a
list of them would publish them. They stand in ~/.config/kangentic-rust/public-scan.json, or where
`git config kangentic.publicScanList` says:
  { \"names\": [\"Some-Project\"], \"weakSpots\": [\"a regular expression\"] }
Without that file it could not look, in a checkout that still has the old history. Any other checkout has none of
those names to give away, so there it looks for all the rest and says so.";

/// The last commit that the desktop repo has too. All of it is public.
pub const COPY: &str = "ce556826c5b18db34fb0f5e507440814ce73cd76";
/// The first commit after it in the history that was never cleaned.
pub const FIRST_UNCLEANED: &str = "772d1aa6f5866e9f49f31599a4d563016664b6d5";

#[derive(Debug, Error)]
enum ScanError {
    #[error("say what to read\n{HELP}")]
    NoOption,
    #[error("{0} does not answer")]
    NoAnswer(String),
    #[error("git {0} failed")]
    Git(String),
    #[error("{0}")]
    File(#[from] std::io::Error),
    #[error(
        "the list of names outside the repo cannot be read ({0}). `cargo tools public-scan` says where it is and what it holds"
    )]
    List(String),
}

/// Whether a push of `tip` may go to a remote whose `main` is `there`, or none when it has none.
pub fn may_go_there(tip: &str, there: Option<&str>, contains: impl Fn(&str, &str) -> bool) -> bool {
    !contains(tip, FIRST_UNCLEANED) || there.is_some_and(|there| contains(there, FIRST_UNCLEANED))
}

/// What the reader needs, whatever the person has set. With lines between two hunks it would count wrong and take the
/// head of the next file for a line of this one.
const DIFF: [&str; 12] = [
    "-c",
    "core.quotepath=false",
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "-c",
    "diff.srcPrefix=a/",
    "-c",
    "diff.dstPrefix=b/",
    "-c",
    "diff.interHunkContext=0",
];
// A file that moved is read whole: what it was called before may be a place nobody looked at.
const SHOWN: [&str; 6] = [
    "-p",
    "-U0",
    "--no-renames",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
];

fn git(words: &[&str]) -> Result<String, ScanError> {
    answer(words).ok_or_else(|| ScanError::Git(words.join(" ")))
}

/// Whether `commit` is `tip` or behind it.
fn contains(tip: &str, commit: &str) -> bool {
    answer(&["merge-base", "--is-ancestor", commit, tip]).is_some()
}

struct Scan<'r> {
    read: &'r LineReader,
    findings: Vec<Finding>,
    is_refused: bool,
}

struct Push<'a> {
    tip: &'a str,
    remote: &'a str,
    /// Where the push goes, which can be another place than the one a fetch from `remote` asks.
    address: &'a str,
    branch: &'a str,
    to: &'a str,
}

impl Scan<'_> {
    fn scan(&mut self, words: &[&str], is_before: bool, start: &[String]) -> Result<(), ScanError> {
        let name = words
            .iter()
            .find(|word| !word.starts_with('-') && !word.contains('='))
            .unwrap_or(&"");
        let failed = || ScanError::Git((*name).to_owned());
        let mut reader = LogReader::new(self.read, is_before);
        for line in start {
            reader.take(line);
        }
        let mut child = Command::new("git")
            .args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| failed())?;
        if let Some(stdout) = child.stdout.take() {
            let mut stdout = BufReader::with_capacity(1 << 16, stdout);
            let mut bytes = Vec::new();
            // By the line feed alone. A carriage return in the middle of a line, as a terminal writes it, ends none.
            while stdout.read_until(b'\n', &mut bytes)? > 0 {
                let line = bytes.strip_suffix(b"\n").unwrap_or(&bytes);
                reader.take(&String::from_utf8_lossy(
                    line.strip_suffix(b"\r").unwrap_or(line),
                ));
                bytes.clear();
            }
        }
        self.findings.append(&mut reader.found);
        if child.wait().is_ok_and(|status| status.success()) {
            Ok(())
        } else {
            Err(failed())
        }
    }

    fn scan_range(&mut self, range: &str) -> Result<(), ScanError> {
        // Behind two dots or three. No name begins with one.
        let tip = range
            .split("..")
            .last()
            .map(|tip| tip.trim_start_matches('.'))
            .filter(|tip| !tip.is_empty())
            .unwrap_or("HEAD");
        let before = self.findings.len();
        let words = [
            &DIFF[..],
            &["log", "--reverse", "--diff-merges=first-parent"],
            &SHOWN,
            &[LOG, range, "--"],
        ]
        .concat();
        self.scan(&words, contains(tip, FIRST_UNCLEANED), &[])?;
        // An old version of a file may name one of the notes, which leads nowhere. The last one may not.
        let mut named: HashMap<String, bool> = HashMap::new();
        for file in self.findings[before..]
            .iter()
            .filter(|one| one.kind == Kind::Notes)
            .filter_map(|one| one.file.clone())
        {
            if named.contains_key(&file) {
                continue;
            }
            // Git writes a name with such a character in another way, so it cannot be asked for.
            let is_named = file.contains('\\')
                || answer(&["show", &format!("{tip}:{file}")]).is_some_and(|text| {
                    text.split('\n')
                        .any(|line| self.read.read(line, Some(&file)).contains(&Kind::Notes))
                });
            named.insert(file, is_named);
        }
        let new = self.findings.split_off(before);
        self.findings.extend(new.into_iter().filter(|one| {
            one.kind != Kind::Notes
                || one
                    .file
                    .as_ref()
                    .is_none_or(|file| named.get(file).copied().unwrap_or(false))
        }));
        Ok(())
    }

    fn scan_push(
        &mut self,
        Push {
            tip,
            remote,
            address,
            branch,
            to,
        }: &Push,
    ) -> Result<(), ScanError> {
        let listed = answer(&["ls-remote", address, "refs/heads/main"])
            .ok_or_else(|| ScanError::NoAnswer((*remote).to_owned()))?;
        let there = listed.split_whitespace().next();
        if !may_go_there(tip, there, contains) {
            eprintln!(
                "public-scan: REFUSED. {branch} has the history that was never cleaned, and {remote} does not have that yet. Push nothing there"
            );
            self.is_refused = true;
            return Ok(());
        }
        let is_before = contains(tip, FIRST_UNCLEANED);
        // The archive of the old history takes it as it was. It has that history, or this line is not reached.
        if to.starts_with("refs/archive/") && is_before {
            return Ok(());
        }
        let text = if answer(&["cat-file", "-t", tip]).as_deref() == Some("tag") {
            git(&["cat-file", "tag", tip])?
                .split_once("\n\n")
                .map(|(_, text)| text.to_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let mut kinds = self.read.read(&text, None);
        if self.read.read(to, None).contains(&Kind::Name) && !kinds.contains(&Kind::Name) {
            kinds.push(Kind::Name);
        }
        for kind in kinds {
            self.findings.push(Finding {
                commit: (*tip).to_owned(),
                file: None,
                line: 0,
                kind,
                is_ref: true,
                is_before,
            });
        }
        // What the remote has already does not go up again, also for a branch that left main a while ago.
        let base = there
            .and_then(|there| answer(&["merge-base", there, tip]))
            .filter(|base| !base.is_empty());
        self.scan_range(&format!("{}..{tip}", base.as_deref().unwrap_or(COPY)))
    }

    fn run(&mut self, options: &[String]) -> Result<(), ScanError> {
        let words: Vec<&str> = options.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["--staged", rest @ ..] => {
                let mut start = vec!["\u{1}".to_owned()];
                match rest {
                    [] => {}
                    ["--message", file] => {
                        let text = std::fs::read(file)?;
                        start.extend(
                            String::from_utf8_lossy(&text)
                                .split('\n')
                                .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned()),
                        );
                    }
                    _ => return Err(ScanError::NoOption),
                }
                start.push("\u{2}".to_owned());
                self.scan(
                    &[&DIFF[..], &["diff", "--cached"], &SHOWN].concat(),
                    contains("HEAD", FIRST_UNCLEANED),
                    &start,
                )
            }
            ["--push", ..] => {
                let tip = git(&["rev-parse", "refs/heads/main"])?;
                let address = git(&["remote", "get-url", "--push", "origin"])?;
                self.scan_push(&Push {
                    tip: &tip,
                    remote: "origin",
                    address: &address,
                    branch: "main",
                    to: "refs/heads/main",
                })
            }
            ["--pre-push", remote, rest @ ..] => {
                let mut input = Vec::new();
                std::io::stdin().read_to_end(&mut input)?;
                for line in String::from_utf8_lossy(&input)
                    .split('\n')
                    .filter(|line| !line.is_empty())
                {
                    let mut parts = line.split(' ');
                    let mut next = || parts.next().unwrap_or_default();
                    let (branch, tip, to) = (next(), next(), next());
                    // Only zeros stand for a branch that is deleted.
                    if tip.is_empty() || tip.bytes().any(|one| one != b'0') {
                        self.scan_push(&Push {
                            tip,
                            remote,
                            address: rest.first().unwrap_or(remote),
                            branch,
                            to,
                        })?;
                    }
                }
                Ok(())
            }
            [range] if range.contains("..") => self.scan_range(range),
            _ => Err(ScanError::NoOption),
        }
    }

    /// Prints what was found, and gives what the program ends with.
    fn report(&self) -> u8 {
        // The name of a file can be the finding itself.
        let is_private = |words: &str| {
            self.read
                .read(words, Some(words))
                .iter()
                .any(|kind| *kind != Kind::Notes)
        };
        let shown = |file: &str| {
            if !is_private(file) {
                return file.to_owned();
            }
            let masked = file
                .split('/')
                .map(|part| if is_private(part) { "***" } else { part })
                .collect::<Vec<_>>()
                .join("/");
            if is_private(&masked) {
                "***".to_owned()
            } else {
                masked
            }
        };
        let mut text = String::new();
        let mut stops = 0;
        for one in &self.findings {
            let about = match (&one.file, one.line) {
                (Some(file), 0) => format!("{}, its name", shown(file)),
                (Some(file), line) => format!("{}:{line}", shown(file)),
                (None, _) if one.is_ref => {
                    "the name of the branch or tag, or the text of the tag".to_owned()
                }
                (None, 0) => "author or committer".to_owned(),
                (None, line) => format!("text, line {line}"),
            };
            let is_later = one.is_before && one.kind.is_for_later();
            stops += usize::from(!is_later);
            let commit: String = one.commit.chars().take(10).collect();
            let gap = if commit.is_empty() { "" } else { " " };
            text += &format!(
                "{}  {commit}{gap}{about}  {}\n",
                if is_later { "later" } else { "STOP" },
                one.kind.says()
            );
        }
        let later = self.findings.len() - stops;
        if later > 0 {
            text += &format!(
                "public-scan: {later} of these stop nothing today. The clean start leaves them out, and new texts do without them\n"
            );
        }
        let failed = stops > 0 || self.is_refused;
        println!(
            "{text}Public scan: {}",
            if failed { "failed" } else { "passed" }
        );
        u8::from(failed)
    }
}

/// None when there is no such file. An error never repeats what the file holds.
fn read_list(place: &Path) -> Result<Option<List>, ScanError> {
    let no_json = || ScanError::List(NoPattern.to_string());
    let text = match std::fs::read(place) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        read => read.map_err(|error| ScanError::List(error.kind().to_string()))?,
    };
    let list: serde_json::Value = serde_json::from_slice(&text).map_err(|_| no_json())?;
    // One entry that is no text makes the whole list unread. Left out, nobody would know that it is not looked for.
    let texts = |name: &str| -> Option<Vec<String>> {
        let list = list[name].as_array()?.iter();
        list.map(|one| one.as_str().map(str::to_owned)).collect()
    };
    match (texts("names"), texts("weakSpots")) {
        (Some(names), Some(weak_spots)) => Ok(Some(List { names, weak_spots })),
        _ => Err(ScanError::List(
            "it needs \"names\" and \"weakSpots\", each a list of texts".into(),
        )),
    }
}

/// Whose computer this is, as a home folder calls them.
fn user_name() -> String {
    let named = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" });
    let home = || {
        Some(
            std::env::home_dir()?
                .file_name()?
                .to_string_lossy()
                .into_owned(),
        )
    };
    named
        .ok()
        .filter(|name| !name.is_empty())
        .or_else(home)
        .unwrap_or_default()
}

fn reader() -> Result<LineReader, ScanError> {
    let place = answer(&["config", "kangentic.publicScanList"]).filter(|place| !place.is_empty());
    let place = place.map_or_else(
        || {
            std::env::home_dir()
                .unwrap_or_default()
                .join(".config/kangentic-rust/public-scan.json")
        },
        PathBuf::from,
    );
    let list = match read_list(&place)? {
        Some(list) => list,
        None if answer(&["cat-file", "-e", FIRST_UNCLEANED]).is_none() => {
            println!(
                "public-scan: there is no list of names here, so it looks for everything else"
            );
            List::default()
        }
        None => return Err(ScanError::List("it is not there".into())),
    };
    LineReader::new(&list, &user_name()).map_err(|error| ScanError::List(error.to_string()))
}

/// Gives what the program ends with.
pub fn run(options: &[String]) -> u8 {
    let is_asked = if options.is_empty() {
        Err(ScanError::NoOption)
    } else {
        Ok(())
    };
    let ended = is_asked.and_then(|()| reader()).and_then(|read| {
        let mut scan = Scan {
            read: &read,
            findings: Vec::new(),
            is_refused: false,
        };
        scan.run(options)?;
        Ok(scan.report())
    });
    ended.unwrap_or_else(|error| {
        eprintln!("public-scan: {error}");
        2
    })
}
