//! The number that a program and its file with names share, spelled as a report spells it (`crash-reports/src/modules.rs`).

use std::fs;
use std::io::Cursor;
use std::path::Path;

use object::Object as _;
use pdb_addr2line::pdb::PDB;
use uuid::Uuid;

use crate::error::{SymbolsError, of_file, unreadable};
use crate::linker_map::{self, SYMBOL_FILE_START};
use crate::page;

/// How a PDB begins.
const PDB_START: &[u8] = b"Microsoft C/C++ MSF 7.00";
/// How a page of wasm begins.
pub const PAGE_START: &[u8] = b"\0asm";

/// The number of a program, a PDB, a symbol file, a file of `objcopy` or `dsymutil`, or a page.
pub fn number_of(path: &Path) -> Result<String, SymbolsError> {
    let data = fs::read(path).map_err(of_file(path))?;
    let found = if data.starts_with(PDB_START) {
        of_pdb(&data).map_err(|error| unreadable(path, error))?
    } else if data.starts_with(PAGE_START) {
        page::number(&data)
    } else if data.starts_with(SYMBOL_FILE_START) {
        linker_map::number(&data)
    } else {
        of_program(&data).map_err(|error| unreadable(path, error))?
    };
    found.ok_or_else(|| SymbolsError::NoNumber {
        path: path.to_path_buf(),
    })
}

fn of_pdb(data: &[u8]) -> Result<Option<String>, pdb_addr2line::pdb::Error> {
    let mut pdb = PDB::open(Cursor::new(data))?;
    let guid = pdb.pdb_information()?.guid;
    // The program goes by this age. The other one of the file counts how often the linker wrote it.
    let age = pdb.debug_information()?.age().unwrap_or_default();
    Ok(Some(format!(
        "{}-{age:x}",
        Uuid::from_bytes(*guid.as_bytes())
    )))
}

fn of_program(data: &[u8]) -> object::Result<Option<String>> {
    let file = object::File::parse(data)?;
    if let Some(debug) = file.pdb_info()? {
        let id = Uuid::from_bytes_le(debug.guid());
        return Ok(Some(format!("{id}-{:x}", debug.age())));
    }
    if let Some(id) = file.mach_uuid()? {
        return Ok(Some(Uuid::from_bytes(id).to_string()));
    }
    let id = file.build_id()?.map(|id| {
        let mut first = [0; 16];
        for (to, from) in first.iter_mut().zip(id) {
            *to = *from;
        }
        Uuid::from_bytes_le(first).to_string()
    });
    Ok(id)
}

/// The file name of the PDB, as the linker wrote it into the program.
pub fn pdb_of(program: &Path) -> Result<String, SymbolsError> {
    let data = fs::read(program).map_err(of_file(program))?;
    let file = object::File::parse(&*data).map_err(|error| unreadable(program, error))?;
    let debug = file
        .pdb_info()
        .map_err(|error| unreadable(program, error))?;
    let path = debug.map(|debug| String::from_utf8_lossy(debug.path()).into_owned());
    let name = path
        .as_deref()
        .and_then(|path| path.rsplit(['/', '\\']).next());
    name.map(str::to_owned)
        .ok_or_else(|| SymbolsError::NoNumber {
            path: program.to_path_buf(),
        })
}
