//! The pack a review reads. Its readers jump by its line numbers, so a number that is off by one
//! hides code without a word.
//!
//! Not covered: a path that git writes in quotes. Windows forbids the characters that need them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use regex::Regex;

use crate::{Ended, PROGRAM, ended, without_own_settings};

const MEGABYTE: usize = 1024 * 1024;
const PACK: &str = "REVIEW_PACK.tmp.md";
const DIRTY: &str = "REVIEW_PREEXISTING_DIRTY.tmp";
const UNPARSED: &str = "Union diff (unparsed)";
const OMISSION: &str = r"^ {6}\.{5} (\d+) unchanged lines omitted \((\d+)-(\d+)\) \.{5}$";
const SHOWN: &str = r"^[ +] *(\d+)\t";
const ADDED: &str = r"^\+ *(\d+)\t";
const REMOVED: &str = r"^- {5}\t";

/// Its settings are its own, so that those of the computer change nothing.
const SETTINGS: &str = "
[user]
	name = Dev
	email = dev@example.com
[commit]
	gpgsign = false
[core]
	autocrlf = false
	hooksPath = none
";

struct Repo {
    root: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let repo = Self { root };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.append(".git/config", SETTINGS);
        // As in a real project. Else the pack would be a new file of the next pack.
        repo.write(".gitignore", ".kangentic/\n");
        repo
    }
    fn path(&self) -> &Path {
        self.root.path()
    }
    fn git(&self, words: &[&str]) -> String {
        let output = without_own_settings(&mut Command::new("git"))
            .arg("-C")
            .arg(self.path())
            .args(words)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {words:?}: {errors}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
    fn write(&self, file: &str, content: impl AsRef<[u8]>) {
        let path = self.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    fn append(&self, file: &str, more: &str) {
        self.write(file, self.read(file) + more);
    }
    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path().join(file)).unwrap()
    }
    fn has_file(&self, file: &str) -> bool {
        self.path().join(file).exists()
    }
    fn size(&self, file: &str) -> usize {
        self.read(file).len()
    }
    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "a change"]);
    }
    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }
    fn run(&self, words: &[&str]) -> Ended {
        let mut command = Command::new(PROGRAM);
        command.arg("review-pack").args(words);
        ended(without_own_settings(command.current_dir(self.path())), "")
    }
    /// What a run that has to end well prints.
    #[track_caller]
    fn printed(&self, words: &[&str]) -> String {
        let ended = self.run(words);
        assert_eq!(ended.code, 0, "{ended:?}");
        ended.stdout
    }
    /// What it prints, and the pack.
    #[track_caller]
    fn build(&self, words: &[&str]) -> (String, String) {
        let printed = self.printed(words);
        (printed, self.read(&format!(".kangentic/{PACK}")))
    }
}

fn pattern(pattern: &str) -> Regex {
    Regex::new(&format!("(?m){pattern}")).unwrap()
}
#[track_caller]
fn has(text: &str, part: &str) {
    assert!(text.contains(part), "no {part:?} in\n{text}");
}
#[track_caller]
fn lacks(text: &str, part: &str) {
    assert!(!text.contains(part), "{part:?} is in\n{text}");
}
#[track_caller]
fn fits(text: &str, wanted: &str) {
    assert!(pattern(wanted).is_match(text), "no {wanted} in\n{text}");
}
#[track_caller]
fn fits_not(text: &str, unwanted: &str) {
    assert!(
        !pattern(unwanted).is_match(text),
        "{unwanted} is in\n{text}"
    );
}
fn count(text: &str, wanted: &str) -> usize {
    pattern(wanted).find_iter(text).count()
}
/// The first group of each match.
fn numbers(text: &str, wanted: &str) -> Vec<usize> {
    pattern(wanted)
        .captures_iter(text)
        .map(|found| found[1].parse().unwrap())
        .collect()
}

/// `<prefix> 0`, `<prefix> 1` and so on.
fn lines(prefix: &str, count: usize) -> Vec<String> {
    (0..count).map(|at| format!("{prefix} {at}")).collect()
}
fn joined(lines: &[String]) -> String {
    lines.join("\n") + "\n"
}

// The three kinds of line that a section has.
fn added(number: usize, text: &str) -> String {
    format!("+{number:>5}\t{text}")
}
fn kept(number: usize, text: &str) -> String {
    format!(" {number:>5}\t{text}")
}
fn removed(text: &str) -> String {
    format!("-     \t{text}")
}
fn replaced(old: &str, number: usize, new: &str) -> String {
    [removed(old), added(number, new)].join("\n")
}

/// The file that a heading is about. The name ends at the last ` (`, because it may hold one too.
fn file_of(heading: &str) -> Option<&str> {
    let (kind, rest) = heading.strip_prefix("## ")?.split_once(": ")?;
    let is_letter = |letter: char| letter.is_ascii_alphabetic() || letter == ' ';
    if kind.is_empty() || !kind.chars().all(is_letter) || rest.is_empty() {
        return None;
    }
    Some(rest.rfind(" (").map_or(rest, |end| &rest[..end]))
}
fn headings_of(pack: &str, file: &str) -> usize {
    pack.split('\n')
        .filter(|line| file_of(line) == Some(file))
        .count()
}

/// The line and the name of each entry.
fn contents(pack: &str) -> Vec<(usize, &str)> {
    let from = pack.split("## Contents (start line)\n").nth(1).unwrap();
    let block = from.split("\n\n").next().unwrap();
    block
        .split('\n')
        .filter_map(|line| {
            let (at, name) = line.strip_prefix("- line ")?.split_once(": ")?;
            Some((at.parse().ok()?, name.trim()))
        })
        .collect()
}
fn names<'pack>(entries: &[(usize, &'pack str)]) -> Vec<&'pack str> {
    entries.iter().map(|entry| entry.1).collect()
}
fn sorted<T: Ord>(mut list: Vec<T>) -> Vec<T> {
    list.sort();
    list
}

/// Each entry names the line of its heading, each file has one heading, and the total is right.
#[track_caller]
fn check_lines(pack: &str) -> Vec<(usize, &str)> {
    let all: Vec<&str> = pack.split('\n').collect();
    let entries = contents(pack);
    assert!(!entries.is_empty(), "{pack}");
    fits(all[1], r"^(Full|Light) pack \(.*\)\. Line format: ");
    let different: BTreeSet<&str> = names(&entries).into_iter().collect();
    assert_eq!(different.len(), entries.len());
    for &(at, name) in &entries {
        let line = all[at - 1];
        if name == UNPARSED {
            assert_eq!(line, "## Union diff (unparsed)");
        } else {
            assert_eq!(file_of(line).unwrap_or(line), name);
            assert_eq!(headings_of(pack, name), 1, "{name}");
        }
    }
    assert_eq!(numbers(pack, r"\ATotal lines: (\d+)\."), [all.len()]);
    entries
}

/// The files on the line that a review takes its list from, sorted.
#[track_caller]
fn changed(printed: &str) -> Vec<String> {
    let line = printed
        .split('\n')
        .find_map(|line| line.strip_prefix("  paths: "));
    sorted(
        line.unwrap()
            .trim()
            .split(", ")
            .map(str::to_owned)
            .collect(),
    )
}
#[track_caller]
fn check_one_section_each(pack: &str, changed: &[String]) {
    let mut listed = sorted(names(&contents(pack)));
    listed.retain(|name| *name != UNPARSED);
    assert_eq!(listed, changed);
    for file in changed {
        assert_eq!(headings_of(pack, file), 1, "{file}");
    }
}

/// What follows `heading`, up to the next one.
#[track_caller]
fn section<'pack>(pack: &'pack str, heading: &str) -> &'pack str {
    let parts: Vec<&str> = pack.split(heading).collect();
    assert_eq!(parts.len(), 2, "{heading} in\n{pack}");
    parts[1].split("\n## ").next().unwrap()
}

/// Each omission counts right, and begins and ends right beside the numbered lines around it.
#[track_caller]
fn check_omissions(section: &str) {
    let total = numbers(section, r"\((\d+) lines total")[0];
    let (shown, omission) = (pattern(SHOWN), pattern(OMISSION));
    // The first line, the last line, and for an omission how many it says there are.
    let mut runs: Vec<(usize, usize, Option<usize>)> = Vec::new();
    for line in section.split('\n') {
        if let Some(found) = shown.captures(line) {
            let number = found[1].parse().unwrap();
            runs.push((number, number, None));
        } else if let Some(found) = omission.captures(line) {
            let [count, first, last] = [1, 2, 3].map(|group| found[group].parse().unwrap());
            runs.push((first, last, Some(count)));
        }
    }
    assert!(runs.iter().any(|run| run.2.is_some()), "{section}");
    for (at, &(first, last, count)) in runs.iter().enumerate() {
        let Some(count) = count else { continue };
        let is_line = |run: &&(usize, usize, Option<usize>)| run.2.is_none();
        let before = runs[..at].iter().rfind(is_line).map_or(0, |run| run.1);
        let after = runs[at + 1..]
            .iter()
            .find(is_line)
            .map_or(total + 1, |run| run.0);
        assert_eq!(first + count, last + 1, "{section}");
        assert_eq!((first, last + 1), (before + 1, after), "{section}");
    }
}

/// One commit, and one line more in the working tree.
fn repo_with_an_edit() -> Repo {
    let repo = Repo::new();
    repo.write("tracked.txt", "line one\n");
    repo.commit();
    repo.append("tracked.txt", "line two (uncommitted)\n");
    repo
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn the_total_counts_every_line_of_the_pack_also_the_list_of_what_is_left_out() {
    let repo = Repo::new();
    repo.write("tracked.txt", "line one\nline two\n");
    repo.commit();
    repo.append("tracked.txt", "line three (uncommitted)\n");
    repo.write("oversized.txt", "x".repeat(MEGABYTE + 1024));
    let (_, pack) = repo.build(&[]);
    has(&pack, "## Full file: tracked.txt");
    has(
        &pack,
        "## Not shown: oversized.txt (binary, missing, or >1MB; new, untracked; read on demand)",
    );
    has(&pack, "## Not included (read on demand)");
    fits(
        &pack,
        r"^- oversized\.txt \(churn \d+; binary, missing, or >1MB\)$",
    );
    let total = numbers(&pack, r"\ATotal lines: (\d+)\.");
    assert_eq!(total, [pack.split('\n').count()]);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_renamed_and_edited_file_is_listed_once_and_above_one_that_was_barely_touched() {
    let repo = Repo::new();
    repo.git(&["config", "diff.renames", "true"]);
    let mut heavy = lines("heavy line", 100);
    repo.write("aaa-original.txt", joined(&heavy));
    repo.write("zzz-trivial.txt", "kept one\nkept two\n");
    repo.commit();
    let base = repo.head();
    repo.git(&["mv", "aaa-original.txt", "mmm-renamed.txt"]);
    heavy.extend(lines("appended line", 12));
    repo.write("mmm-renamed.txt", joined(&heavy));
    repo.append("zzz-trivial.txt", "appended trivial line\n");
    repo.commit();
    let range = format!("{base}...HEAD");
    has(&repo.git(&["diff", &range, "--numstat"]), " => ");

    let (printed, pack) = repo.build(&[&base]);
    // An arrow that is not understood makes the old name a third file. The order does not show it.
    let both = ["mmm-renamed.txt", "zzz-trivial.txt"];
    assert_eq!(changed(&printed), both);
    fits(&printed, r"^  changed files: 2 \(");
    lacks(&pack, "aaa-original.txt (");
    assert_eq!(names(&contents(&pack)), both);

    has(&pack, "## Partial file: mmm-renamed.txt (113 lines total;");
    fits(
        &pack,
        r"^## Partial file: mmm-renamed\.txt \(.*; renamed from aaa-original\.txt\)$",
    );
    has(&pack, &added(101, "appended line 0"));
    has(&pack, &kept(100, "heavy line 99"));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn every_entry_of_the_contents_names_the_line_where_its_heading_is() {
    let repo = Repo::new();
    // Two files, because only the second entry shows a wrong step from one section to the next.
    repo.write("alpha.txt", "alpha one\nalpha two\nalpha three\n");
    repo.write("beta.txt", "beta one\nbeta two\n");
    repo.commit();
    repo.append("alpha.txt", "alpha four (uncommitted)\n");
    repo.append("beta.txt", "beta three (uncommitted)\n");
    let (_, pack) = repo.build(&[]);
    assert_eq!(
        sorted(names(&check_lines(&pack))),
        ["alpha.txt", "beta.txt"]
    );
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_recording_and_the_lock_file_are_listed_and_never_shown_but_what_records_is() {
    let repo = Repo::new();
    repo.write("base.txt", "base\n");
    repo.commit();
    let fixtures = "crates/sample/fixtures";
    repo.write(
        &format!("{fixtures}/parse.json"),
        "{ \"recorded\": \"answer\" }\n",
    );
    repo.write(&format!("{fixtures}/record.ts"), "export default {};\n");
    repo.write("Cargo.lock", "version = 4\n");
    let (printed, pack) = repo.build(&[]);
    has(&pack, "## Full file: crates/sample/fixtures/record.ts");
    lacks(&pack, "\"recorded\"");
    lacks(&pack, "version = 4");
    fits(
        &pack,
        r"^- crates/sample/fixtures/parse\.json \(churn \d+; generated\)$",
    );
    fits(&pack, r"^- Cargo\.lock \(churn \d+; generated\)$");
    has(&printed, "paths: ");
    has(&printed, "crates/sample/fixtures/parse.json");
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_file_too_big_for_a_body_shows_its_changes_and_one_whose_changes_are_too_big_one_line() {
    let repo = Repo::new();
    repo.write("small.txt", "small one\n");
    // About 356 KB with its numbers. The limit is 200 KB for all bodies and 1 MB for one file.
    repo.write("big.txt", format!("{}\n", "x".repeat(45)).repeat(7000));
    repo.commit();
    repo.append("small.txt", "small two (uncommitted)\n");
    repo.append("big.txt", "appended heavy line (uncommitted)\n");
    // A new file is one change, here of about 416 KB. The limit for one is 100 KB.
    repo.write("huge-new.txt", format!("{}\n", "y".repeat(45)).repeat(8000));
    let (printed, pack) = repo.build(&[]);

    has(&pack, "## Full file: small.txt");
    lacks(&pack, "## Full file: big.txt");
    lacks(&pack, "## Partial file: big.txt");
    has(
        &pack,
        "## Changed hunks: big.txt (7002 lines total; 1 hunk with 3 lines of context;",
    );
    let big = section(&pack, "## Changed hunks: big.txt");
    has(big, &added(7001, "appended heavy line (uncommitted)"));
    fits(
        big,
        r"^ {6}\.{5} 6997 unchanged lines omitted \(1-6997\) \.{5}$",
    );
    check_omissions(big);

    fits(
        &pack,
        concat!(
            r"^## Changed hunks omitted: huge-new\.txt \(\+8000/-0 lines in 1 hunk; ",
            r"section \d+KB, over the per-file hunk cap; read on demand; ",
            r"new, untracked; every line is added\)$"
        ),
    );
    has(&pack, "## Not included (read on demand)");
    fits(
        &pack,
        r"^- huge-new\.txt \(churn \d+; changed hunks over the per-file hunk cap\)$",
    );
    fits_not(&pack, r"^- big\.txt \(");
    lacks(&pack, "yyyyy");
    has(
        &printed,
        "omitted 1; hunk sections 2 (1 over per-file hunk cap)",
    );
    fits(&printed, r"^  omitted: huge-new\.txt$");
    assert_eq!(
        sorted(names(&check_lines(&pack))),
        ["big.txt", "huge-new.txt", "small.txt"]
    );
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn the_printed_paths_are_every_changed_file_of_all_three_layers_and_match_the_contents() {
    let repo = Repo::new();
    repo.write("committed-vs-base.txt", "line one\n");
    repo.write("tracked-uncommitted.txt", "line one\n");
    repo.write("big.txt", format!("{}\n", "x".repeat(45)).repeat(7000));
    repo.commit();
    let base = repo.head();
    repo.append("committed-vs-base.txt", "line two (committed after base)\n");
    repo.append("big.txt", "appended heavy line (committed)\n");
    repo.commit();
    repo.append("tracked-uncommitted.txt", "line two (uncommitted)\n");
    repo.write("untracked.txt", "new file\n");
    let (printed, pack) = repo.build(&[&base]);

    lacks(&pack, "## Full file: big.txt");
    has(&pack, "## Changed hunks: big.txt (");
    has(&pack, "## Full file: committed-vs-base.txt");
    has(&pack, "## Full file: tracked-uncommitted.txt");
    has(
        &pack,
        concat!(
            "## Full file: untracked.txt (2 lines; line numbers prefixed; ",
            "new, untracked; every line is added)"
        ),
    );
    has(&pack, &added(1, "new file"));
    let files = changed(&printed);
    assert_eq!(
        files,
        [
            "big.txt",
            "committed-vs-base.txt",
            "tracked-uncommitted.txt",
            "untracked.txt"
        ]
    );
    check_one_section_each(&pack, &files);
    // A reader that looks for the paths cannot take the line with the count for them.
    fits(&printed, r"^  changed files: 4 \(");
    assert_eq!(count(&printed, "^  paths: "), 1);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_barely_changed_file_is_shown_in_parts_a_rewritten_or_new_one_whole_and_each_change_once() {
    let repo = Repo::new();
    let mut sparse = lines("sparse line", 400);
    let dense = lines("dense line", 40);
    repo.write("sparse.txt", joined(&sparse));
    repo.write("dense.txt", joined(&dense));
    repo.commit();
    for at in [200, 201] {
        sparse[at].push_str(" (edited)");
    }
    repo.write("sparse.txt", joined(&sparse));
    let rewritten: Vec<String> = dense
        .iter()
        .map(|line| format!("{line} (rewritten)"))
        .collect();
    repo.write("dense.txt", joined(&rewritten));
    repo.write("brand-new.txt", joined(&lines("new line", 300)));
    let (printed, pack) = repo.build(&[]);

    has(&pack, "## Partial file: sparse.txt (401 lines total;");
    has(&pack, "## Full file: dense.txt");
    has(&pack, "## Full file: brand-new.txt");
    lacks(&pack, "## Partial file: dense.txt");
    lacks(&pack, "## Partial file: brand-new.txt");
    fits(&pack, OMISSION);
    let part = section(&pack, "## Partial file: sparse.txt");
    let shown = numbers(part, SHOWN).len();
    assert!(shown > 20 && shown < 120, "{shown}");
    check_omissions(part);
    fits(
        &printed,
        r"bodies packed 3 \(1 windowed, \d+KB written of \d+KB budgeted\), omitted 0",
    );

    // The one unchanged line of a new file is the empty one after its last line end.
    let new = section(&pack, "## Full file: brand-new.txt");
    assert_eq!((count(new, ADDED), count(new, r"^ +\d+\t")), (300, 1));
    let whole = section(&pack, "## Full file: dense.txt");
    assert_eq!((count(whole, REMOVED), count(whole, ADDED)), (40, 40));
    has(
        whole,
        &replaced("dense line 39", 1, "dense line 0 (rewritten)"),
    );
    for change in [
        "sparse line 200 (edited)",
        "dense line 7 (rewritten)",
        "new line 123",
    ] {
        assert_eq!(pack.matches(change).count(), 1, "{change}");
    }
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_file_is_shown_in_parts_only_when_they_are_at_most_85_percent_of_the_whole() {
    let repo = Repo::new();
    // An edit every 48 lines makes parts of about 86 percent, one every 50 lines of about 82.
    let files = [("above", 48), ("below", 50)].map(|(name, step)| {
        let base: Vec<String> = (0..1000)
            .map(|at| format!("{name} share line {at:04}"))
            .collect();
        (format!("boundary-{name}.txt"), base, step)
    });
    for (file, base, _) in &files {
        repo.write(file, joined(base));
    }
    repo.commit();
    for (file, base, step) in &files {
        let mut edited = base.clone();
        for line in (30..970).step_by(*step) {
            edited[line - 1].push_str(" (edited)");
        }
        repo.write(file, joined(&edited));
    }
    let (_, pack) = repo.build(&[]);
    has(&pack, "## Full file: boundary-above.txt");
    lacks(&pack, "## Partial file: boundary-above.txt");
    has(&pack, "## Partial file: boundary-below.txt");
    lacks(&pack, "## Full file: boundary-below.txt");
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_file_changed_in_a_commit_and_again_since_shows_every_change_at_its_line_of_today() {
    let repo = Repo::new();
    let mut text = lines("line", 300);
    repo.write("mixed.txt", joined(&text));
    repo.commit();
    let base = repo.head();
    text[200] = "line 200 (committed after base)".into();
    repo.write("mixed.txt", joined(&text));
    repo.commit();
    // They move the committed change, so its number in the commit is not its number in the file.
    let before = 40;
    let preamble = joined(&lines("uncommitted preamble", before));
    repo.write("mixed.txt", preamble + &joined(&text));
    let (_, pack) = repo.build(&[&base]);
    let part = section(&pack, "## Partial file: mixed.txt");

    // Which lines changed, asked of git and not of the pack.
    let merge_base = repo.git(&["merge-base", &base, "HEAD"]);
    let diff = repo.git(&["diff", "--unified=0", &merge_base, "--", "mixed.txt"]);
    let mut lines_changed = Vec::new();
    for hunk in pattern(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@").captures_iter(&diff) {
        let start: usize = hunk[1].parse().unwrap();
        let length: usize = hunk
            .get(2)
            .map_or(1, |found| found.as_str().parse().unwrap());
        lines_changed.extend(start..start + length.max(1));
    }
    assert!(lines_changed.len() > before);
    assert!(*lines_changed.iter().max().unwrap() > before + 100);
    for marked in [SHOWN, ADDED] {
        let there = numbers(part, marked);
        let missing: Vec<&usize> = lines_changed
            .iter()
            .filter(|line| !there.contains(line))
            .collect();
        assert!(missing.is_empty(), "{marked}: {missing:?}");
    }
    has(
        part,
        &replaced("line 200", 201 + before, "line 200 (committed after base)"),
    );
    has(part, &added(1, "uncommitted preamble 0"));
    has(part, &kept(before + 1, "line 0"));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn the_pack_is_the_same_whatever_a_person_has_set_in_git() {
    let repo = Repo::new();
    let mut sparse = lines("sparse line", 400);
    repo.write("sparse.txt", joined(&sparse));
    repo.write("z\u{e9} z.txt", "one\n");
    repo.write("before.txt", joined(&lines("moved line", 50)));
    repo.commit();
    sparse[200] = "sparse line 200 (edited)".into();
    sparse[204] = "sparse line 204 (edited)".into();
    repo.write("sparse.txt", joined(&sparse));
    repo.write("z\u{e9} z.txt", "two\n");
    repo.git(&["mv", "before.txt", "after.txt"]);
    repo.append("after.txt", "one more\n");
    let (_, plain) = repo.build(&[]);
    has(&plain, "## Partial file: sparse.txt");
    has(&plain, &kept(203, "sparse line 202"));
    // Git ends a name with a space in it on a tab.
    assert_eq!(count(&plain, "^- line \\d+: z\u{e9} z\\.txt$"), 1);
    lacks(&plain, "before.txt\n");
    has(&plain, &added(201, "sparse line 200 (edited)"));
    // Git takes the program of `textconv` for the files that have its name.
    repo.write(".git/info/attributes", "*.txt diff=shown\n");
    for (key, value) in [
        ("diff.shown.textconv", "echo"),
        ("color.ui", "always"),
        ("color.diff", "always"),
        ("diff.mnemonicPrefix", "true"),
        ("diff.noprefix", "true"),
        ("diff.srcPrefix", "x/"),
        ("diff.dstPrefix", "y/"),
        ("core.quotepath", "true"),
        ("diff.context", "25"),
        ("diff.interHunkContext", "9"),
        ("diff.renames", "false"),
        // Git finds this program on every system, so it does answer in place of the diff.
        ("diff.external", "echo"),
    ] {
        repo.git(&["config", key, value]);
        assert_eq!(repo.build(&[]).1, plain, "{key}");
        repo.git(&["config", "--unset", key]);
    }
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn without_a_change_it_ends_well_says_so_first_and_writes_nothing() {
    let repo = Repo::new();
    repo.commit();
    let (pack, dirty) = (format!(".kangentic/{PACK}"), format!(".kangentic/{DIRTY}"));
    assert!(repo.printed(&[]).starts_with("NO CHANGES:"));
    assert!(!repo.has_file(&pack));
    assert!(!repo.has_file(&dirty));
    repo.write("changed.txt", "a change\n");
    assert!(!repo.printed(&[]).starts_with("NO CHANGES:"));
    assert!(repo.has_file(&pack));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn two_changes_whose_surroundings_nearly_meet_are_one_part() {
    let repo = Repo::new();
    let mut text = lines("gap merge line", 200);
    repo.write("gap-merge.txt", joined(&text));
    repo.commit();
    // With 20 lines around each they are 80 to 120 and 123 to 163.
    for at in [99, 142] {
        text[at].push_str(" (edited)");
    }
    repo.write("gap-merge.txt", joined(&text));
    let (_, pack) = repo.build(&[]);
    has(&pack, "## Partial file: gap-merge.txt");
    has(&pack, "in 1 window;");
    let part = section(&pack, "## Partial file: gap-merge.txt");
    for wanted in [
        replaced("gap merge line 99", 100, "gap merge line 99 (edited)"),
        replaced("gap merge line 142", 143, "gap merge line 142 (edited)"),
        kept(121, "gap merge line 120"),
        kept(122, "gap merge line 121"),
    ] {
        has(part, &wanted);
    }
    assert_eq!(count(part, OMISSION), 2);
    lacks(part, "unchanged lines omitted (121-122)");
    check_omissions(part);
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn parts_with_5_lines_between_them_become_one_and_with_6_stay_two() {
    let repo = Repo::new();
    let mut text = lines("merge boundary line", 500);
    repo.write("merge-gap-boundary.txt", joined(&text));
    repo.commit();
    // Lines 100 and 145 are 5 apart with the 20 lines around each, lines 300 and 346 are 6 apart.
    for (at, edit) in [
        (99, "pair A edit one"),
        (144, "pair A edit two"),
        (299, "pair B edit one"),
        (345, "pair B edit two"),
    ] {
        text[at].push_str(&format!(" ({edit})"));
    }
    repo.write("merge-gap-boundary.txt", joined(&text));
    let (_, pack) = repo.build(&[]);
    has(&pack, "## Partial file: merge-gap-boundary.txt");
    has(&pack, "in 3 windows;");
    let part = section(&pack, "## Partial file: merge-gap-boundary.txt");
    for wanted in [
        added(100, "merge boundary line 99 (pair A edit one)"),
        added(145, "merge boundary line 144 (pair A edit two)"),
        kept(122, "merge boundary line 121"),
        added(300, "merge boundary line 299 (pair B edit one)"),
        added(346, "merge boundary line 345 (pair B edit two)"),
        "      ..... 5 unchanged lines omitted (321-325) .....".to_owned(),
    ] {
        has(part, &wanted);
    }
    fits_not(part, r"unchanged lines omitted \(1(0[1-9]|[1-3]\d|4[0-4])-");
    check_omissions(part);
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn lines_that_were_only_removed_stand_where_they_were_with_20_lines_on_both_sides() {
    let repo = Repo::new();
    let old = lines("deletion line", 200);
    repo.write("deletion.txt", joined(&old));
    repo.commit();
    let left = [&old[..100], &old[105..]].concat();
    repo.write("deletion.txt", joined(&left));
    let (_, pack) = repo.build(&[]);
    has(&pack, "## Partial file: deletion.txt");
    lacks(&pack, "## Full file: deletion.txt");
    let part = section(&pack, "## Partial file: deletion.txt");
    let mut around = vec![kept(100, "deletion line 99")];
    around.extend(old[100..105].iter().map(|line| removed(line)));
    around.push(kept(101, "deletion line 105"));
    has(part, &around.join("\n"));
    // Git names line 100, so the part is 80 to 120.
    has(part, &kept(120, "deletion line 124"));
    lacks(part, "deletion line 125");
    has(part, &kept(80, "deletion line 79"));
    lacks(part, "deletion line 78");
    check_omissions(part);
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_part_ends_at_the_first_and_at_the_last_line_of_its_file() {
    let repo = Repo::new();
    let mut text = lines("boundary line", 300);
    repo.write("boundary.txt", joined(&text));
    repo.commit();
    for at in [4, 294] {
        text[at].push_str(" (edited)");
    }
    repo.write("boundary.txt", joined(&text));
    let (_, pack) = repo.build(&[]);
    let part = section(&pack, "## Partial file: boundary.txt");
    let total = numbers(part, r"\((\d+) lines total")[0];
    let shown = numbers(part, SHOWN);
    assert_eq!(shown.iter().min(), Some(&1));
    assert_eq!(shown.iter().max(), Some(&total));
    assert_eq!(count(part, OMISSION), 1);
    has(part, &added(5, "boundary line 4 (edited)"));
    has(part, &added(295, "boundary line 294 (edited)"));
    check_omissions(part);
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn every_line_says_whether_it_is_new_removed_or_unchanged_in_a_full_and_in_a_light_pack() {
    let repo = Repo::new();
    let old = lines("marker line", 60);
    repo.write("markers.txt", joined(&old));
    repo.write("no-newline.txt", "a\nb");
    repo.commit();
    // The first two lines go, one is edited, one comes in, and the last three go.
    let mut new = old[2..57].to_vec();
    new[28] = "marker line 30 (edited)".into();
    new.insert(39, "inserted line".into());
    repo.write("markers.txt", joined(&new));
    repo.write("no-newline.txt", "a\nb\nc");
    let edit = replaced("marker line 30", 29, "marker line 30 (edited)");
    // The empty line 57 is what comes after the last line end.
    let end = [
        kept(56, "marker line 56"),
        removed("marker line 57"),
        removed("marker line 58"),
        removed("marker line 59"),
        kept(57, ""),
    ]
    .join("\n");

    let (_, full) = repo.build(&[]);
    let heading = "## Full file: markers.txt (57 lines; line numbers prefixed)";
    has(&full, heading);
    let legend = full.split('\n').nth(1).unwrap();
    assert!(legend.starts_with("Full pack (bodies at 20 lines of context, other files at 3)."));
    let whole = section(&full, &format!("{heading}\n"));
    let start = [
        removed("marker line 0"),
        removed("marker line 1"),
        kept(1, "marker line 2"),
    ];
    assert!(whole.starts_with(&start.join("\n")), "{whole}");
    has(whole, &edit);
    let insertion = [
        kept(39, "marker line 40"),
        added(40, "inserted line"),
        kept(41, "marker line 41"),
    ];
    has(whole, &insertion.join("\n"));
    has(whole, &end);
    assert_eq!((count(whole, REMOVED), count(whole, ADDED)), (6, 2));
    let mut written = whole.split('\n').filter(|line| !line.is_empty());
    assert!(written.all(|line| line.starts_with([' ', '+', '-'])));
    // What git says about a missing line end is no line of the file.
    fits_not(&full, r"^\\ No newline");
    let without_line_end = [kept(1, "a"), removed("b"), added(2, "b"), added(3, "c")];
    has(&full, &without_line_end.join("\n"));
    check_lines(&full);

    let (_, light) = repo.build(&["--body-cap", "0"]);
    let legend = light.split('\n').nth(1).unwrap();
    assert!(legend.starts_with("Light pack (every file at 3 lines of context)."));
    fits_not(&light, "^## (Full|Partial) file: ");
    has(
        &light,
        "## Changed hunks: markers.txt (57 lines total; 4 hunks with 3 lines of context;",
    );
    let part = section(&light, "## Changed hunks: markers.txt");
    has(part, "      ..... 22 unchanged lines omitted (4-25) .....");
    has(part, "      ..... 9 unchanged lines omitted (44-52) .....");
    assert_eq!(count(part, r"^ {6}\.{5} "), 2);
    has(part, &edit);
    has(part, &end);
    check_omissions(part);
    check_lines(&light);
    assert_eq!(
        repo.read(&format!(".kangentic/{DIRTY}")),
        "markers.txt\nno-newline.txt\n"
    );
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_deleted_a_renamed_a_reverted_and_a_binary_file_have_one_section_each() {
    let repo = Repo::new();
    repo.write("deleted.txt", "gone one\ngone two\ngone three\n");
    repo.write("renamed-src.txt", joined(&lines("renamed line", 60)));
    repo.write("reverted.txt", "v1\n");
    repo.write("image.bin", [0x89, 0x50, 0x00, 0x47, 0x0d, 0x0a]);
    repo.commit();
    let base = repo.head();
    repo.git(&["rm", "-q", "deleted.txt"]);
    repo.git(&["mv", "renamed-src.txt", "renamed-dst.txt"]);
    repo.write("reverted.txt", "v2\n");
    repo.commit();
    repo.write("reverted.txt", "v1\n");
    repo.write("image.bin", [0x89, 0x50, 0x00, 0x48, 0x0d, 0x0a, 0x1a]);
    let (printed, pack) = repo.build(&[&base]);

    let deleted = [
        "## Deleted file: deleted.txt (3 lines removed)".to_owned(),
        removed("gone one"),
        removed("gone two"),
        removed("gone three"),
    ];
    has(&pack, &deleted.join("\n"));
    has(
        &pack,
        "## Not shown: renamed-dst.txt (renamed from renamed-src.txt, content unchanged)",
    );
    lacks(&pack, "renamed line 7");
    has(
        &pack,
        concat!(
            "## Not shown: reverted.txt (no net change against the merge base; ",
            "changed in a commit and reverted in the working tree)"
        ),
    );
    has(&pack, "## Not shown: image.bin (binary)");
    fits(&pack, r"^- image\.bin \(churn \d+; binary\)$");
    lacks(&pack, "## Union diff");
    let files = changed(&printed);
    assert_eq!(
        files,
        [
            "deleted.txt",
            "image.bin",
            "renamed-dst.txt",
            "reverted.txt"
        ]
    );
    check_one_section_each(&pack, &files);
    check_lines(&pack);
    has(
        &printed,
        concat!(
            "bodies packed 0 (0 windowed, 0KB written of 0KB budgeted), omitted 1; ",
            "hunk sections 1 (0 over per-file hunk cap)"
        ),
    );
    // The limit for bodies is the usual one, but no file has a body. So the pack is a light one.
    let legend = pack.split('\n').nth(1).unwrap();
    assert!(legend.starts_with("Light pack (every file at 3 lines of context)."));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn the_old_name_of_a_file_that_was_renamed_and_later_rewritten_is_shown_as_deleted() {
    let repo = Repo::new();
    let old = lines("rename line", 60);
    repo.write("src.txt", joined(&old));
    repo.commit();
    let base = repo.head();
    repo.git(&["mv", "src.txt", "dst.txt"]);
    repo.commit();
    // 15 of 60 lines stay, and git calls it a rename from half of them on.
    let new = [&old[..15], &lines("rewritten line", 60)[15..]].concat();
    repo.write("dst.txt", joined(&new));
    // The commits still show a rename, and the working tree no longer does.
    let names_of = |what: &str| {
        let renames = "diff.renames=true";
        repo.git(&["-c", renames, "diff", what, "--name-status"])
    };
    fits(
        &names_of(&format!("{base}...HEAD")),
        r"^R100\tsrc\.txt\tdst\.txt$",
    );
    let merge_base = repo.git(&["merge-base", &base, "HEAD"]);
    fits(&names_of(&merge_base), r"^D\tsrc\.txt$");

    let (printed, pack) = repo.build(&[&base]);
    let files = changed(&printed);
    assert_eq!(files, ["dst.txt", "src.txt"]);
    fits(
        &printed,
        r"^  changed files: 2 \(committed 1, uncommitted 1, untracked 0, change record only 1\)$",
    );
    let deleted = [
        "## Deleted file: src.txt (60 lines removed)".to_owned(),
        removed("rename line 0"),
    ];
    has(&pack, &deleted.join("\n"));
    has(&pack, &removed("rename line 59"));
    has(
        &pack,
        "## Full file: dst.txt (61 lines; line numbers prefixed; new file; every line is added)",
    );
    has(&pack, &added(16, "rewritten line 15"));
    check_one_section_each(&pack, &files);
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_file_renamed_within_its_folder_is_listed_under_its_new_name_alone() {
    let repo = Repo::new();
    repo.git(&["config", "diff.renames", "true"]);
    let mut heavy = lines("heavy line", 100);
    repo.write("dir/a.txt", joined(&heavy));
    repo.commit();
    let base = repo.head();
    repo.git(&["mv", "dir/a.txt", "dir/b.txt"]);
    heavy.extend(lines("appended line", 12));
    repo.write("dir/b.txt", joined(&heavy));
    repo.commit();
    let range = format!("{base}...HEAD");
    has(
        &repo.git(&["diff", &range, "--numstat"]),
        "dir/{a.txt => b.txt}",
    );

    let (printed, pack) = repo.build(&[&base]);
    let files = changed(&printed);
    assert_eq!(files, ["dir/b.txt"]);
    fits(
        &printed,
        r"^  changed files: 1 \(committed 1, uncommitted 0, untracked 0\)$",
    );
    lacks(&pack, "{a.txt => b.txt}");
    fits_not(&pack, r"^## [A-Za-z ]+: dir/a\.txt");
    assert_eq!(names(&contents(&pack)), ["dir/b.txt"]);
    has(&pack, "## Partial file: dir/b.txt (113 lines total;");
    fits(
        &pack,
        r"^## Partial file: dir/b\.txt \(.*; renamed from dir/a\.txt\)$",
    );
    has(&pack, &added(101, "appended line 0"));
    has(&pack, &kept(100, "heavy line 99"));
    check_one_section_each(&pack, &files);
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_missing_or_wrong_value_ends_with_2_and_a_reason_before_anything_is_written() {
    // There is a change, so a value that got through would write a pack.
    let repo = repo_with_an_edit();
    let body_cap = "--body-cap needs a non-negative integer byte count";
    let out_dir = "--out-dir needs a directory path";
    let shard_lines = "--shard-lines needs a positive integer line count";
    let cases: [(&[&str], &str); 7] = [
        (&["--body-cap", "-1"], body_cap),
        (&["--body-cap"], body_cap),
        (&["--out-dir"], out_dir),
        (&["--out-dir", "--shard-lines", "10"], out_dir),
        (&["--shard-lines"], shard_lines),
        (&["--shard-lines", "0"], shard_lines),
        (&["--shard-lines", "many"], shard_lines),
    ];
    for (words, reason) in cases {
        let ended = repo.run(words);
        assert_eq!(ended.code, 2, "{words:?}");
        has(&ended.stderr, reason);
    }
    assert!(!repo.has_file(".kangentic"));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_base_that_git_does_not_know_ends_with_1_and_is_no_empty_change() {
    let repo = repo_with_an_edit();
    let ended = repo.run(&["nothing"]);
    assert_eq!(ended.code, 1, "{ended:?}");
    has(&ended.stderr, "review-pack: git ");
    lacks(&ended.stdout, "NO CHANGES");
    assert!(!repo.has_file(".kangentic"));
}

/// Keeps others from reading the file for as long as what it gives lives. None where nothing can do that,
/// as for the root of a Unix system.
fn locked(file: &Path) -> Option<fs::File> {
    let held = fs::File::open(file).unwrap();
    // A lock on Windows stops other programs from reading. On Unix it does not, so the rights go.
    #[cfg(windows)]
    held.lock().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(file, fs::Permissions::from_mode(0o000)).unwrap();
    }
    fs::read(file).is_err().then_some(held)
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_file_that_is_there_and_cannot_be_read_ends_the_run() {
    let repo = repo_with_an_edit();
    repo.write("locked.txt", "a new file\n");
    let Some(_lock) = locked(&repo.path().join("locked.txt")) else {
        return;
    };
    let ended = repo.run(&[]);
    assert_eq!(ended.code, 1, "{ended:?}");
    has(&ended.stderr, "locked.txt");
    assert!(!repo.has_file(&format!(".kangentic/{PACK}")));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_file_that_only_became_a_program_says_so_in_one_line() {
    let repo = Repo::new();
    repo.write("mode-only.txt", "unchanged content\n");
    repo.commit();
    let base = repo.head();
    // Git reads the bit from the file where there is one, and from its index on Windows.
    repo.git(&["update-index", "--chmod=+x", "mode-only.txt"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = repo.path().join("mode-only.txt");
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    repo.git(&["commit", "-q", "-m", "flip the executable bit only"]);
    let (_, pack) = repo.build(&[&base]);
    has(
        &pack,
        "## Not shown: mode-only.txt (mode 100644 -> 100755, content unchanged)",
    );
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_changed_file_over_1_mb_shows_its_changed_lines_with_nothing_around_them() {
    let repo = Repo::new();
    let tail = "z".repeat(40);
    let mut text: Vec<String> = lines("huge tracked line", 20000)
        .iter()
        .map(|line| format!("{line} {tail}"))
        .collect();
    repo.write("huge-tracked.txt", joined(&text));
    repo.commit();
    assert!(repo.size("huge-tracked.txt") > MEGABYTE);
    let old = text[100].clone();
    text[100].push_str(" (edited)");
    repo.write("huge-tracked.txt", joined(&text));
    assert!(repo.size("huge-tracked.txt") > MEGABYTE);
    let (_, pack) = repo.build(&[]);
    has(
        &pack,
        concat!(
            "## Changed hunks: huge-tracked.txt (over 1MB, body not read; 1 hunk ",
            "with 0 lines of context; line numbers prefixed and exact)"
        ),
    );
    lacks(&pack, "## Changed hunks omitted: huge-tracked.txt");
    let part = section(&pack, "## Changed hunks: huge-tracked.txt");
    has(part, &removed(&old));
    has(part, &added(101, &text[100]));
    lacks(part, &text[99]);
    lacks(part, &text[101]);
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_deleted_file_too_big_to_show_is_one_line_that_says_it_is_deleted() {
    let repo = Repo::new();
    let tail = "w".repeat(30);
    let text: Vec<String> = lines("deleted content line", 3000)
        .iter()
        .map(|line| format!("{line} {tail}"))
        .collect();
    repo.write("big-deleted.txt", joined(&text));
    repo.commit();
    assert!(repo.size("big-deleted.txt") > 100 * 1024);
    repo.git(&["rm", "-q", "big-deleted.txt"]);
    let (printed, pack) = repo.build(&[]);
    fits_not(&pack, r"^## Deleted file: big-deleted\.txt");
    fits(
        &pack,
        concat!(
            r"^## Changed hunks omitted: big-deleted\.txt \(\+0/-3000 lines in 1 hunk; ",
            r"section \d+KB, over the per-file hunk cap; deleted file\)$"
        ),
    );
    has(&pack, "## Not included (read on demand)");
    fits(
        &pack,
        r"^- big-deleted\.txt \(churn \d+; changed hunks over the per-file hunk cap\)$",
    );
    fits(&printed, r"^  omitted: big-deleted\.txt$");
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn an_empty_file_that_is_added_or_deleted_says_so() {
    let repo = Repo::new();
    repo.write("other.txt", "line one\n");
    repo.write("empty-existing.txt", "");
    repo.commit();
    // One after the other, because git takes both at once for a rename.
    repo.write("empty-add.txt", "");
    repo.git(&["add", "empty-add.txt"]);
    let (_, addition) = repo.build(&[]);
    has(&addition, "## Not shown: empty-add.txt (new file, empty)");
    check_lines(&addition);
    repo.commit();
    repo.git(&["rm", "-q", "empty-existing.txt"]);
    let (_, deletion) = repo.build(&[]);
    has(
        &deletion,
        "## Not shown: empty-existing.txt (deleted, was empty)",
    );
    check_lines(&deletion);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn an_empty_file_that_git_does_not_know_yet_says_that() {
    let repo = repo_with_an_edit();
    repo.write("untracked-empty.txt", "");
    let (_, pack) = repo.build(&[]);
    has(
        &pack,
        "## Not shown: untracked-empty.txt (new, untracked, empty)",
    );
    check_lines(&pack);
}

#[cfg(unix)]
fn link_folder(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}
/// Only `mklink` makes the kind of link that needs no rights.
#[cfg(windows)]
fn link_folder(target: &Path, link: &Path) {
    let made = Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .args([link, target])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

// runs-here: it starts only git, this program and on Windows mklink, in folders of its own.
#[test]
fn a_new_link_to_a_folder_does_not_end_the_run() {
    let target = tempfile::tempdir().unwrap();
    let repo = repo_with_an_edit();
    let inside = target.path().join("inside.txt");
    fs::write(inside, "content behind the link\n").unwrap();
    link_folder(target.path(), &repo.path().join("linked-modules"));
    let (_, pack) = repo.build(&[]);
    has(&pack, "## Full file: tracked.txt");
    // Git for Windows may walk into such a link, and then it lists the file behind it.
    let untracked = repo.git(&["ls-files", "--others", "--exclude-standard"]);
    if untracked.lines().any(|path| path == "linked-modules") {
        has(
            &pack,
            concat!(
                "## Not shown: linked-modules ",
                "(binary, missing, or >1MB; new, untracked; read on demand)"
            ),
        );
        fits(
            &pack,
            r"^- linked-modules \(churn \d+; binary, missing, or >1MB\)$",
        );
        lacks(&pack, "content behind the link");
    } else {
        let behind = "linked-modules/inside.txt";
        assert!(untracked.lines().any(|path| path == behind), "{untracked}");
        has(&pack, "## Full file: linked-modules/inside.txt");
    }
    check_lines(&pack);
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn both_files_go_to_the_folder_that_is_asked_for_and_none_to_the_usual_one() {
    let repo = repo_with_an_edit();
    repo.write("new-file.txt", "brand new\n");
    // Relative, and neither folder is there yet.
    let printed = repo.printed(&["--out-dir", "scratch/code-review"]);
    assert!(!repo.has_file(".kangentic"));
    let pack = repo.read(&format!("scratch/code-review/{PACK}"));
    has(&pack, "## Full file: tracked.txt");
    check_lines(&pack);
    let dirty = format!("scratch/code-review/{DIRTY}");
    let listed = repo.read(&dirty);
    let listed: Vec<&str> = listed.split('\n').filter(|path| !path.is_empty()).collect();
    assert_eq!(sorted(listed), ["new-file.txt", "tracked.txt"]);
    // Compared as real paths, because the temp folder of macOS lies behind a link.
    let place = pattern(r"preexisting dirty: \d+ paths -> (.+)$");
    let place = &place.captures(&printed).unwrap()[1];
    assert_eq!(
        fs::canonicalize(place).unwrap(),
        fs::canonicalize(repo.path().join(&dirty)).unwrap()
    );
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn without_a_change_not_even_the_folder_that_is_asked_for_is_made() {
    let repo = Repo::new();
    repo.write("tracked.txt", "line one\n");
    repo.commit();
    let folder = repo.path().join("scratch");
    let printed = repo.printed(&["--out-dir", folder.to_str().unwrap()]);
    assert!(printed.starts_with("NO CHANGES:"), "{printed}");
    assert!(!folder.exists());
    assert!(!repo.has_file(".kangentic"));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn shards_begin_at_a_heading_split_no_section_and_take_as_many_as_fit() {
    let repo = Repo::new();
    repo.write("base.txt", "base\n");
    repo.commit();
    // New files rank by their lines, so they come in this order.
    for (name, count) in [("big", 80), ("mid", 30), ("small", 10), ("tiny", 8)] {
        let text = joined(&lines(&format!("{name} line"), count + 1)[1..]);
        repo.write(&format!("{name}.txt"), text);
    }
    let budget = 50;
    let (printed, pack) = repo.build(&["--shard-lines", &budget.to_string()]);
    let all: Vec<&str> = pack.split('\n').collect();
    let entries = check_lines(&pack);
    // Where each section begins, and where it ends.
    let mut sections = BTreeMap::new();
    for (at, &(start, _)) in entries.iter().enumerate() {
        let end = entries.get(at + 1).map_or(all.len(), |next| next.0 - 1);
        sections.insert(start, end);
    }
    let first = entries[0].0;

    let line = pattern(r"^  shards: header 1-(\d+); (.+)$");
    let line = line.captures(&printed).unwrap();
    assert_eq!(line[1].parse::<usize>().unwrap(), first - 1);
    let shards: Vec<(usize, usize)> = line[2]
        .split(", ")
        .map(|range| {
            let (start, end) = range.split_once('-').unwrap();
            (start.parse().unwrap(), end.parse().unwrap())
        })
        .collect();

    assert_eq!(shards[0].0, first);
    assert_eq!(shards.last().unwrap().1, all.len());
    for (at, &(start, end)) in shards.iter().enumerate() {
        assert!(sections.contains_key(&start), "{shards:?}");
        assert!(all[start - 1].starts_with("## "), "{}", all[start - 1]);
        if end - start + 1 > budget {
            assert_eq!(sections.range(start..=end).count(), 1, "{shards:?}");
        }
        if let Some((next, _)) = shards.get(at + 1) {
            assert_eq!(*next, end + 1);
            assert!(sections[next] - start + 1 > budget, "{shards:?}");
        }
    }
    let shard_of = |name: &str| {
        let start = entries.iter().find(|entry| entry.1 == name).unwrap().0;
        shards
            .iter()
            .position(|shard| shard.0 <= start && start <= shard.1)
    };
    assert_eq!(shard_of("big.txt"), Some(0));
    assert!(shards[0].1 - shards[0].0 + 1 > budget);
    assert_eq!(shard_of("mid.txt"), Some(1));
    assert_eq!(shard_of("small.txt"), Some(1));
    assert_eq!(shard_of("tiny.txt"), Some(2));
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn whole_files_share_the_bytes_that_the_cap_allows() {
    let repo = Repo::new();
    repo.commit();
    for file in ["one.txt", "two.txt", "three.txt"] {
        repo.write(file, joined(&lines("a line of some length", 100)));
    }
    let size = repo.size("one.txt");
    // A whole file costs a little more than its own bytes, because each line has its number.
    for (files, wanted) in [(1, 1), (2, 2), (3, 3)] {
        let cap = (files * size * 3 / 2).to_string();
        let printed = repo.printed(&["--body-cap", &cap]);
        has(&printed, &format!("bodies packed {wanted} "));
    }
}

// runs-here: it starts only git and this program, in a repository of its own.
#[test]
fn a_file_with_the_line_ends_of_windows_shows_none_of_them() {
    let repo = Repo::new();
    repo.write("windows.txt", "one\r\ntwo\r\n");
    repo.commit();
    repo.write("windows.txt", "one\r\n2\r\n");
    repo.write("new.txt", "new\r\n");
    let (_, pack) = repo.build(&[]);
    has(&pack, &replaced("two", 2, "2"));
    has(&pack, &added(1, "new"));
    lacks(&pack, "\r");
}
