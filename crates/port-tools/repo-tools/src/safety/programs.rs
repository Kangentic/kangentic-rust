//! Which files below `tests/` belong to a test program.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use super::crates::RustCrate;
use super::functions::closing_brace;
use crate::patterns::pattern;
use crate::rust_code::blank;

static INLINE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?-u:\b)mod\s+((?-u:\w)+)\s*\{"));
static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?(?-u:\b)mod\s+((?-u:\w)+)\s*;")
});
static GIVEN_PATH: LazyLock<Regex> = LazyLock::new(|| pattern(r#"#\[path\s*=\s*"([^"]+)"\]"#));
static PROGRAM_PATH: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?m)^path\s*=\s*"(tests/[^"]+)""#));
static NAMES_ALL_PROGRAMS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^autotests\s*=\s*false"));
static IS_ROOT: LazyLock<Regex> = LazyLock::new(|| pattern(r"/(?:lib|main|mod)\.rs$"));

/// A file that a `mod` line can mean. `is_root`: its own `mod` lines are looked for beside it, as for the root of a
/// program, for `mod.rs` and for a file that a `#[path]` names. In `a/b.rs` a line means `a/b/name.rs`.
struct Module {
    file: String,
    is_root: bool,
}

/// One path below another, without `.` and `..`.
fn joined(folder: &str, below: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(below.split('/')) {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

fn modules_of(file: &str, text: &str, is_root: bool) -> Vec<Module> {
    let (code, _) = blank(text);
    let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
    let inline = INLINE.captures_iter(&code).filter_map(|found| {
        let all = found.get(0)?;
        let end = closing_brace(&code, all.end() - 1);
        Some((all.start(), end, found.get(1)?.as_str()))
    });
    let inline: Vec<_> = inline.collect();
    let mut modules = Vec::new();
    for found in ELSEWHERE.captures_iter(&code) {
        let (Some(all), Some(attributes)) = (found.get(0), found.get(1)) else {
            continue;
        };
        let around = inline
            .iter()
            .filter(|(open, end, _)| *open < all.start() && all.start() < *end);
        let around: Vec<&str> = around.map(|(_, _, name)| *name).collect();
        let base = if is_root {
            folder
        } else {
            file.strip_suffix(".rs").unwrap_or(file)
        };
        let below = joined(base, &around.join("/"));
        if let Some(given) = GIVEN_PATH.captures(&text[attributes.range()]) {
            let from = if around.is_empty() { folder } else { &below };
            modules.push(Module {
                file: joined(from, &given[1]),
                is_root: true,
            });
            continue;
        }
        let name = &found[2];
        modules.push(Module {
            file: format!("{below}/{name}.rs"),
            is_root: false,
        });
        modules.push(Module {
            file: format!("{below}/{name}/mod.rs"),
            is_root: true,
        });
    }
    modules
}

fn is_test(file: &str) -> bool {
    file.contains("/tests/") && !file.contains("/src/")
}

/// The test files of a crate that Cargo makes a program of.
fn programs_of(one: &RustCrate) -> Vec<&str> {
    let paths = PROGRAM_PATH.captures_iter(&one.manifest);
    let paths: Vec<String> = paths.map(|path| path[1].to_owned()).collect();
    let names_all = NAMES_ALL_PROGRAMS.is_match(&one.manifest);
    let is_program = |file: &&str| {
        let Some(at) = file.find("/tests/").filter(|_| is_test(file)) else {
            return false;
        };
        if names_all {
            return paths.iter().any(|path| *path == file[at + 1..]);
        }
        let inside = &file[at + "/tests/".len()..];
        let name = inside.strip_suffix("/main.rs");
        let name = name.or_else(|| inside.strip_suffix(".rs"));
        name.is_some_and(|name| !name.is_empty() && !name.contains('/'))
    };
    let files = one.files.iter().map(|file| file.path.as_str());
    files.filter(is_program).collect()
}

struct Visit<'code> {
    texts: HashMap<&'code str, &'code str>,
    reached: HashSet<&'code str>,
}

impl Visit<'_> {
    fn visit(&mut self, file: &str, is_root: bool) {
        let Some((file, text)) = self.texts.get_key_value(file) else {
            return;
        };
        let (file, text) = (*file, *text);
        if self.reached.insert(file) {
            for module in modules_of(file, text, is_root) {
                self.visit(&module.file, module.is_root);
            }
        }
    }
}

/// The files below `tests/` that no test program has, and the crates with more programs than they need.
pub fn lost_tests(crates: &[RustCrate]) -> Vec<String> {
    let files = crates.iter().flat_map(|one| &one.files);
    let texts = files.map(|file| (file.path.as_str(), file.text.as_str()));
    let mut visit = Visit {
        texts: texts.collect(),
        reached: HashSet::new(),
    };
    for file in crates.iter().flat_map(programs_of) {
        visit.visit(file, true);
    }
    // The code itself and an example can name a file below `tests/` too.
    for file in crates.iter().flat_map(|one| &one.files) {
        if !is_test(&file.path) && file.text.contains("#[path") {
            for module in modules_of(&file.path, &file.text, IS_ROOT.is_match(&file.path)) {
                if is_test(&module.file) {
                    visit.visit(&module.file, module.is_root);
                }
            }
        }
    }
    let mut lost = Vec::new();
    for one in crates {
        let files = one.files.iter().map(|file| file.path.as_str());
        for file in files.filter(|file| is_test(file) && !visit.reached.contains(file)) {
            lost.push(format!(
                "{file}: no test program has it, so its tests never run. Give it a `mod` line in tests/main.rs"
            ));
        }
        // One is for all tests, and one more for a test that changes something of the whole process.
        let programs = programs_of(one).len();
        if programs > 2 && !PROGRAM_PATH.is_match(&one.manifest) {
            lost.push(format!(
                "{}: {programs} test programs, each linked by itself. Make one of them: `autotests = false` and tests/main.rs, as in crates/main/config",
                one.name
            ));
        }
    }
    lost
}
