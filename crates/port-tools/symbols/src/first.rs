//! The functions that the start of the app runs, and the note in the page that has the browser compile them ahead.
//!
//! Chromium compiles a function of wasm when it is first called, on the thread that draws. A start calls thousands, one after
//! the other. The note names them, and Chromium then compiles them on all its threads while the page still loads. A browser that
//! does not know the note, or is not told to read it, skips it.
//!
//! `scripts/port-first-functions.mjs` makes the list. It holds no number of a function, because the next build gives each
//! another one, but a short hash of its name with its types. A function that is not on it is compiled at its first call.

use std::collections::BTreeSet;

use sha2::{Digest as _, Sha256};
use wasmparser::{Parser, Payload};

use crate::page::Functions;

/// V8 reads it only when it stands before the code.
pub const NOTE: &str = "metadata.code.compilation_priority";

/// Bytes of the hash that stand for a name. Hardly ever do two names of a page share them, and then one function too many is
/// compiled ahead.
const HASH: usize = 5;

/// A list that is found less than this belongs to another page, or the names are written another way.
const LEAST_PERCENT: usize = 50;

fn hash(name: &str) -> String {
    let hash = Sha256::digest(name);
    hash.iter()
        .take(HASH)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The list of these functions, one line each. Those of the browser and those without a name are left out.
pub fn list(functions: &Functions, numbers: &[u32]) -> String {
    let named = numbers
        .iter()
        .filter(|number| functions.has_code(**number))
        .filter_map(|number| functions.at_number(*number));
    let lines: BTreeSet<String> = named.map(hash).collect();
    lines.into_iter().map(|line| line + "\n").collect()
}

/// A page with the note in it.
pub struct Noted {
    pub page: Vec<u8>,
    /// How many functions the note names.
    pub functions: usize,
    /// How many lines the list has, and how many of them the page still has a function for.
    pub lines: usize,
    pub found: usize,
}

impl Noted {
    pub fn is_of_this_page(&self) -> bool {
        self.found > 0 && self.found * 100 >= self.lines * LEAST_PERCENT
    }
}

/// Puts the note into a page. None when it is no page, or has no names to find the functions by.
pub fn note(page: &[u8], list: &str) -> Option<Noted> {
    let functions = Functions::read(page).ok().filter(Functions::has_names)?;
    let wanted: BTreeSet<&str> = list.lines().filter(|line| !line.is_empty()).collect();
    let mut found = BTreeSet::new();
    let mut numbers = Vec::new();
    for (number, name) in functions.named() {
        let hash = hash(name);
        if functions.has_code(number) && wanted.contains(hash.as_str()) {
            numbers.push(number);
            found.insert(hash);
        }
    }
    let (before, after) = page.split_at_checked(before_code(page)?)?;
    Some(Noted {
        page: [before, &section(&numbers), after].concat(),
        functions: numbers.len(),
        lines: wanted.len(),
        found: found.len(),
    })
}

/// Where the section with the code begins, its kind and its length included.
fn before_code(page: &[u8]) -> Option<usize> {
    let mut end = None;
    for payload in Parser::new(0).parse_all(page) {
        let payload = payload.ok()?;
        if let Payload::CodeSectionStart { .. } = payload {
            return end;
        }
        // The header has a range too. The entries of the code come after its start.
        if let Payload::Version { range, .. } = &payload {
            end = Some(range.end);
        } else if let Some((_, range)) = payload.as_section() {
            end = Some(range.end);
        }
    }
    None
}

/// The functions in their order, each with place 0 (all of it), one byte of note, and the priority 0, which is the highest.
fn section(functions: &[u32]) -> Vec<u8> {
    let mut content = vec![NOTE.len() as u8];
    content.extend(NOTE.as_bytes());
    content.extend(number(functions.len() as u32));
    for function in functions {
        content.extend(number(*function));
        content.extend([0, 1, 0]);
    }
    let mut section = vec![0];
    section.extend(number(content.len() as u32));
    section.extend(content);
    section
}

/// A number as wasm writes it: seven bits in each byte, and the highest bit when more follow.
fn number(mut value: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value > 0x7f {
        bytes.push((value & 0x7f) as u8 | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
    bytes
}
