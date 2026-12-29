//! A page of `docs/`, read as far as the rules need it.

use crate::patterns::pattern;

pub struct Heading {
    pub level: usize,
    pub text: String,
    /// Counted from 1, the frontmatter included.
    pub line: usize,
}

pub struct Line {
    pub number: usize,
    pub text: String,
    /// It stands inside a fence.
    pub is_fenced: bool,
    /// Its paragraph speaks of 0.74.0.
    pub is_original: bool,
    /// All of it inside a fence, and what stands in backticks outside one.
    pub code: Vec<String>,
}

pub struct Page {
    pub path: String,
    pub text: String,
    /// What its `sources:` name.
    pub sources: Vec<String>,
    pub headings: Vec<Heading>,
    /// Without the frontmatter and the lines that open or close a fence.
    pub lines: Vec<Line>,
}

/// How many lines the frontmatter has, both `---` included.
fn frontmatter_lines(text: &str) -> usize {
    let is_edge = |line: &str| line.trim_end_matches([' ', '\t']) == "---";
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).split('\n');
    if !lines.next().is_some_and(is_edge) {
        return 0;
    }
    lines.position(is_edge).map_or(0, |inside| inside + 2)
}

fn unquoted(value: &str) -> &str {
    let value = value.trim();
    let within = |quote: char| value.strip_prefix(quote)?.strip_suffix(quote);
    within('"').or_else(|| within('\'')).unwrap_or(value)
}

/// The entries of `sources:`, each `- resource: <path>`, or the bare path. They can stand in one line, as `[a, b]`.
fn sources(frontmatter: &[&str]) -> Vec<String> {
    let mut all = frontmatter.iter().enumerate();
    let Some((start, value)) =
        all.find_map(|(at, line)| Some((at, line.strip_prefix("sources:")?.trim())))
    else {
        return Vec::new();
    };
    if let Some(list) = value.strip_prefix('[') {
        let list = list.strip_suffix(']').unwrap_or(list).split(',');
        let list = list.map(|one| unquoted(one).to_owned());
        return list.filter(|one| !one.is_empty()).collect();
    }
    let entries = frontmatter[start + 1..].iter();
    let entries = entries.take_while(|line| line.starts_with(' '));
    entries
        .filter_map(|line| {
            let line = line.trim();
            let (is_first, field) = line
                .strip_prefix("- ")
                .map_or((false, line), |field| (true, field.trim()));
            match field.split_once(':') {
                Some(("resource", path)) => Some(unquoted(path).to_owned()),
                None if is_first => Some(unquoted(field).to_owned()),
                _ => None,
            }
        })
        .collect()
}

fn is_fence(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("```") || line.starts_with("~~~")
}

fn headings(lines: &[&str], start: usize) -> Vec<Heading> {
    // A row of `#` at the end closes the heading only after a space, so `## Using C#` keeps its own.
    let heading = pattern(r"^(#{1,6})\s+(.*?)(?:\s+#+)?\s*$");
    let mut is_fenced = false;
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate().skip(start) {
        if is_fence(line) {
            is_fenced = !is_fenced;
        } else if let Some(parts) = heading.captures(line).filter(|_| !is_fenced) {
            found.push(Heading {
                level: parts[1].len(),
                text: parts[2].to_owned(),
                line: index + 1,
            });
        }
    }
    found
}

/// What stands between a run of backticks and the next one that is as long.
fn in_backticks(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find('`').map(|offset| at + offset) {
        let run = text[start..]
            .bytes()
            .take_while(|byte| *byte == b'`')
            .count();
        let span = (1..=run).rev().find_map(|ticks| {
            let inside = start + ticks;
            let first = text[inside..].chars().next()?.len_utf8();
            let end = text[inside + first..].find(&text[start..inside])? + inside + first;
            Some((inside, end, end + ticks))
        });
        at = span.map_or(start + run, |(inside, end, after)| {
            found.push(text[inside..end].trim().to_owned());
            after
        });
    }
    found
}

/// A row of a table and an item of a list each speak for themselves.
fn begins_a_paragraph(line: &str) -> bool {
    let line = line.trim_start();
    let after_number = line.trim_start_matches(|letter: char| letter.is_ascii_digit());
    line.is_empty()
        || ["|", "- ", "* ", "#"]
            .iter()
            .any(|start| line.starts_with(start))
        || (after_number.len() < line.len() && after_number.starts_with(". "))
}

fn lines(all: &[&str], start: usize) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut is_fenced = false;
    let mut paragraph = 0;
    let close = |lines: &mut Vec<Line>, paragraph: &mut usize| {
        let of_it = &mut lines[*paragraph..];
        let is_original = of_it.iter().any(|line| line.text.contains("0.74.0"));
        of_it
            .iter_mut()
            .for_each(|line| line.is_original = is_original);
        *paragraph = lines.len();
    };
    for (index, text) in all.iter().enumerate().skip(start) {
        if is_fence(text) {
            is_fenced = !is_fenced;
            continue;
        }
        if begins_a_paragraph(text) {
            close(&mut lines, &mut paragraph);
        }
        let code = if is_fenced {
            vec![(*text).to_owned()]
        } else {
            in_backticks(text)
        };
        lines.push(Line {
            number: index + 1,
            text: (*text).to_owned(),
            is_fenced,
            is_original: false,
            code,
        });
    }
    close(&mut lines, &mut paragraph);
    lines
}

impl Page {
    /// Reads all but the sections under these headings. Their lines are empty, so the others keep their numbers.
    pub fn read(path: &str, text: &str, left_out: &[&str]) -> Self {
        let text = text.replace("\r\n", "\n");
        let start = frontmatter_lines(&text);
        let mut all: Vec<&str> = text.split('\n').collect();
        let found = headings(&all, start);
        for (index, heading) in found.iter().enumerate() {
            if left_out.contains(&heading.text.as_str()) {
                let next = found[index + 1..]
                    .iter()
                    .find(|next| next.level <= heading.level);
                let end = next.map_or(all.len(), |next| next.line - 1);
                all[heading.line..end].fill("");
            }
        }
        Self {
            path: path.to_owned(),
            sources: sources(&all[..start]),
            headings: headings(&all, start),
            lines: lines(&all, start),
            text: all.join("\n"),
        }
    }
}
