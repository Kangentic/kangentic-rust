//! What the first build of a page is made of: each name with what it was. Each later patch is compared with it.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use crate::PatchError;
use crate::files::Files;
use crate::object::{Object, Symbol};

/// Another layout of the note, or another way to compare, gets another word here.
const KIND: &[u8; 8] = b"page 2\n\0";

pub struct FirstBuild {
    known: HashSet<(u64, u64)>,
}

impl FirstBuild {
    /// Every function and all named data of these files.
    pub fn of(files: &Files) -> Result<Self, PatchError> {
        let known = files.each(|object| {
            let symbols = object.symbols.iter().enumerate();
            let named = symbols.filter(|(_, symbol)| symbol.is_defined && counts(symbol));
            named.map(|(at, _)| pair(&object, at)).collect::<Vec<_>>()
        });
        let known = known.into_iter().collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            known: known.into_iter().flatten().collect(),
        })
    }

    pub fn has(&self, object: &Object, symbol: usize) -> bool {
        self.known.contains(&pair(object, symbol))
    }

    pub fn write(&self, file: &Path) -> io::Result<()> {
        let mut bytes = KIND.to_vec();
        for (name, identity) in &self.known {
            bytes.extend(name.to_le_bytes());
            bytes.extend(identity.to_le_bytes());
        }
        // Whoever reads it finds a whole one.
        let unfinished = file.with_extension("part");
        fs::write(&unfinished, bytes)?;
        fs::rename(unfinished, file)
    }

    pub fn read(file: &Path) -> io::Result<Self> {
        let bytes = fs::read(file)?;
        let pairs = bytes.strip_prefix(KIND).ok_or(io::ErrorKind::InvalidData)?;
        let number = |bytes: &[u8]| {
            bytes
                .iter()
                .rev()
                .fold(0, |whole, byte| whole << 8 | u64::from(*byte))
        };
        let known = pairs
            .chunks_exact(16)
            .map(|pair| (number(&pair[..8]), number(&pair[8..])));
        Ok(Self {
            known: known.collect(),
        })
    }
}

/// Data that no other object can name has no lasting name. It counts as a part of what uses it.
pub fn counts(symbol: &Symbol) -> bool {
    symbol.is_function || !symbol.is_local
}

fn pair(object: &Object, at: usize) -> (u64, u64) {
    let name = object.symbols.get(at).map_or(0, |symbol| symbol.name_hash);
    (name, object.identity(at))
}
