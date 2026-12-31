//! The page's part: a page of wasm with the names of its functions, and the same page without them.

use std::collections::BTreeMap;
use std::ops::Range;

use sha2::{Digest as _, Sha256};
use uuid::Uuid;
use wasmparser::{BinaryReader, KnownCustom, Name, NameSectionReader, Parser, Payload};

use crate::first;

/// The section in which the server looks for a page's number.
const NUMBER_SECTION: &str = "build_id";
const CUSTOM: u8 = 0;
/// The first bytes of a page: what it is, and its version.
const HEADER: usize = 8;

/// The number of a page that has one.
pub fn number(page: &[u8]) -> Option<String> {
    let mut found = None;
    for payload in Parser::new(0).parse_all(page) {
        if let Payload::CustomSection(section) = payload.ok()?
            && section.name() == NUMBER_SECTION
        {
            // Its length stands before it.
            let id = section.data().get(1..17)?;
            found = Some(Uuid::from_slice(id).ok()?.to_string());
        }
    }
    found
}

/// The functions of a page, by their number and by their place in the file.
pub struct Functions {
    names: BTreeMap<u32, String>,
    /// The number of the first function that has code here. Those before it come from the browser.
    first: u32,
    code: Vec<Range<usize>>,
}

impl Functions {
    pub fn read(page: &[u8]) -> wasmparser::Result<Self> {
        let mut functions = Self {
            names: BTreeMap::new(),
            first: 0,
            code: Vec::new(),
        };
        for payload in Parser::new(0).parse_all(page) {
            match payload? {
                Payload::ImportSection(imports) => {
                    for import in imports.into_imports() {
                        if matches!(import?.ty, wasmparser::TypeRef::Func(_)) {
                            functions.first += 1;
                        }
                    }
                }
                Payload::CodeSectionEntry(body) => functions.code.push(body.range()),
                Payload::CustomSection(section) => {
                    if let KnownCustom::Name(names) = section.as_known() {
                        functions.read_names(names)?;
                    }
                }
                _ => {}
            }
        }
        Ok(functions)
    }

    fn read_names(&mut self, names: NameSectionReader<'_>) -> wasmparser::Result<()> {
        for part in names {
            if let Name::Function(functions) = part? {
                for function in functions {
                    let function = function?;
                    self.names.insert(function.index, plain(function.name));
                }
            }
        }
        Ok(())
    }

    pub fn has_names(&self) -> bool {
        !self.names.is_empty()
    }

    /// Whether its code is in the page. The browser brings the others.
    pub fn has_code(&self, number: u32) -> bool {
        let at = number
            .checked_sub(self.first)
            .and_then(|at| usize::try_from(at).ok());
        at.is_some_and(|at| at < self.code.len())
    }

    /// Every function that has a name, in the order of their numbers.
    pub fn named(&self) -> impl Iterator<Item = (u32, &str)> {
        self.names
            .iter()
            .map(|(number, name)| (*number, name.as_str()))
    }

    pub fn at_number(&self, number: u32) -> Option<&str> {
        self.names.get(&number).map(String::as_str)
    }

    /// The function that holds this byte of the file, and how far into it that is.
    pub fn at_place(&self, place: u64) -> Option<(&str, u64)> {
        let place = usize::try_from(place).ok()?;
        let at = self
            .code
            .binary_search_by(|body| {
                if body.end <= place {
                    std::cmp::Ordering::Less
                } else if body.start > place {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .ok()?;
        let number = self.first + u32::try_from(at).ok()?;
        let start = self.code.get(at)?.start;
        Some((self.at_number(number)?, (place - start) as u64))
    }
}

/// A name as it is written in the code.
pub fn plain(name: &str) -> String {
    format!("{:#}", rustc_demangle::demangle(name))
}

/// Writes over this folder wherever the page names it, with as many letters. Dioxus puts the whole path of each picture into
/// the page, for its own bundler. The page only tells its pictures apart by it, and shows them by another name.
pub fn blank_folder(page: &mut [u8], folder: &str) {
    if folder.is_empty() {
        return;
    }
    // Windows does not tell large letters from small ones.
    let is_windows = folder.as_bytes().get(1) == Some(&b':');
    let is_same = |part: &[u8], spelling: &str| {
        part == spelling.as_bytes() || is_windows && part.eq_ignore_ascii_case(spelling.as_bytes())
    };
    for spelling in [
        folder.to_owned(),
        folder.replace('\\', "/"),
        folder.replace('\\', r"\\"),
    ] {
        let mut from = 0;
        while let Some(rest) = page.get_mut(from..) {
            let mut places = rest.windows(spelling.len());
            let Some(at) = places.position(|part| is_same(part, &spelling)) else {
                break;
            };
            rest.iter_mut()
                .skip(at)
                .take(spelling.len())
                .for_each(|letter| *letter = b'_');
            from += at + spelling.len();
        }
    }
}

/// A page in two copies with one number and the same code.
pub struct Divided {
    pub number: String,
    pub shipped: Vec<u8>,
    pub with_names: Vec<u8>,
}

/// Takes all out of a page that only tools read, and gives both copies a number that comes from their code. The note of
/// [`first`] stays. None when it is no page, or has no names to keep.
pub fn divide(page: &[u8]) -> Option<Divided> {
    if !Functions::read(page).ok()?.has_names() {
        return None;
    }
    let mut shipped = page.get(..HEADER)?.to_vec();
    let mut for_tools = Vec::new();
    for section in sections(page)? {
        if section.kind == CUSTOM && !section.is_named(first::NOTE) {
            for_tools.extend(section.whole);
        } else {
            shipped.extend(section.whole);
        }
    }
    // They come last, so that a function has one place in both. A report has the place in the copy that people get.
    let mut with_names = [&shipped[..], &for_tools].concat();
    let hash = Sha256::digest(&shipped);
    let id = Uuid::from_slice(hash.get(..16)?).ok()?;
    for copy in [&mut shipped, &mut with_names] {
        copy.extend(number_section(id));
    }
    Some(Divided {
        number: id.to_string(),
        shipped,
        with_names,
    })
}

/// The kind, the length, the name with its length, and the number with its length. Each length is below 128, and so one byte.
fn number_section(id: Uuid) -> Vec<u8> {
    let mut content = vec![NUMBER_SECTION.len() as u8];
    content.extend(NUMBER_SECTION.as_bytes());
    content.push(16);
    content.extend(id.as_bytes());
    let mut section = vec![CUSTOM, content.len() as u8];
    section.extend(content);
    section
}

struct Section<'a> {
    kind: u8,
    whole: &'a [u8],
    /// What stands behind its kind and its length.
    content: &'a [u8],
}

impl Section<'_> {
    fn is_named(&self, name: &str) -> bool {
        BinaryReader::new(self.content, 0)
            .read_string()
            .is_ok_and(|own| own == name)
    }
}

fn sections(page: &[u8]) -> Option<Vec<Section<'_>>> {
    let body = page.get(HEADER..)?;
    let mut reader = BinaryReader::new(body, 0);
    let mut found = Vec::new();
    while !reader.eof() {
        let start = reader.current_position();
        let kind = reader.read_u8().ok()?;
        let length = reader.read_var_u32().ok()?;
        let content = reader.read_bytes(length as usize).ok()?;
        let whole = body.get(start..reader.current_position())?;
        found.push(Section {
            kind,
            whole,
            content,
        });
    }
    Some(found)
}
