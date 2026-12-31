//! Checks that the pages of `docs/` speak of the Rust app: what a page names has to be there. A branch that renames a
//! file or a setting has to mend the page that names it, so every check of a branch runs this.
//!
//! A page may name files and names of the Electron app where it speaks of 0.74.0, in a paragraph with that number in it.
//! What is nowhere is refused there too. Links between pages, headings and `sources:` are checked by
//! `tests/unit/okf-docs-conformance.test.ts`.

use std::path::Path;

use indexmap::IndexMap;

use crate::checkout;
use crate::error::ToolError;
use facts::Facts;
use lists::{LEFT_ALONE, LEFT_SECTIONS};
use page::Page;
use rules::RULES;

pub mod facts;
mod lists;
pub mod page;
pub mod rules;

/// The pages somebody keeps true, without the sections that are not about the Rust app.
fn pages(root: &Path, facts: &Facts) -> Result<Vec<Page>, ToolError> {
    let is_kept = |file: &&str| {
        let is_page = file.starts_with("docs/") && file.ends_with(".md");
        is_page && !LEFT_ALONE.iter().any(|(left, _)| file.starts_with(left))
    };
    let mut files: Vec<&str> = facts
        .files
        .iter()
        .map(String::as_str)
        .filter(is_kept)
        .collect();
    files.sort_unstable();
    let texts = facts::read_all(root, &files)?;
    let left_in = |page: &str| -> Vec<&str> {
        let of_page = LEFT_SECTIONS.iter().filter(|(file, ..)| *file == page);
        of_page.map(|(_, heading, _)| *heading).collect()
    };
    let pages: Vec<Page> = texts
        .iter()
        .map(|file| Page::read(&file.path, &file.text, &left_in(&file.path)))
        .collect();
    are_sections_there(&pages)?;
    Ok(pages)
}

/// A section that is left out has to be there. Under another name it would be checked, and the list would say nothing.
pub fn are_sections_there(pages: &[Page]) -> Result<(), ToolError> {
    for (file, heading, _) in LEFT_SECTIONS {
        let page = pages.iter().find(|page| page.path == *file);
        if !page.is_some_and(|page| page.headings.iter().any(|one| one.text == *heading)) {
            return Err(ToolError::Refused(format!(
                "{file} has no heading \"{heading}\". Mend LEFT_SECTIONS in docs/lists.rs"
            )));
        }
    }
    Ok(())
}

/// Says what is wrong on all pages, or only on those that are named, and gives what the program ends with. With
/// `--count` it says only how many findings each page has.
pub fn run(words: &[String]) -> Result<u8, ToolError> {
    let is_count = words.iter().any(|word| word == "--count");
    let only: Vec<String> = words
        .iter()
        .filter(|word| !word.starts_with("--"))
        .map(|word| word.replace('\\', "/"))
        .map(|word| {
            let word = word.strip_prefix("./").unwrap_or(&word);
            word.trim_end_matches('/').to_owned()
        })
        .collect();
    let root = checkout::root()?;
    // Nothing is found on a page that is not there, and that would look as if all was well.
    let is_there = |place: &str| Path::new(place).is_relative() && root.join(place).exists();
    if let Some(gone) = only.iter().find(|place| !is_there(place)) {
        return Err(ToolError::Refused(format!(
            "{gone} is not there. Name a page or a folder from the root of the repo"
        )));
    }
    let (facts, rust) = Facts::read(&root)?;
    let empty = facts.empty_lists();
    if !empty.is_empty() {
        return Err(ToolError::Refused(format!(
            "nothing was read for: {}. The code has another form now. Mend docs/facts.rs in crates/port-tools/repo-tools/src",
            empty.join(", ")
        )));
    }
    let pages = pages(&root, &facts)?;
    let mut found: Vec<(&str, String)> = Vec::new();
    for (rule, check) in RULES {
        found.extend(check(&pages, &facts).into_iter().map(|text| (*rule, text)));
    }
    found.extend(
        rules::code(&rust, &facts)
            .into_iter()
            .map(|text| ("code", text)),
    );
    let news = facts::read_all(&root, &[rules::NEWS])?;
    found.extend(
        news.iter()
            .flat_map(|file| rules::news(&file.text, &facts))
            .map(|text| ("news", text)),
    );
    let is_asked = |text: &str| {
        let is_in = |place: &String| {
            let rest = text.strip_prefix(place.as_str());
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', ':']))
        };
        only.is_empty() || only.iter().any(is_in)
    };
    found.retain(|(_, text)| is_asked(text));

    let mut of_page: IndexMap<&str, usize> = IndexMap::new();
    let mut of_rule: IndexMap<&str, usize> = IndexMap::new();
    for (rule, text) in &found {
        *of_page
            .entry(text.split(':').next().unwrap_or_default())
            .or_insert(0) += 1;
        *of_rule.entry(rule).or_insert(0) += 1;
        if !is_count {
            println!("{rule}: {text}");
        }
    }
    if is_count {
        of_page.sort_by(|_, one, _, other| other.cmp(one));
        for (page, number) in &of_page {
            println!("{number:>5}  {page}");
        }
    }
    if found.is_empty() {
        println!("{} pages: all they name is there", pages.len());
        return Ok(0);
    }
    let of_rule: Vec<String> = of_rule
        .iter()
        .map(|(rule, number)| format!("{rule} {number}"))
        .collect();
    println!("\n{} findings: {}", found.len(), of_rule.join(", "));
    Ok(1)
}
