//! Puts names to the places of one program, with its file with names.

use std::borrow::Cow;
use std::fs;
use std::io::Cursor;
use std::path::Path;

use addr2line::Context;
use gimli::{Dwarf, EndianSlice, RunTimeEndian};
use object::{Object as _, ObjectSection as _, ObjectSegment as _, SymbolMap, SymbolMapName};
use pdb_addr2line::ContextPdbData;
use pdb_addr2line::pdb::PDB;

use crate::error::{SymbolsError, of_file, unreadable};
use crate::linker_map::{SYMBOL_FILE_START, functions_at};
use crate::page::plain;

/// One function at a place. A place has several where the compiler put one into another, the innermost first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub function: String,
    /// `crates/main/core/src/lib.rs:120`
    pub line: Option<String>,
}

/// What stands at each of these places, counted from where the program starts in memory.
pub fn names_at(names: &Path, places: &[u64]) -> Result<Vec<Vec<Named>>, SymbolsError> {
    let data = fs::read(names).map_err(of_file(names))?;
    if data.starts_with(SYMBOL_FILE_START) {
        let file = std::str::from_utf8(&data).map_err(|error| unreadable(names, error))?;
        let named = functions_at(file, places).into_iter().map(|function| {
            let function = function.map(|name| Named {
                function: plain(&name),
                line: None,
            });
            function.into_iter().collect()
        });
        return Ok(named.collect());
    }
    if names.extension().is_some_and(|end| end == "pdb") {
        in_pdb(&data, places).map_err(|error| unreadable(names, error))
    } else {
        in_dwarf(&data, places).map_err(|error| unreadable(names, error))
    }
}

/// Whether the file can name the functions of a stack. A PDB without lines names only what comes from libraries in C.
pub fn names_functions(names: &Path) -> Result<bool, SymbolsError> {
    let data = fs::read(names).map_err(of_file(names))?;
    if data.starts_with(SYMBOL_FILE_START) {
        return Ok(data.windows(8).any(|part| part == b"\nPUBLIC "));
    }
    if names.extension().is_some_and(|end| end == "pdb") {
        return pdb_has_lines(&data).map_err(|error| unreadable(names, error));
    }
    let file = object::File::parse(&*data).map_err(|error| unreadable(names, error))?;
    let lines = file.section_by_name(".debug_line");
    let has_lines = lines.is_some_and(|lines| lines.size() > 0);
    Ok(has_lines || !file.symbol_map().symbols().is_empty())
}

fn pdb_has_lines(data: &[u8]) -> Result<bool, pdb_addr2line::Error> {
    let data = ContextPdbData::try_from_pdb(PDB::open(Cursor::new(data))?)?;
    let context = data.make_context()?;
    // One of the first functions of a program of ours is from its own code or the standard library, and has them.
    for function in context.functions().take(500) {
        let found = context.find_frames(function.start_rva)?;
        if found.is_some_and(|found| found.frames.iter().any(|frame| frame.line.is_some())) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn in_pdb(data: &[u8], places: &[u64]) -> Result<Vec<Vec<Named>>, pdb_addr2line::Error> {
    let data = ContextPdbData::try_from_pdb(PDB::open(Cursor::new(data))?)?;
    let context = data.make_context()?;
    let mut all = Vec::with_capacity(places.len());
    for place in places {
        let found = match u32::try_from(*place) {
            Ok(place) => context.find_frames(place)?,
            Err(_) => None,
        };
        let frames = found.map(|found| found.frames).unwrap_or_default();
        let named = frames.into_iter().map(|frame| Named {
            function: frame.function.map_or_else(unknown, |name| plain(&name)),
            line: frame.file.map(|file| line_of(&file, frame.line)),
        });
        all.push(named.collect());
    }
    Ok(all)
}

type Failure = Box<dyn std::error::Error>;

fn in_dwarf(data: &[u8], places: &[u64]) -> Result<Vec<Vec<Named>>, Failure> {
    let file = object::File::parse(data)?;
    let endian = if file.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let sections = gimli::DwarfSections::load(|id| -> Result<_, object::Error> {
        let section = file.section_by_name(id.name());
        section.map_or(Ok(Cow::Borrowed(&[][..])), |section| {
            section.uncompressed_data()
        })
    })?;
    let dwarf: Dwarf<_> = sections.borrow(|section| EndianSlice::new(section, endian));
    let context = Context::from_dwarf(dwarf)?;
    let base = start_of(&file);
    // A function in which no other was put is only here: `line-tables-only` leaves it out of the rest.
    let symbols = file.symbol_map();
    let mut all = Vec::with_capacity(places.len());
    for place in places {
        let address = base.saturating_add(*place);
        let mut found = context.find_frames(address).skip_all_loads()?;
        let mut named = Vec::new();
        while let Some(frame) = found.next()? {
            let function = match &frame.function {
                Some(function) => plain(&function.raw_name()?),
                None => symbol_at(&symbols, address).unwrap_or_else(unknown),
            };
            let line = frame.location.and_then(|place| {
                let file = place.file?;
                Some(line_of(file, place.line))
            });
            named.push(Named { function, line });
        }
        if named.is_empty() {
            let alone = symbol_at(&symbols, address);
            named.extend(alone.map(|function| Named {
                function,
                line: None,
            }));
        }
        all.push(named);
    }
    Ok(all)
}

fn symbol_at(symbols: &SymbolMap<SymbolMapName<'_>>, address: u64) -> Option<String> {
    Some(plain(symbols.before(address)?.name()))
}

/// The address that the program's own numbers begin at. Only macOS and Windows have one that is not zero.
fn start_of(file: &object::File<'_>) -> u64 {
    let text = file
        .segments()
        .find(|part| part.name().is_ok_and(|name| name == Some("__TEXT")));
    text.map_or_else(|| file.relative_address_base(), |text| text.address())
}

fn unknown() -> String {
    "a function without a name".to_owned()
}

fn line_of(file: &str, line: Option<u32>) -> String {
    let file = file.replace('\\', "/");
    line.map_or_else(|| file.clone(), |line| format!("{file}:{line}"))
}
