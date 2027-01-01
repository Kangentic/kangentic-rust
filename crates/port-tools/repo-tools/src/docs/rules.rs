//! What a page may not do. Each rule gives a line for each thing that is wrong.

use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use regex::Regex;

use super::facts::{Facts, Names, Source, camel, is_word};
use super::lists::{
    ELECTRON_FILES, HELD_SOURCES, NEVER_MADE, NOT_OURS, OTHER_SETTINGS, OWN_ADDRESS, has,
};
use super::page::{Line, Page};
use crate::patterns::pattern;

pub type Rule = fn(&[Page], &Facts) -> Vec<String>;

pub const RULES: &[(&str, Rule)] = &[
    ("paths", paths),
    ("names", names),
    ("commands", commands),
    ("settings", settings),
    ("tabs", tabs),
    ("messages", messages),
    ("tools", tools),
    ("variables", variables),
    ("tables", tables),
    ("platforms", platforms),
];

/// Every line of every page.
fn every_line(pages: &[Page]) -> impl Iterator<Item = (&Page, &Line)> {
    pages
        .iter()
        .flat_map(|page| page.lines.iter().map(move |line| (page, line)))
}

fn at(page: &Page, line: &Line, what: &str) -> String {
    format!("{}:{}: {what}", page.path, line.number)
}

/// Whether a text has this word with no letter, digit or `_` beside it.
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(start, _)| {
        !text[..start].ends_with(is_word) && !text[start + word.len()..].starts_with(is_word)
    })
}

/// What a pattern finds, but not where one of these letters stands in front of it.
fn not_after<'text>(found: &Regex, text: &'text str, letters: &str) -> Vec<&'text str> {
    let mut all = Vec::new();
    let mut from = 0;
    while let Some(one) = found.find_at(text, from) {
        let is_after = |letter: char| is_word(letter) || letters.contains(letter);
        if text[..one.start()].ends_with(is_after) {
            from = one.start() + 1;
        } else {
            all.push(one.as_str());
            from = one.end();
        }
    }
    all
}

/// A path in the source of another program. Our own `packages/` has two folders.
fn is_of_another_project(path: &str) -> bool {
    let mut parts = path.split('/');
    let (Some(first), Some(second), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let is_ours = |name: &str| {
        let rest = second.strip_prefix(name);
        rest.is_some_and(|rest| !rest.starts_with(is_word))
    };
    second
        .chars()
        .all(|letter| is_word(letter) || letter == '-')
        && match first {
            "crates" => second.starts_with("goose") || second.starts_with("oi-kit"),
            "packages" => !second.is_empty() && !is_ours("launcher") && !is_ours("protocol"),
            _ => false,
        }
}

/// `a/{b,c}.rs` as two paths.
fn spread(written: &str) -> Vec<String> {
    let choices = written.match_indices('{').find_map(|(open, _)| {
        let inside = &written[open + 1..];
        let inside = &inside[..inside.find(['{', '}'])?];
        let after = written[open + 1 + inside.len()..].strip_prefix('}')?;
        inside
            .contains(',')
            .then_some((&written[..open], inside, after))
    });
    let Some((before, inside, after)) = choices else {
        return vec![written.to_owned()];
    };
    let one = |part: &str| spread(&format!("{before}{}{after}", part.trim()));
    inside.split(',').flat_map(one).collect()
}

/// What is wrong with a path that a page names. `is_original` allows files of the Electron app.
fn wrong_path(written: &str, facts: &Facts, is_original: bool) -> Option<String> {
    if has(NOT_OURS, written) || is_of_another_project(written) {
        return None;
    }
    let is_there = |path: &str| facts.files.contains(path) || facts.folders.contains(path);
    for one in spread(written.trim_end_matches(['.', ','])) {
        let open = [one.find(['*', '<', '{', '$', '[']), one.find("...")];
        let known = match open.into_iter().flatten().min() {
            // The folders in front of what stands for something else.
            Some(open) => one[..open].rfind('/').map_or("", |end| &one[..end]),
            None => one.strip_suffix('/').unwrap_or(&one),
        };
        let as_folder = format!("{known}/");
        let mut parts = known.split('/');
        let first = parts.next().unwrap_or_default();
        let two = parts
            .next()
            .map_or(first.to_owned(), |second| format!("{first}/{second}"));
        // A path like `src/app.ts` is of somebody's own project.
        let is_common = ["src", "tests", "build", "config", "docs"].contains(&first);
        if is_common && !facts.folders.contains(&two) && !facts.files.contains(known) {
            continue;
        }
        if !is_there(known) {
            return Some(format!("{one} is not there"));
        }
        let is_allowed = ELECTRON_FILES
            .iter()
            .any(|(allowed, _)| as_folder.starts_with(allowed));
        if !is_original && facts.is_electron(&as_folder) && !is_allowed {
            return Some(format!("{one} is of the Electron app"));
        }
    }
    None
}

/// A file or folder a page names is there, and is not one of the Electron app.
fn paths(pages: &[Page], facts: &Facts) -> Vec<String> {
    let path = pattern(
        r"(?:(?:src|crates|scripts|tests|packages|build|config|demo|docs|\.github|\.claude/(?:rules|agents|skills))/|port/(?:tasks|results|trials|inventory|experiments|index))[\w.@/*{},<>$-]*",
    );
    let link = pattern(r"\]\((?:\.\./)+((?:src|crates|scripts|tests|packages|port)/[^)\s#]*)");
    let file = pattern(r"^([\w-][\w.-]*\.(?:rs|tsx?|mjs|cjs|sql))(?::\d+)?$");
    let mut found = Vec::new();
    for page in pages {
        for source in &page.sources {
            let is_held = HELD_SOURCES.contains(&(page.path.as_str(), source.as_str()));
            let wrong = wrong_path(source, facts, false).filter(|_| !is_held);
            found.extend(wrong.map(|wrong| format!("{}: sources: {wrong}", page.path)));
        }
        for line in &page.lines {
            let linked = link.captures_iter(&line.text);
            let linked = linked.filter_map(|parts| Some(parts.get(1)?.as_str()));
            let mut written: IndexSet<&str> =
                not_after(&path, &line.text, "./@:~-").into_iter().collect();
            written.extend(linked);
            for one in written {
                let wrong = wrong_path(one, facts, line.is_original);
                found.extend(wrong.map(|wrong| at(page, line, &wrong)));
            }
            for code in line.code.iter().filter(|_| !line.is_fenced) {
                let Some(name) = file.captures(code).map(|parts| parts[1].to_owned()) else {
                    continue;
                };
                if has(NOT_OURS, &name) {
                    continue;
                }
                match facts.places.get(&name) {
                    None => found.push(at(page, line, &format!("no file is called {name}"))),
                    Some(places) => {
                        let is_electron = places.iter().all(|place| facts.is_electron(place));
                        if is_electron && !line.is_original {
                            found.push(at(page, line, &format!("{name} is of the Electron app")));
                        }
                    }
                }
            }
        }
    }
    found
}

/// `readDiff` as `read_diff`. Capitals in a row are one word, but for the last one before a small letter.
fn snake(name: &str) -> String {
    let letters: Vec<char> = name.chars().collect();
    let is = |at: Option<usize>, kind: fn(&char) -> bool| {
        at.and_then(|at| letters.get(at)).is_some_and(kind)
    };
    let mut snake = String::new();
    for (index, letter) in letters.iter().enumerate() {
        let is_first = !is(index.checked_sub(1), char::is_ascii_uppercase)
            || is(Some(index + 1), char::is_ascii_lowercase);
        if letter.is_ascii_uppercase() && is_first && index > 0 {
            snake.push('_');
        }
        snake.push(letter.to_ascii_lowercase());
    }
    snake
}

/// Finds the name in a piece of code that stands for something in ours: `a.b()` is `b`, and `A_B` and `AbCd` are
/// themselves.
pub struct NameReader {
    call: Regex,
    name: Regex,
}

impl Default for NameReader {
    fn default() -> Self {
        Self {
            call: pattern(r"^(?:[\w<>]+(?:\.|::))*([A-Za-z_]\w*)\([^()]*\)$"),
            name: pattern(
                r"^(?:[A-Za-z]\w*(?:\.|::))*([A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+|[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]*)+|[a-z][a-z0-9]*(?:[A-Z][a-z0-9]*)+|[a-z]+(?:_[a-z0-9]+)+)$",
            ),
        }
    }
}

impl NameReader {
    pub fn name_in<'code>(&self, code: &'code str) -> Option<&'code str> {
        let parts = self
            .call
            .captures(code)
            .or_else(|| self.name.captures(code))?;
        Some(parts.get(1)?.as_str())
    }
}

/// A function, constant or type a page names is not one that only the Electron app has, nor its Rust spelling when no
/// crate has it.
fn names(pages: &[Page], facts: &Facts) -> Vec<String> {
    let reader = NameReader::default();
    let mut found = Vec::new();
    for (page, line) in every_line(pages).filter(|(_, line)| !line.is_fenced) {
        for name in line.code.iter().filter_map(|code| reader.name_in(code)) {
            let is_ours = facts.words.contains(name) || facts.words.contains(&snake(name));
            if is_ours || has(NOT_OURS, name) {
                continue;
            }
            let original = camel(name);
            if facts.electron_names.contains(name) {
                if !line.is_original {
                    found.push(at(
                        page,
                        line,
                        &format!(
                            "{name} is a name of the Electron app, and nothing in crates/ has it"
                        ),
                    ));
                }
            } else if facts.electron_names.contains(&original) {
                found.push(at(page, line, &format!(
                    "{name} is {original} of the Electron app in Rust spelling, and nothing in crates/ is called so"
                )));
            }
        }
    }
    found
}

/// `npm run`, `node scripts/`, and the commands and flags of the app.
fn commands(pages: &[Page], facts: &Facts) -> Vec<String> {
    let npm = pattern(r"\bnpm run ([\w:-]+)");
    let node = pattern(r"\bnode (scripts/[\w./-]+)");
    let app = pattern(r"\bcargo run\b.*?-p kangentic-app\b(.*)$");
    let note = pattern(r"\s#.*$");
    let mut found = Vec::new();
    for (page, line) in every_line(pages) {
        let mut say = |what: String| found.push(at(page, line, &what));
        for code in &line.code {
            for script in npm.captures_iter(code).map(|parts| parts[1].to_owned()) {
                let is_known = facts.npm_scripts.contains(&script);
                if !is_known && !has(NOT_OURS, &format!("npm run {script}")) {
                    say(format!("npm run {script} is not in package.json"));
                }
            }
            for script in node.captures_iter(code).map(|parts| parts[1].to_owned()) {
                if !facts.files.contains(&script) && !has(NOT_OURS, &script) {
                    say(format!("node {script}: there is no such script"));
                }
            }
            let after = app
                .captures(code)
                .map(|parts| parts[1].to_owned())
                .unwrap_or_default();
            let words = after.split_once(" -- ").map_or("", |(_, words)| words);
            let words = note.replace(words, "");
            let words: Vec<&str> = words.split_whitespace().collect();
            let command = words.first().filter(|first| !first.starts_with(['-', '<']));
            if let Some(command) = command.filter(|command| !facts.app_commands.contains(**command))
            {
                say(format!("the app has no command {command}"));
            }
            for flag in words.iter().filter(|word| word.starts_with("--")) {
                let name = flag.split('=').next().unwrap_or_default();
                if !facts.app_flags.contains(name) {
                    say(format!("the app has no flag {flag}"));
                }
            }
        }
    }
    found
}

const APP_CONFIG: &str = "docs/settings/app-config.md";
const BOARD_CONFIG: &str = "docs/settings/board-config.md";

/// `a.b.c` as `a`, `a.b` and `a.b.c`.
fn with_parts_above(key: &str) -> impl DoubleEndedIterator<Item = &str> {
    let ends = key
        .match_indices('.')
        .map(|(end, _)| end)
        .chain([key.len()]);
    ends.map(|end| &key[..end]).collect::<Vec<_>>().into_iter()
}

/// The settings that have no row on their page. An object whose row says what is in it needs none for each part,
/// unless it has some.
fn settings_without_a_row<'facts>(page: &Page, facts: &'facts Facts) -> Vec<&'facts String> {
    let row = pattern(r"(?m)^\| `([\w.<>]+)`");
    let rows: HashSet<&str> = row
        .captures_iter(&page.text)
        .filter_map(|parts| Some(parts.get(1)?.as_str()))
        .collect();
    let headings: HashSet<&str> = page
        .headings
        .iter()
        .map(|heading| heading.text.as_str())
        .collect();
    let sections: HashSet<&str> = rows
        .iter()
        .flat_map(|row| with_parts_above(row).rev().skip(1))
        .collect();
    let has_place = |key: &str| rows.contains(key) || headings.contains(key);
    let is_said = |key: &str| {
        has_place(key)
            || sections.contains(key)
            || with_parts_above(key)
                .rev()
                .skip(1)
                .any(|part| has_place(part) && !sections.contains(part))
    };
    facts
        .settings
        .all
        .iter()
        .filter(|key| !is_said(key))
        .collect()
}

/// Each key of the settings and of the board file is on its page, and a key a page names is a key.
fn settings(pages: &[Page], facts: &Facts) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(page) = pages.iter().find(|page| page.path == APP_CONFIG) {
        let missing = settings_without_a_row(page, facts);
        found.extend(
            missing
                .iter()
                .map(|key| format!("{APP_CONFIG}: {key} is missing")),
        );
    }
    if let Some(page) = pages.iter().find(|page| page.path == BOARD_CONFIG) {
        let missing = facts
            .board_keys
            .iter()
            .filter(|key| !has_word(&page.text, key));
        found.extend(missing.map(|key| format!("{BOARD_CONFIG}: {key} is missing")));
    }
    let sections: HashSet<&str> = facts
        .settings
        .all
        .iter()
        .filter_map(|key| Some(key.split_once('.')?.0))
        .collect();
    let in_section = pattern(r"^(\w+)\.[a-z]\w*(?:\.\w+)*$");
    for (page, line) in every_line(pages).filter(|(_, line)| !line.is_fenced && !line.is_original) {
        for code in &line.code {
            let section = in_section.captures(code).map(|parts| parts[1].to_owned());
            if !section.is_some_and(|section| sections.contains(section.as_str())) {
                continue;
            }
            // Below some settings the keys are the user's own names.
            let is_open = with_parts_above(code)
                .rev()
                .skip(1)
                .any(|part| facts.settings.open.contains(part));
            if is_open || facts.settings.all.contains(code) || facts.setting_rows.contains(code) {
                continue;
            }
            // `agent.spawn` can be a call as well as a setting. It is one when the code has the name.
            let last = code
                .rsplit_once('.')
                .map_or(code.as_str(), |(_, last)| last);
            let is_row = page.path == APP_CONFIG && line.text.starts_with(&format!("| `{code}`"));
            if is_row || !(facts.words.contains(last) || facts.words.contains(&snake(last))) {
                found.push(at(page, line, &format!("there is no setting {code}")));
            }
        }
    }
    found
}

/// `Settings > X` names a tab.
fn tabs(pages: &[Page], facts: &Facts) -> Vec<String> {
    let named = pattern(r"\bSettings (?:>|->) \**([A-Z][\w& ]*)");
    let mut found = Vec::new();
    for (page, line) in every_line(pages).filter(|(_, line)| !line.is_fenced && !line.is_original) {
        for written in named
            .captures_iter(&line.text)
            .map(|parts| parts[1].to_owned())
        {
            // The name can go on in the next line.
            let begun = format!("{} ", written.trim());
            let goes_on = line.text.ends_with(&written);
            let is_tab = |tab: &String| {
                let rest = written.strip_prefix(tab.as_str());
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
                    || (goes_on && tab.starts_with(&begun))
            };
            let is_other = OTHER_SETTINGS
                .iter()
                .any(|(name, _)| written.starts_with(name));
            if !is_other && !facts.tabs.iter().any(is_tab) {
                let what = format!("the settings have no tab \"{}\"", written.trim());
                found.push(at(page, line, &what));
            }
        }
    }
    found
}

const IPC_PAGES: &str = "docs/architecture/ipc/";

/// Each message between a window and the core is on a page of its folder, and a message a page names is one.
fn messages(pages: &[Page], facts: &Facts) -> Vec<String> {
    let mut found = Vec::new();
    let ipc: Vec<&Page> = pages
        .iter()
        .filter(|page| page.path.starts_with(IPC_PAGES))
        .collect();
    if !ipc.is_empty() {
        let is_said = |message: &str| {
            let message = format!("`{message}`");
            ipc.iter().any(|page| page.text.contains(&message))
        };
        let missing = facts.messages.iter().filter(|message| !is_said(message));
        found.extend(missing.map(|message| format!("{IPC_PAGES}: {message} is on no page")));
    }
    let areas: HashSet<&str> = facts
        .messages
        .iter()
        .filter_map(|message| Some(message.split_once(':')?.0))
        .collect();
    let message = pattern("^([a-zA-Z]+):[a-z][A-Za-z]*(?::[A-Za-z]+)*$");
    for (page, line) in every_line(pages).filter(|(_, line)| !line.is_original) {
        for code in &line.code {
            let area = message.captures(code).map(|parts| parts[1].to_owned());
            let is_ours = area.is_some_and(|area| areas.contains(area.as_str()));
            if is_ours && !facts.messages.contains(code) && !facts.labels.contains(code) {
                found.push(at(page, line, &format!("there is no message {code}")));
            }
        }
    }
    found
}

const MCP_PAGES: &str = "docs/integrations/mcp-server/";
const PANE_PAGE: &str = "docs/integrations/mcp-server/browser-panes.md";

/// Each tool has its heading, and the two lists of what locks the pane are right.
fn tools(pages: &[Page], facts: &Facts) -> Vec<String> {
    let mut found = Vec::new();
    let is_reference =
        |page: &&Page| page.path.starts_with(MCP_PAGES) && !page.path.ends_with("/index.md");
    let reference: Vec<&Page> = pages.iter().filter(is_reference).collect();
    if !reference.is_empty() {
        let headings = reference.iter().flat_map(|page| &page.headings);
        let headings: HashSet<String> = headings
            .map(|heading| heading.text.replace('`', "").trim().to_owned())
            .collect();
        let missing = facts.tools.iter().filter(|tool| !headings.contains(*tool));
        found.extend(missing.map(|tool| format!("{MCP_PAGES}: {tool} has no heading")));
    }
    let named = pattern(r"\bkangentic_[a-z]+(?:_[a-z]+)+\b");
    for (page, line) in every_line(pages).filter(|(_, line)| !line.is_original) {
        for tool in named.find_iter(&line.text) {
            // `kangentic_browser_open*` and `kangentic_find_task<...>` stand for something else.
            let is_part = line.text[tool.end()..].starts_with(['*', '_', '<', '{']);
            let tool = tool.as_str();
            let is_one = facts.tools.contains(tool) || facts.dev_tools.contains(tool);
            if !is_part && !is_one && !has(NEVER_MADE, tool) {
                found.push(at(page, line, &format!("there is no tool {tool}")));
            }
        }
    }
    if let Some(page) = pages.iter().find(|page| page.path == PANE_PAGE) {
        let short = pattern("`(?:kangentic_browser)?_?([a-z_]+)`");
        for (start, listed) in [
            ("- **Lock the pane.**", &facts.locks),
            ("- **Leave the pane to the user.**", &facts.leaves),
        ] {
            let item = page.text.find(start).map_or("", |at| &page.text[at..]);
            let end = [item.find("\n- "), item.find("\n\n")]
                .into_iter()
                .flatten()
                .min();
            let written = short.captures_iter(&item[..end.unwrap_or(item.len())]);
            let written: Names = written
                .map(|parts| {
                    let name = parts[1].strip_prefix('_').unwrap_or(&parts[1]);
                    format!("kangentic_browser_{name}")
                })
                .collect();
            let missing = listed.iter().filter(|tool| !written.contains(*tool));
            found.extend(missing.map(|tool| format!("{PANE_PAGE}: \"{start}\" lacks {tool}")));
            let wrong = written
                .iter()
                .filter(|tool| facts.tools.contains(*tool) && !listed.contains(*tool));
            found.extend(wrong.map(|tool| {
                format!("{PANE_PAGE}: \"{start}\" names {tool}, which does the other")
            }));
        }
    }
    found
}

const VARIABLE_PAGES: [&str; 2] = [
    "docs/architecture/automations/transition-engine.md",
    "docs/architecture/system-overview.md",
];

/// Each template variable is on the two pages that list them.
fn variables(pages: &[Page], facts: &Facts) -> Vec<String> {
    let mut found = Vec::new();
    for page in pages
        .iter()
        .filter(|page| VARIABLE_PAGES.contains(&page.path.as_str()))
    {
        for variable in facts.variables.iter().map(|name| format!("{{{{{name}}}}}")) {
            if !page.text.contains(&variable) {
                found.push(format!("{}: {variable} is missing", page.path));
            }
        }
    }
    found
}

const DATABASE_PAGES: &str = "docs/database/";

/// The part of a page that is about a table.
struct Place<'page> {
    page: &'page Page,
    /// The line of its heading.
    line: usize,
    body: Vec<&'page str>,
    /// All tables the heading names, when it names several.
    together: Vec<String>,
}

/// The tables the pages describe, each where it is described last.
fn described<'page>(database: &[&'page Page], facts: &Facts) -> IndexMap<String, Place<'page>> {
    let one = pattern(r"^`?(\w+)`? (?:table\b|\(FTS5\))");
    let mut described = IndexMap::new();
    for page in database {
        let lines: Vec<&str> = page.text.split('\n').collect();
        for (index, heading) in page.headings.iter().enumerate() {
            let end = page
                .headings
                .get(index + 1)
                .map_or(lines.len(), |next| next.line - 1);
            let table = one.captures(&heading.text).map(|parts| parts[1].to_owned());
            let mut together = Vec::new();
            if heading.text.ends_with(" tables") {
                let names = heading.text.split(|letter: char| !is_word(letter));
                together.extend(
                    names
                        .filter(|name| facts.tables.contains_key(*name))
                        .map(str::to_owned),
                );
            }
            let named = table.map_or_else(|| together.clone(), |table| vec![table]);
            for name in named {
                let body = lines[heading.line..end].to_vec();
                let together = together.clone();
                described.insert(
                    name,
                    Place {
                        page,
                        line: heading.line,
                        body,
                        together,
                    },
                );
            }
        }
    }
    described
}

/// Each table and column of the databases is on a page of `docs/database/`, and a column of a page is in its table.
fn tables(pages: &[Page], facts: &Facts) -> Vec<String> {
    let database: Vec<&Page> = pages
        .iter()
        .filter(|page| page.path.starts_with(DATABASE_PAGES))
        .collect();
    if database.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let described = described(&database, facts);
    for (table, columns) in &facts.tables {
        let Some(place) = described.get(table) else {
            let named = format!("`{table}`");
            if !database.iter().any(|page| page.text.contains(&named)) {
                found.push(format!("{DATABASE_PAGES}: the table {table} is on no page"));
            }
            continue;
        };
        let missing = columns
            .iter()
            .filter(|column| !place.body.iter().any(|line| has_word(line, column)));
        found.extend(missing.map(|column| {
            format!(
                "{}:{}: {table}.{column} is missing",
                place.page.path, place.line
            )
        }));
    }
    let old = pattern("(?i)retired|legacy|vec0");
    for (
        table,
        Place {
            page,
            line,
            body,
            together,
        },
    ) in &described
    {
        let named = if together.is_empty() {
            std::slice::from_ref(table)
        } else {
            together
        };
        let tables: Vec<&Names> = named
            .iter()
            .filter_map(|name| facts.tables.get(name))
            .collect();
        if tables.is_empty() {
            if !body.iter().any(|line| old.is_match(line)) {
                found.push(format!("{}:{line}: there is no table {table}", page.path));
            }
            continue;
        }
        let head = body.iter().position(|row| row.starts_with("| Column |"));
        let rows = body
            .iter()
            .enumerate()
            .skip(head.map_or(body.len(), |head| head + 2));
        for (index, row) in rows.take_while(|(_, row)| row.starts_with('|')) {
            let column = row.split('|').nth(1).unwrap_or_default().replace('`', "");
            let column = column.trim();
            if !tables.iter().any(|columns| columns.contains(column)) {
                let number = line + index + 1;
                found.push(format!(
                    "{}:{number}: {table} has no column {column}",
                    page.path
                ));
            }
        }
    }
    found
}

const ARTIFACT_PAGE: &str = "docs/integrations/artifacts.md";

/// Each service whose links are recognised has its row, and the number of logos and the list of those without one are
/// right.
fn platforms(pages: &[Page], facts: &Facts) -> Vec<String> {
    let Some(page) = pages.iter().find(|page| page.path == ARTIFACT_PAGE) else {
        return vec![format!("{ARTIFACT_PAGE}: the page is not there")];
    };
    let rows: HashSet<&str> = page
        .text
        .split('\n')
        .filter_map(|line| line.strip_prefix("| ")?.split('|').next())
        .map(str::trim)
        .collect();
    let without_a_row = facts
        .platforms
        .values()
        .filter(|name| !rows.contains(name.as_str()));
    let mut found: Vec<String> = without_a_row
        .map(|name| format!("{ARTIFACT_PAGE}: {name} has no row"))
        .collect();

    // A sentence can go over the end of a line.
    let text = page.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let number = pattern(r"(\d+) platforms have one").captures(&text);
    let logos = facts.logos.len();
    if number.is_none_or(|parts| parts[1] != logos.to_string()) {
        found.push(format!(
            "{ARTIFACT_PAGE}: it has to say that {logos} platforms have one"
        ));
    }
    let listed = pattern(r"([^.]*) have none in either set").captures(&text);
    let listed = listed.map_or_else(String::new, |parts| parts[1].replace(" and ", ", "));
    let listed: Names = listed
        .split(", ")
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect();
    let without_a_logo: Names = facts
        .platforms
        .iter()
        .filter(|(id, _)| !facts.logos.contains(*id))
        .map(|(_, name)| name.clone())
        .collect();
    let missing = without_a_logo.difference(&listed);
    found.extend(missing.map(|name| {
        format!("{ARTIFACT_PAGE}: {name} has no logo, and the list of those lacks it")
    }));
    let wrong = listed.difference(&without_a_logo);
    found
        .extend(wrong.map(|name| format!("{ARTIFACT_PAGE}: {name} is no platform without a logo")));
    found
}

/// The file with the news that every installed app reads.
pub const NEWS: &str = "announcements.json";

/// The news link only to pages of the website that the app links to as well. The website keeps those where they are, and a
/// change of the file reaches everybody without a release.
pub fn news(text: &str, facts: &Facts) -> Vec<String> {
    let website = pattern(r#"https?://(?:www\.)?kangentic\.com[^"\s]*"#);
    let links = website.find_iter(text).map(|link| link.as_str());
    links
        .filter(|link| !facts.website.contains(*link))
        .map(|link| format!("{NEWS}: {link} is no address of docs_links.rs"))
        .collect()
}

/// The folders of pages that a Rust file may mean when it names one. Any other could be of the reader.
const FOLDERS: [&str; 10] = [
    "architecture",
    "audits",
    "contributing",
    "database",
    "integrations",
    "platforms",
    "releases",
    "research",
    "settings",
    "telemetry",
];

/// A page that a Rust file names is there, and links to the website are written in one file.
pub fn code(rust: &[Source], facts: &Facts) -> Vec<String> {
    let test = pattern(r"(?:^|/)(?:tests?|examples|testing)(?:/|\.rs$)|_tests?\.rs$");
    let named = pattern(r"docs/[\w./-]+\.md\b");
    let website = pattern(r"https?://(?:www\.)?kangentic\.com");
    let mut found = Vec::new();
    for Source { path, text } in rust {
        if !(text.contains("docs/") || text.contains("kangentic.com")) || test.is_match(path) {
            continue;
        }
        for (index, line) in text.split('\n').enumerate() {
            for page in not_after(&named, line, "/") {
                let folder = page.split('/').nth(1).unwrap_or_default();
                let is_ours = FOLDERS.contains(&folder) || folder == "user-guide";
                if is_ours && !facts.files.contains(page) {
                    found.push(format!("{path}:{}: {page} is not there", index + 1));
                }
            }
            if website.is_match(line) && !has(OWN_ADDRESS, path) {
                found.push(format!(
                    "{path}:{}: take the address from docs_links.rs",
                    index + 1
                ));
            }
        }
    }
    found
}
