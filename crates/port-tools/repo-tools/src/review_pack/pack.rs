//! Puts the pack together. Every changed file is one section, and every changed line is in it once.

use std::sync::LazyLock;

use regex::Regex;

use super::change::FileChange;
use super::render::{self, Rendered, Window};
use crate::patterns::pattern;

/// Around each hunk of a file that is under the cap of the whole files, and of every other.
const BODY_CONTEXT: usize = 20;
const HUNK_CONTEXT: usize = 3;
/// A section over this many bytes becomes one line. It is about this file alone: with one limit for all of them, a
/// file would come or go with what else changed.
const SECTION_CAP: usize = 100 * 1024;
/// A file is shown by windows when they take at most this share of the whole.
const WINDOWED_SHARE: f64 = 0.85;

/// Files that a tool wrote. They are named and never shown: port-check proves a recording.
static GENERATED: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(crates/(?:[^/]+/)+fixtures/[^/]+\.json|Cargo\.lock)$"));

enum Shown {
    /// Its lines, whole or in windows.
    Lines(Vec<String>),
    /// Only its hunks: it is deleted or too large.
    Hunks,
    /// Nothing, for this reason.
    Nothing(String),
}

pub struct Entry {
    path: String,
    pub churn: usize,
    shown: Shown,
    has_lines: bool,
    /// None for a file git does not know, and for one that is back to what it was.
    change: Option<FileChange>,
    hunks: Vec<super::Hunk>,
    /// What each heading ends with.
    suffix: String,
}

/// Why a file has no lines here. A heading names its file up to the last ` (`, so no reason has one.
fn why_nothing(
    change: Option<&FileChange>,
    has_lines: bool,
    is_untracked: bool,
    some_unread: bool,
) -> String {
    let Some(change) = change else {
        let reason = match (has_lines, is_untracked) {
            (false, true) => "binary, missing, or >1MB; new, untracked; read on demand",
            (false, false) => "binary, missing, or >1MB; read on demand",
            (true, true) => "new, untracked, empty",
            // Whose block could not be read is just what nobody knows, so it names both.
            _ if some_unread => {
                "no net change against the merge base, or one of the unparsed raw diff blocks at the end of the pack is this file"
            }
            _ => {
                "no net change against the merge base; changed in a commit and reverted in the working tree"
            }
        };
        return reason.to_owned();
    };
    let is_empty = change.hunks.is_empty();
    match (&change.renamed_from, &change.mode) {
        (Some(from), _) if change.is_binary => format!("binary; renamed from {from}"),
        _ if change.is_binary => "binary".to_owned(),
        (Some(from), _) if is_empty => format!("renamed from {from}, content unchanged"),
        (_, Some((old, new))) if is_empty => format!("mode {old} -> {new}, content unchanged"),
        _ if is_empty && change.is_new => "new file, empty".to_owned(),
        _ if is_empty && change.is_deleted => "deleted, was empty".to_owned(),
        _ => "binary, missing, or >1MB; read on demand".to_owned(),
    }
}

impl Entry {
    /// `some_unread`: git printed a change whose file nobody could tell.
    pub fn new(
        path: String,
        churn: usize,
        lines: Option<Vec<String>>,
        change: Option<FileChange>,
        is_untracked: bool,
        some_unread: bool,
    ) -> Self {
        let mut hunks = change
            .as_ref()
            .map(|change| change.hunks.clone())
            .unwrap_or_default();
        if let Some(lines) = lines.as_ref().filter(|_| is_untracked) {
            // Every line of a file that git does not know is new, but not the empty one after the last line feed.
            let new_length = lines.len() - usize::from(lines.last().is_some_and(String::is_empty));
            if new_length > 0 {
                hunks = vec![super::Hunk {
                    new_start: 1,
                    new_length,
                    ..super::Hunk::default()
                }];
            }
        }
        let mut suffix = String::new();
        if is_untracked {
            suffix += "; new, untracked; every line is added";
        } else if change.as_ref().is_some_and(|change| change.is_new) {
            suffix += "; new file; every line is added";
        }
        if let Some(from) = change
            .as_ref()
            .and_then(|change| change.renamed_from.as_ref())
        {
            suffix += &format!("; renamed from {from}");
        }
        let has_lines = lines.is_some();
        let has_hunks = !hunks.is_empty();
        let shown = match lines {
            Some(lines) if has_hunks => Shown::Lines(lines),
            None if has_hunks && change.as_ref().is_some_and(|change| !change.is_binary) => {
                Shown::Hunks
            }
            _ => Shown::Nothing(why_nothing(
                change.as_ref(),
                has_lines,
                is_untracked,
                some_unread,
            )),
        };
        Self {
            path,
            churn,
            shown,
            has_lines,
            change,
            hunks,
            suffix,
        }
    }

    fn is_generated(&self) -> bool {
        GENERATED.is_match(&self.path)
    }

    fn removed(&self) -> impl Iterator<Item = &String> {
        self.hunks.iter().flat_map(|hunk| &hunk.removed)
    }

    /// The whole file or its windows, whichever is worth it, and how it is headed.
    fn body(&self, lines: &[String], plain_bytes: usize) -> (String, Rendered, bool) {
        let (path, suffix, total) = (&self.path, &self.suffix, lines.len());
        let removed_bytes: usize = self.removed().map(|text| 8 + text.len()).sum();
        let whole_bytes = plain_bytes + total + removed_bytes;
        let windows: Vec<Window> = render::windows(&self.hunks, total, BODY_CONTEXT);
        let windowed = render::body(lines, &self.hunks, &windows);
        if !windows.is_empty() && windowed.text.len() as f64 <= whole_bytes as f64 * WINDOWED_SHARE
        {
            let many = if windows.len() == 1 { "" } else { "s" };
            // It says what is left out. Else a finder reads the whole file once more.
            let heading = format!(
                "## Partial file: {path} ({total} lines total; every changed hunk shown with {BODY_CONTEXT} lines of context, in {} window{many}; unchanged runs between them are marked and omitted; line numbers prefixed and exact{suffix})",
                windows.len()
            );
            return (heading, windowed, true);
        }
        let heading =
            format!("## Full file: {path} ({total} lines; line numbers prefixed{suffix})");
        (
            heading,
            render::body(lines, &self.hunks, &[(1, total)]),
            false,
        )
    }

    /// The hunks of a file, or none when they are too many to be shown.
    fn hunk_section(&self, lines: Option<&[String]>) -> (String, Option<Rendered>) {
        let (path, suffix, count) = (&self.path, &self.suffix, self.hunks.len());
        let word = if count == 1 { "hunk" } else { "hunks" };
        let is_deleted = self.change.as_ref().is_some_and(|change| change.is_deleted);
        let removed = self.removed().count();
        let (heading, section) = match lines {
            Some(lines) => {
                let windows = render::windows(&self.hunks, lines.len(), HUNK_CONTEXT);
                let heading = format!(
                    "## Changed hunks: {path} ({} lines total; {count} {word} with {HUNK_CONTEXT} lines of context; unchanged runs between them are marked and omitted; line numbers prefixed and exact{suffix})",
                    lines.len()
                );
                (heading, render::body(lines, &self.hunks, &windows))
            }
            None => {
                let heading = if is_deleted {
                    format!("## Deleted file: {path} ({removed} lines removed{suffix})")
                } else {
                    format!(
                        "## Changed hunks: {path} (over 1MB, body not read; {count} {word} with 0 lines of context; line numbers prefixed and exact{suffix})"
                    )
                };
                (heading, render::hunks_only(&self.hunks))
            }
        };
        let is_generated = self.is_generated();
        if !is_generated && section.text.len() <= SECTION_CAP {
            return (heading, Some(section));
        }
        let added: usize = self.hunks.iter().map(|hunk| hunk.new_length).sum();
        let heading = format!(
            "## Changed hunks omitted: {path} (+{added}/-{removed} lines in {count} {word}; section {}, {}; {}{suffix})",
            super::kilobytes(section.text.len()),
            if is_generated {
                "generated"
            } else {
                "over the per-file hunk cap"
            },
            if is_deleted {
                "deleted file"
            } else {
                "read on demand"
            },
        );
        (heading, None)
    }
}

/// What a whole file costs with its numbers and no marks. The cap counts this.
fn plain_bytes(lines: &[String]) -> usize {
    let digits = |number: usize| number.to_string().len().max(5);
    let texts: usize = lines
        .iter()
        .enumerate()
        .map(|(index, text)| digits(index + 1) + 1 + text.len())
        .sum();
    texts + lines.len().saturating_sub(1)
}

pub struct Pack {
    pub text: String,
    pub total_lines: usize,
    pub bodies: usize,
    pub windowed: usize,
    pub body_bytes: usize,
    pub budget_used: usize,
    /// Those that are over the limit included.
    pub hunk_sections: usize,
    pub stubs: usize,
    /// What a finder has to read by itself.
    pub not_included: Vec<String>,
    /// The line each section begins at.
    pub sections_at: Vec<usize>,
}

impl Pack {
    /// Takes whole files as long as they fit under `body_cap`, in the order given, and shows the hunks of all others.
    pub fn build(entries: Vec<Entry>, body_cap: usize, unread: &[String]) -> Self {
        let mut pack = Self {
            text: String::new(),
            total_lines: 0,
            bodies: 0,
            windowed: 0,
            body_bytes: 0,
            budget_used: 0,
            hunk_sections: 0,
            stubs: 0,
            not_included: Vec::new(),
            sections_at: Vec::new(),
        };
        let mut omitted = String::new();
        let mut sections: Vec<(&str, String, Option<Rendered>)> = Vec::new();
        for entry in &entries {
            let mut omit = |reason: &str| {
                omitted += &format!("\n- {} (churn {}; {reason})", entry.path, entry.churn);
                pack.not_included.push(entry.path.clone());
            };
            let (heading, section) = match &entry.shown {
                Shown::Nothing(reason) => {
                    match &entry.change {
                        Some(change) if change.is_binary => omit("binary"),
                        None if !entry.has_lines => omit("binary, missing, or >1MB"),
                        _ => {}
                    }
                    (format!("## Not shown: {} ({reason})", entry.path), None)
                }
                shown => {
                    let lines = if let Shown::Lines(lines) = shown {
                        Some(lines.as_slice())
                    } else {
                        None
                    };
                    // The cap counts what the file costs whole. What windows save goes to no other file, because a
                    // larger one would then push out several that fit today.
                    let whole = lines
                        .filter(|_| !entry.is_generated())
                        .map(|lines| (lines, plain_bytes(lines)))
                        .filter(|(_, bytes)| pack.budget_used + bytes <= body_cap);
                    if let Some((lines, bytes)) = whole {
                        let (heading, section, is_windowed) = entry.body(lines, bytes);
                        pack.budget_used += bytes;
                        pack.bodies += 1;
                        pack.windowed += usize::from(is_windowed);
                        pack.body_bytes += section.text.len();
                        (heading, Some(section))
                    } else {
                        let (heading, section) = entry.hunk_section(lines);
                        pack.hunk_sections += 1;
                        if section.is_none() {
                            pack.stubs += 1;
                            let generated = entry.is_generated();
                            omit(if generated {
                                "generated"
                            } else {
                                "changed hunks over the per-file hunk cap"
                            });
                        }
                        (heading, section)
                    }
                }
            };
            sections.push((&entry.path, heading, section));
        }
        if !unread.is_empty() {
            let text = unread.concat();
            let text = text.strip_suffix('\n').unwrap_or(&text).to_owned();
            let section = Rendered {
                lines: text.split('\n').count(),
                text,
            };
            sections.push((
                "Union diff (unparsed)",
                "## Union diff (unparsed)".to_owned(),
                Some(section),
            ));
        }
        pack.write(&sections, &omitted);
        pack
    }

    fn write(&mut self, sections: &[(&str, String, Option<Rendered>)], omitted: &str) {
        let mut tail = "## Contents (start line)\n".to_owned();
        // Two lines above, the heading of the contents, a line for each section, an empty one.
        let mut at = 2 + 1 + sections.len() + 1 + 1;
        for (label, _, section) in sections {
            tail += &format!("- line {at}: {label}\n");
            self.sections_at.push(at);
            at += 1 + section.as_ref().map_or(0, |section| section.lines) + 1;
        }
        for (_, heading, section) in sections {
            tail += &format!("\n{heading}\n");
            if let Some(section) = section {
                tail += &section.text;
                tail.push('\n');
            }
        }
        if !omitted.is_empty() {
            tail += &format!("\n## Not included (read on demand){omitted}");
        }
        // Finders size their reads by this number, so it is counted and not worked out.
        self.total_lines = 2 + tail.split('\n').count();
        let kind = if self.bodies > 0 {
            format!(
                "Full pack (bodies at {BODY_CONTEXT} lines of context, other files at {HUNK_CONTEXT})."
            )
        } else {
            format!("Light pack (every file at {HUNK_CONTEXT} lines of context).")
        };
        self.text = format!(
            "Total lines: {}. Read sequentially with offset/limit, at most 1000 lines per Read call (a longer read can pass the Read tool's token cap).\n\
             {kind} Line format: <marker><line number, 5 wide><tab><text>; marker \"+\" added, \"-\" removed (no line number, shown in place before the line that follows), \" \" unchanged.\n{tail}",
            self.total_lines
        );
    }

    /// Ranges of at most `budget` lines. A section is never split, because half a file looks as if something was
    /// missing in it. What comes after the last section is in its range.
    pub fn shards(&self, budget: usize) -> Vec<Window> {
        let ends = self
            .sections_at
            .iter()
            .skip(1)
            .map(|next| next - 1)
            .chain([self.total_lines]);
        let mut shards: Vec<Window> = Vec::new();
        for (start, end) in self.sections_at.iter().copied().zip(ends) {
            match shards.last_mut() {
                Some(last) if end + 1 - last.0 <= budget => last.1 = end,
                _ => shards.push((start, end)),
            }
        }
        shards
    }
}
