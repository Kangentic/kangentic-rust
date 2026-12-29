//! Reads the thread that crashed out of a dump, as `crash-reports/src/dump.rs` writes one.
//!
//! It follows no frames. Every word of a cleaned stack that is an address in a program was put there by a call, so each of
//! them is shown. Some are left from calls that had ended. The server, which walks the stack, leaves those out.

use uuid::Uuid;

const DIRECTORY_ENTRY: usize = 12;
const THREAD_LIST: u32 = 3;
const MODULE_LIST: u32 = 4;
const EXCEPTION: u32 = 6;
const THREAD: usize = 48;
const MODULE: usize = 108;

/// A program or library that was loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub name: String,
    pub base: u64,
    pub size: u64,
    pub number: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    /// Where the program was when it crashed.
    pub at: u64,
    /// The words of the stack of that thread, the innermost first.
    pub stack: Vec<u64>,
    pub loaded: Vec<Loaded>,
}

#[derive(Clone, Copy)]
struct Raw<'a>(&'a [u8]);

impl<'a> Raw<'a> {
    fn bytes(self, at: usize, size: usize) -> Option<&'a [u8]> {
        self.0.get(at..at.checked_add(size)?)
    }

    fn u32(self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(*self.bytes(at, 4)?.first_chunk()?))
    }

    fn u64(self, at: usize) -> Option<u64> {
        Some(u64::from_le_bytes(*self.bytes(at, 8)?.first_chunk()?))
    }

    fn size(self, at: usize) -> Option<usize> {
        usize::try_from(self.u32(at)?).ok()
    }

    /// The place of a part, whose size stands before it.
    fn part(self, at: usize) -> Option<&'a [u8]> {
        self.bytes(self.size(at + 4)?, self.size(at)?)
    }

    fn stream(self, kind: u32) -> Option<usize> {
        let (count, first) = (self.size(8)?, self.size(12)?);
        let mut entries = (0..count).map(|index| first + index * DIRECTORY_ENTRY);
        let entry = entries.find(|entry| self.u32(*entry) == Some(kind))?;
        self.size(entry + 8)
    }

    /// Where each record of a list starts. Ours has no gap behind its count.
    fn records(self, kind: u32, each: usize) -> Option<Vec<usize>> {
        let list = self.stream(kind)?;
        let count = self.size(list)?;
        self.bytes(list + 4, count.checked_mul(each)?)?;
        Some((0..count).map(|index| list + 4 + index * each).collect())
    }
}

/// None when it is not one of ours.
pub fn read(dump: &[u8]) -> Option<Crash> {
    if !dump.starts_with(b"MDMP") {
        return None;
    }
    let raw = Raw(dump);
    let modules = raw.records(MODULE_LIST, MODULE)?;
    let loaded = modules.into_iter().map(|at| module(raw, at));
    let exception = raw.stream(EXCEPTION)?;
    let thread = raw.u32(exception)?;
    let threads = raw.records(THREAD_LIST, THREAD)?;
    let crashed = threads
        .into_iter()
        .find(|at| raw.u32(*at) == Some(thread))?;
    let (words, _) = raw.part(crashed + 32)?.as_chunks::<8>();
    Some(Crash {
        at: raw.u64(exception + 24)?,
        stack: words.iter().map(|word| u64::from_le_bytes(*word)).collect(),
        loaded: loaded.collect::<Option<_>>()?,
    })
}

fn module(raw: Raw<'_>, at: usize) -> Option<Loaded> {
    let name = raw.size(at + 20)?;
    let (letters, _) = raw.bytes(name + 4, raw.size(name)?)?.as_chunks::<2>();
    let letters: Vec<u16> = letters
        .iter()
        .map(|letter| u16::from_le_bytes(*letter))
        .collect();
    Some(Loaded {
        name: String::from_utf16_lossy(&letters),
        base: raw.u64(at)?,
        size: raw.u32(at + 8)?.into(),
        number: raw.part(at + 76).and_then(number),
    })
}

/// `RSDS` on Windows and macOS, and the build id of Linux.
fn number(bytes: &[u8]) -> Option<String> {
    let id = bytes
        .strip_prefix(b"RSDS")
        .or_else(|| bytes.strip_prefix(b"LEpB"))?;
    let mut first = [0; 16];
    for (to, from) in first.iter_mut().zip(id) {
        *to = *from;
    }
    Some(Uuid::from_bytes_le(first).to_string())
}
