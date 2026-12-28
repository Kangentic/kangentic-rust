//! `blame.ts`: who wrote each line of a file.

use jiff::Timestamp;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use kangentic_shared_types::{GitBlameInput, GitBlameLine, GitBlameResult};

use crate::git::Git;
use crate::git_command_error::lines;
use crate::git_version::number;

/// The groups of `/^([0-9a-f]{40}) \d+ (\d+)/`: a commit, and the number of the line in the file now.
///
/// 40 digits only, so in a repository with SHA-256 ids the original finds no lines. Kept.
fn blame_header(line: &str) -> Option<(&str, &str)> {
    let (hash, rest) = line.split_at_checked(40)?;
    let is_hash = hash
        .bytes()
        .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'));
    let (before, after) = rest
        .strip_prefix(' ')
        .filter(|_| is_hash)?
        .split_once(' ')?;
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    let is_number = !before.is_empty() && before.bytes().all(|digit| digit.is_ascii_digit());
    (is_number && digits > 0).then_some((hash, &after[..digits]))
}

/// The furthest a date of JavaScript goes from 1970, in milliseconds.
const LAST_DATE: i64 = 8_640_000_000_000_000;
/// 400 years, after which the calendar repeats.
const CYCLE: i64 = 146_097 * 86_400_000;

/// `new Date(seconds * 1000).toISOString()`. `None` for a time no date can hold, where the original throws.
fn iso_date(seconds: f64) -> Option<String> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a date drops the part below a millisecond, and a number that is too big is no date"
    )]
    let milliseconds = (seconds * 1000.0) as i64;
    if !(-LAST_DATE..=LAST_DATE).contains(&milliseconds) {
        return None;
    }
    // A date of jiff ends with the year 9999, so the text is that of the same day between 1970 and 2369.
    let same_day = Timestamp::from_millisecond(milliseconds.rem_euclid(CYCLE)).ok()?;
    let text = js::to_iso_string(same_day);
    let (year, rest) = text.split_once('-')?;
    let year = year.parse::<i64>().ok()? + 400 * milliseconds.div_euclid(CYCLE);
    Some(match year {
        0..=9999 => format!("{year:04}-{rest}"),
        _ => format!("{year:+07}-{rest}"),
    })
}

/// `parseBlamePorcelain(stdout)`. `None` where the original throws, for a time no date can hold.
#[must_use]
pub fn parse_blame_porcelain(stdout: &str) -> Option<Vec<GitBlameLine>> {
    let mut result = Vec::new();
    let mut raw_lines = lines(stdout);
    while let Some(line) = raw_lines.next() {
        let Some((hash, line_number)) = blame_header(line) else {
            continue;
        };
        let mut author = "";
        let mut author_time = None;
        // Up to the line of the file itself, which starts with a tab.
        for detail in raw_lines.by_ref() {
            if detail.starts_with('\t') {
                break;
            }
            if let Some(name) = detail.strip_prefix("author ") {
                author = name;
            } else if let Some(time) = detail.strip_prefix("author-time ") {
                author_time = Some(number(time)).filter(|time| time.is_finite());
            }
        }
        let is_uncommitted = hash.bytes().all(|digit| digit == b'0');
        let date = match author_time.filter(|_| !is_uncommitted) {
            Some(seconds) => iso_date(seconds)?,
            None => String::new(),
        };
        result.push(GitBlameLine {
            line: Number::new(number(line_number)),
            hash: hash.to_owned(),
            short_hash: hash[..7].to_owned(),
            author: if is_uncommitted {
                "Uncommitted"
            } else {
                author
            }
            .to_owned(),
            date,
        });
    }
    Some(result)
}

impl Git {
    /// `getBlame(input)`. No lines for a file git cannot tell about.
    pub async fn get_blame(&self, input: &GitBlameInput) -> GitBlameResult {
        let folder = input.worktree_path.as_ref().unwrap_or(&input.project_path);
        let read = async {
            let client = self.git_at(folder).await.ok()?;
            let args = ["blame", "--line-porcelain", "--", &input.file_path];
            parse_blame_porcelain(&client.raw(&args).await.ok()?)
        };
        GitBlameResult {
            lines: read.await.unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Repository, real_git};
    use kangentic_agent_common::js_regex::JsRegex;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_what_blame_prints() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "blame") {
            case.assert_returns(&parse_blame_porcelain(&case.argument::<String>(0)));
        }
        let header = format!("{} 1 1 1\nauthor-time 1e300\n\tx", "a".repeat(40));
        assert_eq!(parse_blame_porcelain(&header), None);
    }

    #[test]
    fn reads_a_header_as_the_pattern_does() {
        let pattern = JsRegex::new(r"^([0-9a-f]{40}) \d+ (\d+)", "");
        let hashes = [
            "a".repeat(40),
            "0".repeat(39),
            "A".repeat(40),
            "é".repeat(20),
            "b".repeat(41),
        ];
        for hash in hashes {
            for rest in [
                "", " ", " 1", " 1 ", " 1 2", " 12 34 5", " 1 2x", " x 2", "  2", " 1  2", " 1 -2",
            ] {
                let line = hash.clone() + rest;
                let group = |index| pattern.group(&line, index);
                assert_eq!(blame_header(&line), group(1).zip(group(2)), "{line}");
            }
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn blames_a_real_file() {
        let repository = Repository::new();
        repository.write("-a b.txt", b"one\ntwo\n");
        repository.commit("first");
        repository.write("-a b.txt", b"one\ntwo\nthree\n");
        let git = real_git();
        let blame = async |file: &str| {
            let input = GitBlameInput {
                worktree_path: Some(repository.path()),
                project_path: "/no/such/project".to_owned(),
                file_path: file.to_owned(),
            };
            git.get_blame(&input).await.lines
        };
        let found = blame("-a b.txt").await;
        let authors: Vec<&str> = found.iter().map(|line| line.author.as_str()).collect();
        assert_eq!(authors, ["Dev", "Dev", "Uncommitted"]);
        assert!(
            repository
                .git(&["rev-parse", "HEAD"])
                .starts_with(&found[0].hash)
        );
        assert_eq!(blame("none.txt").await, []);
    }
}
