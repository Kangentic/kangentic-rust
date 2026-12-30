//! Builds what all finders of a code review read: one file with every changed line of a branch, and the list of the
//! files that were already changed before the review began.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use indexmap::{IndexMap, IndexSet};

use crate::error::{ToolError, of_file};
use crate::git::git_says;
use crate::patterns::pattern;
use change::{ChangeRecord, Hunk};
use pack::{Entry, Pack};

mod change;
mod pack;
mod render;

pub const HELP: &str = "\
cargo tools review-pack [<base>] [--body-cap <bytes>] [--out-dir <folder>] [--shard-lines <lines>]

  <base>          a branch, such as main. Without it only what is not committed counts
  --body-cap      how many bytes of whole files the pack may hold. With 0 every file is shown by its hunks alone
  --out-dir       where both files go. It is made when it is missing. Without it that is .kangentic/ of the repo
  --shard-lines   prints a line `shards:` too: the head that every finder reads, and then ranges of at most so many
                  lines. A range begins on a heading and never splits a section. A longer section is a range of its own

It writes REVIEW_PACK.tmp.md, and REVIEW_PREEXISTING_DIRTY.tmp with one path in each line. It prints a summary and
never the pack. The code-review skill reads two of its lines: `paths:`, which has every changed file, and `shards:`.";

const PACK: &str = "REVIEW_PACK.tmp.md";
const DIRTY: &str = "REVIEW_PREEXISTING_DIRTY.tmp";
const BODY_CAP: usize = 200 * 1024;
/// A larger file is not read.
const FILE_CAP: u64 = 1024 * 1024;

/// The pack depends on the change alone and not on the settings of whoever makes it. Each of these can change it
/// without an error: a prefix that is not `a/` and `b/` hides every file from the reader, lines between two hunks count
/// as added, and without renames a file that moved and changed counts as two. Past 1,000 files git gives up on them,
/// unless the limit is higher.
const SETTINGS: [&str; 9] = [
    "core.quotepath=false",
    "diff.mnemonicPrefix=false",
    "diff.noprefix=false",
    "diff.srcPrefix=a/",
    "diff.dstPrefix=b/",
    "diff.context=3",
    "diff.interHunkContext=0",
    "diff.renames=true",
    "diff.renameLimit=30000",
];

fn git(words: &[&str]) -> Result<String, ToolError> {
    let settings = SETTINGS.iter().flat_map(|setting| ["-c", setting]);
    let words: Vec<&str> = settings.chain(words.iter().copied()).collect();
    let answer = git_says(Path::new("."), &words)?;
    Ok(answer.replace("\r\n", "\n"))
}

/// A program that `diff.external` or a `textconv` names would write other text than the change, and colors would hide the
/// lines from whoever reads them here. No `-c` can turn the first two off.
fn git_diff(words: &[&str]) -> Result<String, ToolError> {
    git(&[
        &["diff", "--no-ext-diff", "--no-textconv", "--no-color"],
        words,
    ]
    .concat())
}

struct Options {
    base: String,
    body_cap: usize,
    out_dir: Option<String>,
    shard_lines: Option<usize>,
}

fn options(words: &[String]) -> Result<Options, &'static str> {
    let mut options = Options {
        base: String::new(),
        body_cap: BODY_CAP,
        out_dir: None,
        shard_lines: None,
    };
    let number = |value: Option<&String>| {
        let value = value.filter(|value| !value.is_empty())?;
        let is_number = value.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then(|| value.parse().unwrap_or(usize::MAX))
    };
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--body-cap" => {
                options.body_cap = number(words.next())
                    .ok_or("--body-cap needs a non-negative integer byte count")?;
            }
            "--out-dir" => {
                // A flag there means that the folder was left out.
                let folder = words
                    .next()
                    .filter(|word| !word.trim().is_empty() && !word.starts_with("--"));
                options.out_dir = Some(folder.ok_or("--out-dir needs a directory path")?.clone());
            }
            "--shard-lines" => {
                let lines = words.next().filter(|word| !word.starts_with('0'));
                let lines =
                    number(lines).ok_or("--shard-lines needs a positive integer line count")?;
                options.shard_lines = Some(lines);
            }
            word if options.base.is_empty() => word.trim().clone_into(&mut options.base),
            _ => {}
        }
    }
    Ok(options)
}

/// How many lines of each file changed. A renamed one is written `old => new` or `a/{old => new}/b`, and counts
/// under its new path.
fn churn(numstat: &str) -> IndexMap<String, usize> {
    let line_of = pattern(r"^(\d+|-)\t(\d+|-)\t(.+)$");
    let braces = pattern(r"^(.*)\{(.*) => (.*)\}(.*)$");
    let arrow = pattern(r"^(.+) => (.+)$");
    let mut churn = IndexMap::new();
    for found in numstat
        .split('\n')
        .filter_map(|line| line_of.captures(line))
    {
        let path = found[3].trim();
        let path = if let Some(parts) = braces.captures(path) {
            let path = format!("{}{}{}", &parts[1], &parts[3], &parts[4]).replacen("//", "/", 1);
            path.strip_prefix('/').map(str::to_owned).unwrap_or(path)
        } else {
            arrow
                .captures(path)
                .map_or(path, |parts| parts.get(2).map_or("", |new| new.as_str()))
                .to_owned()
        };
        // A binary file has `-`.
        let count = |at: usize| found[at].parse::<usize>().unwrap_or(0);
        *churn.entry(path).or_insert(0) += count(1) + count(2);
    }
    churn
}

/// What git says of the branch. The programs run side by side, because each takes tens of ms on Windows.
struct Asked {
    root: PathBuf,
    committed: IndexMap<String, usize>,
    uncommitted: IndexMap<String, usize>,
    untracked: IndexSet<String>,
    record: ChangeRecord,
}

fn ask(base: &str) -> Result<Asked, ToolError> {
    let since_base = format!("{base}...HEAD");
    thread::scope(|scope| {
        let root = scope.spawn(|| git(&["rev-parse", "--show-toplevel"]));
        let committed = scope.spawn(|| match base {
            "" => Ok(String::new()),
            _ => git_diff(&[&since_base, "--numstat"]),
        });
        let uncommitted = scope.spawn(|| git_diff(&["HEAD", "--numstat"]));
        let untracked = scope.spawn(|| git(&["ls-files", "--others", "--exclude-standard"]));
        // From the common commit to the files as they are, never to HEAD: the lines that are shown come from those
        // files, and with other changes on top the numbers of HEAD would point at the wrong ones.
        let changes = scope.spawn(|| {
            let from = if base.is_empty() {
                "HEAD".into()
            } else {
                git(&["merge-base", base, "HEAD"])?
            };
            git_diff(&["--unified=0", from.trim()])
        });
        let told = |answer: thread::ScopedJoinHandle<'_, Result<String, ToolError>>| {
            answer
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        };
        let (root, committed) = (told(root)?, told(committed)?);
        let (uncommitted, untracked) = (told(uncommitted)?, told(untracked)?);
        let names = untracked
            .split('\n')
            .map(str::trim)
            .filter(|name| !name.is_empty());
        Ok(Asked {
            root: PathBuf::from(root.trim()),
            committed: churn(&committed),
            uncommitted: churn(&uncommitted),
            untracked: names.map(str::to_owned).collect(),
            record: ChangeRecord::read(&told(changes)?),
        })
    })
}

/// The lines of a file as it is now. None for one that is gone, too large, no text or no file: git lists a link to a
/// folder as one path. One that is there and cannot be read ends it, because a review would miss that file.
fn lines_of(path: &Path) -> Result<Option<Vec<String>>, ToolError> {
    if !fs::metadata(path).is_ok_and(|about| about.is_file() && about.len() <= FILE_CAP) {
        return Ok(None);
    }
    let content = fs::read(path).map_err(of_file(path))?;
    if content.contains(&0) {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&content).replace("\r\n", "\n");
    Ok(Some(text.split('\n').map(str::to_owned).collect()))
}

/// Every changed file, the one with the most changed lines first.
fn entries(asked: &Asked, names: &IndexSet<String>) -> Result<Vec<Entry>, ToolError> {
    let mut entries: Vec<Entry> = names
        .iter()
        .map(|name| {
            let lines = lines_of(&asked.root.join(name))?;
            let is_untracked = asked.untracked.contains(name);
            let layers = [asked.committed.get(name), asked.uncommitted.get(name)];
            let change = asked.record.files.get(name);
            let churn = if is_untracked {
                lines.as_ref().map_or(0, Vec::len)
            } else if layers.iter().any(Option::is_some) {
                layers.into_iter().flatten().sum()
            } else {
                let changed = |hunk: &Hunk| hunk.new_length + hunk.removed.len();
                change.map_or(0, |change| change.hunks.iter().map(changed).sum())
            };
            let change = if is_untracked { None } else { change.cloned() };
            Ok(Entry::new(
                name.clone(),
                churn,
                lines,
                change,
                is_untracked,
                !asked.record.unread.is_empty(),
            ))
        })
        .collect::<Result<_, ToolError>>()?;
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.churn));
    Ok(entries)
}

fn joined(names: impl Iterator<Item = impl AsRef<str>>, by: &str) -> String {
    let mut text = String::new();
    for name in names {
        if !text.is_empty() {
            text += by;
        }
        text += name.as_ref();
    }
    text
}

/// Half a KB counts as a whole one.
fn kilobytes(bytes: usize) -> String {
    format!("{}KB", (bytes + 512) / 1024)
}

fn build(options: &Options) -> Result<String, ToolError> {
    let asked = ask(&options.base)?;
    let layers = asked
        .committed
        .keys()
        .chain(asked.uncommitted.keys())
        .chain(&asked.untracked);
    let mut names: IndexSet<String> = layers.cloned().collect();
    if names.is_empty() {
        return Ok(
            "NO CHANGES: committed diff, uncommitted diff, and untracked list are all empty.\n"
                .into(),
        );
    }
    let dirty: IndexSet<&String> = asked.uncommitted.keys().chain(&asked.untracked).collect();
    let folder = options
        .out_dir
        .as_ref()
        .map_or_else(|| asked.root.join(".kangentic"), PathBuf::from);
    let folder = std::path::absolute(&folder).map_err(of_file(&folder))?;
    fs::create_dir_all(&folder).map_err(of_file(&folder))?;
    let (pack_path, dirty_path) = (folder.join(PACK), folder.join(DIRTY));
    fs::write(&dirty_path, joined(dirty.iter(), "\n") + "\n").map_err(of_file(&dirty_path))?;

    // A file that was renamed in a commit, and changed so much since that git sees two files, is in the layers under
    // its new name alone. The old one is in the record as deleted.
    let of_layers = names.len();
    names.extend(asked.record.files.keys().cloned());
    let only_in_record = names.len() - of_layers;

    let pack = Pack::build(
        entries(&asked, &names)?,
        options.body_cap,
        &asked.record.unread,
    );
    fs::write(&pack_path, &pack.text).map_err(of_file(&pack_path))?;

    let more = if only_in_record > 0 {
        format!(", change record only {only_in_record}")
    } else {
        String::new()
    };
    let mut summary = format!(
        "Review pack written: {}\n  changed files: {} (committed {}, uncommitted {}, untracked {}{more})\n  paths: {}\n",
        pack_path.display(),
        names.len(),
        asked.committed.len(),
        asked.uncommitted.len(),
        asked.untracked.len(),
        joined(names.iter(), ", "),
    );
    summary += &format!(
        "  pack: {}, {} lines; bodies packed {} ({} windowed, {} written of {} budgeted), omitted {}; hunk sections {} ({} over per-file hunk cap)\n",
        kilobytes(pack.text.len()),
        pack.total_lines,
        pack.bodies,
        pack.windowed,
        kilobytes(pack.body_bytes),
        kilobytes(pack.budget_used),
        pack.not_included.len(),
        pack.hunk_sections,
        pack.stubs,
    );
    summary += &format!(
        "  preexisting dirty: {} paths -> {}\n",
        dirty.len(),
        dirty_path.display()
    );
    if !pack.not_included.is_empty() {
        summary += &format!("  omitted: {}\n", joined(pack.not_included.iter(), ", "));
    }
    if let Some(budget) = options.shard_lines {
        let ranges = pack.shards(budget);
        let ranges = ranges.iter().map(|(start, end)| format!("{start}-{end}"));
        let head = pack.sections_at.first().map_or(0, |start| start - 1);
        summary += &format!("  shards: header 1-{head}; {}\n", joined(ranges, ", "));
    }
    Ok(summary)
}

/// Gives what the program ends with.
pub fn run(words: &[String]) -> u8 {
    if words.iter().any(|word| word == "--help") {
        println!("{HELP}");
        return 0;
    }
    let options = match options(words) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    match build(&options) {
        Ok(summary) => {
            print!("{summary}");
            0
        }
        Err(error) => {
            eprintln!("review-pack: {error}");
            1
        }
    }
}
