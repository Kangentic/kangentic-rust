//! Builds a dump anew from the parts that say nothing about the user.
//!
//! The stacks of a program hold what it worked with: titles, paths, what an agent wrote. Linux adds the command line and every
//! variable of the environment. So nothing is taken out of a dump. A new one is written, with this and no more:
//!
//! - the system's kind and version, and the processor,
//! - the name of each loaded file without its folder, where it is loaded, and the number that ties it to its file with names,
//! - of each thread its registers and its stack, in which every word that is no address in a loaded file or in a stack became
//!   [`SCRUBBED`]. A small number stays. That is what the server needs to walk the stack, and no text comes through it,
//! - what kind of crash it was, and in which version, noted where Chromium's crash handler notes it.
//!
//! The format: <https://learn.microsoft.com/windows/win32/api/minidumpapiset/>

use thiserror::Error;

/// What stands in place of a word that could be the user's.
pub const SCRUBBED: u64 = 0x0def_aced_0def_aced;
/// Up to here a number says nothing: two letters are more than that.
const SMALL: u64 = 4096;

/// Stands for the folder the app is installed in. What is loaded from there is the app's own.
pub const OWN_FOLDER: &str = "app/program/";
/// Stands for a file with no number, which can be one of the user's.
const UNNAMED: &str = "unnamed";

const SIGNATURE: &[u8; 4] = b"MDMP";
const VERSION: u32 = 0xA793;
const HEADER: usize = 32;
const DIRECTORY_ENTRY: usize = 12;

const THREAD_LIST: u32 = 3;
const MODULE_LIST: u32 = 4;
const MEMORY_LIST: u32 = 5;
const EXCEPTION: u32 = 6;
const SYSTEM_INFO: u32 = 7;
/// Where the crash handler of Chromium keeps its notes, and this app the version that crashed.
const CRASHPAD_INFO: u32 = 0x4350_0001;
const CRASHPAD_INFO_SIZE: usize = 52;
const CRASHPAD_NOTES_AT: usize = 36;
const VERSION_NOTE: &str = "_version";

const THREAD: usize = 48;
const MODULE: usize = 108;
const EXCEPTION_SIZE: usize = 168;
const SYSTEM_INFO_SIZE: usize = 56;

const AMD64: u16 = 9;
const ARM64: u16 = 12;
/// How Breakpad's tools write it on Linux and macOS.
const ARM64_OLD: u16 = 0x8003;

const MOST_STREAMS: u32 = 512;
const MOST_THREADS: u32 = 4096;
const MOST_MODULES: u32 = 4096;
const LONGEST_NAME: usize = 1024 * 100;

/// Why no clean dump could be made. The crash is reported without one then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DumpError {
    #[error("it is no dump")]
    NoDump,
    #[error("{0} runs past its end")]
    PastTheEnd(&'static str),
    #[error("it has too many of {0}")]
    TooMany(&'static str),
    #[error("it has no {0}")]
    Missing(&'static str),
    #[error("it is of a processor this app does not run on")]
    Processor,
}

type Result<T> = std::result::Result<T, DumpError>;

#[derive(Debug, Clone, Copy, Default)]
struct Part {
    size: usize,
    at: usize,
}

#[derive(Clone, Copy)]
struct Raw<'a>(&'a [u8]);

impl<'a> Raw<'a> {
    fn bytes(self, part: Part, what: &'static str) -> Result<&'a [u8]> {
        let end = part.at.checked_add(part.size);
        end.and_then(|end| self.0.get(part.at..end))
            .ok_or(DumpError::PastTheEnd(what))
    }

    fn u32(self, at: usize, what: &'static str) -> Result<u32> {
        let bytes = self.bytes(Part { size: 4, at }, what)?.first_chunk();
        bytes
            .map(|bytes| u32::from_le_bytes(*bytes))
            .ok_or(DumpError::PastTheEnd(what))
    }

    fn u64(self, at: usize, what: &'static str) -> Result<u64> {
        Ok(u64::from(self.u32(at, what)?) | u64::from(self.u32(at + 4, what)?) << 32)
    }

    fn size(self, at: usize, what: &'static str) -> Result<usize> {
        usize::try_from(self.u32(at, what)?).map_err(|_| DumpError::PastTheEnd(what))
    }

    fn part(self, at: usize, what: &'static str) -> Result<Part> {
        Ok(Part {
            size: self.size(at, what)?,
            at: self.size(at + 4, what)?,
        })
    }

    /// Where each record of a list starts. Four bytes can stand between the count and the first one.
    fn records(self, list: Part, each: usize, most: u32, what: &'static str) -> Result<Vec<usize>> {
        self.bytes(list, what)?;
        let count = self.u32(list.at, what)?;
        if count > most {
            return Err(DumpError::TooMany(what));
        }
        let count = usize::try_from(count).map_err(|_| DumpError::TooMany(what))?;
        let records = count * each;
        let first = match list.size.checked_sub(records) {
            Some(4) => list.at + 4,
            Some(8) => list.at + 8,
            _ => return Err(DumpError::PastTheEnd(what)),
        };
        Ok((0..count).map(|index| first + index * each).collect())
    }
}

/// The addresses that may stay: those in a loaded file or in the stack of a thread.
struct Addresses(Vec<(u64, u64)>);

impl Addresses {
    fn new(mut ranges: Vec<(u64, u64)>) -> Self {
        ranges.retain(|(start, end)| end > start);
        ranges.sort_unstable();
        Self(ranges)
    }

    fn keep(&self, word: u64) -> u64 {
        if word < SMALL {
            return word;
        }
        let after = self.0.partition_point(|(start, _)| *start <= word);
        // The files do not overlap, and a stack lies in none.
        let is_inside = after
            .checked_sub(1)
            .and_then(|at| self.0.get(at))
            .is_some_and(|(_, end)| word < *end);
        if is_inside { word } else { SCRUBBED }
    }

    /// Each word of the memory that starts at `start`. Bytes before the first whole word and after the last go.
    fn clean(&self, start: u64, memory: &[u8]) -> Vec<u8> {
        let before = usize::try_from(start.wrapping_neg() % 8)
            .unwrap_or(0)
            .min(memory.len());
        let mut clean = vec![0; before];
        let (words, rest) = memory[before..].as_chunks::<8>();
        for word in words {
            clean.extend(self.keep(u64::from_le_bytes(*word)).to_le_bytes());
        }
        clean.resize(clean.len() + rest.len(), 0);
        clean
    }

    /// The registers of a thread. All stand on whole words, those with flags left out.
    fn clean_registers(&self, registers: &[u8], processor: u16) -> Vec<u8> {
        let mut clean = self.clean(0, registers);
        let flags = if processor == AMD64 { 0x30..0x48 } else { 0..8 };
        if let Some((to, from)) = clean.get_mut(flags.clone()).zip(registers.get(flags)) {
            to.copy_from_slice(from);
        }
        clean
    }
}

/// The new dump. Each part starts at a multiple of 16.
struct Written {
    bytes: Vec<u8>,
    streams: Vec<(u32, Part)>,
}

/// How many streams the new dump has at most.
const STREAMS: usize = 6;

impl Written {
    fn new() -> Self {
        Self {
            bytes: vec![0; HEADER + STREAMS * DIRECTORY_ENTRY],
            streams: Vec::new(),
        }
    }

    fn add(&mut self, part: &[u8]) -> Part {
        self.bytes.resize(self.bytes.len().next_multiple_of(16), 0);
        let at = self.bytes.len();
        self.bytes.extend(part);
        Part {
            size: part.len(),
            at,
        }
    }

    fn stream(&mut self, kind: u32, bytes: &[u8]) {
        let part = self.add(bytes);
        self.streams.push((kind, part));
    }

    /// A text of Windows: its length in bytes, and then its letters with a zero at the end.
    fn text(&mut self, text: &str) -> Result<u32> {
        let letters: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut bytes = number(letters.len())?.to_le_bytes().to_vec();
        bytes.extend(letters);
        bytes.extend([0, 0]);
        number(self.add(&bytes).at)
    }

    fn note(&mut self, text: &str) -> Result<u32> {
        let mut bytes = number(text.len())?.to_le_bytes().to_vec();
        bytes.extend(text.as_bytes());
        bytes.push(0);
        number(self.add(&bytes).at)
    }

    fn finish(mut self, time: u32) -> Result<Vec<u8>> {
        let mut head = SIGNATURE.to_vec();
        head.extend(VERSION.to_le_bytes());
        head.extend(number(self.streams.len())?.to_le_bytes());
        head.extend(number(HEADER)?.to_le_bytes());
        head.extend([0; 4]);
        head.extend(time.to_le_bytes());
        head.extend([0; 8]);
        for (kind, part) in &self.streams {
            head.extend(kind.to_le_bytes());
            head.extend(placed(*part)?);
        }
        for (to, from) in self.bytes.iter_mut().zip(head) {
            *to = from;
        }
        Ok(self.bytes)
    }
}

fn number(size: usize) -> Result<u32> {
    u32::try_from(size).map_err(|_| DumpError::TooMany("bytes"))
}

fn placed(part: Part) -> Result<[u8; 8]> {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&number(part.size)?.to_le_bytes());
    bytes[4..].copy_from_slice(&number(part.at)?.to_le_bytes());
    Ok(bytes)
}

fn put(record: &mut [u8], at: usize, bytes: &[u8]) {
    if let Some(place) = record.get_mut(at..at + bytes.len()) {
        place.copy_from_slice(bytes);
    }
}

/// A clean copy of `raw`. `version` is the app's that crashed.
///
/// # Errors
/// When `raw` is cut short, is no dump, or misses a part that a dump cannot do without.
pub fn without_user_data(raw: &[u8], version: &str) -> Result<Vec<u8>> {
    if !raw.starts_with(SIGNATURE) {
        return Err(DumpError::NoDump);
    }
    let raw = Raw(raw);
    let count = raw.u32(8, "the directory")?;
    if count > MOST_STREAMS {
        return Err(DumpError::TooMany("streams"));
    }
    let directory = raw.size(12, "the directory")?;
    let find = |kind: u32| -> Result<Option<Part>> {
        for index in 0..count as usize {
            let entry = directory + index * DIRECTORY_ENTRY;
            if raw.u32(entry, "the directory")? == kind {
                return raw.part(entry + 4, "the directory").map(Some);
            }
        }
        Ok(None)
    };
    let system = find(SYSTEM_INFO)?.ok_or(DumpError::Missing("system"))?;
    let modules = find(MODULE_LIST)?.ok_or(DumpError::Missing("modules"))?;
    let threads = find(THREAD_LIST)?.ok_or(DumpError::Missing("threads"))?;
    let modules = raw.records(modules, MODULE, MOST_MODULES, "the modules")?;
    let threads = raw.records(threads, THREAD, MOST_THREADS, "the threads")?;

    let mut ranges = Vec::new();
    for module in &modules {
        let base = raw.u64(*module, "a module")?;
        ranges.push((
            base,
            base.saturating_add(raw.u32(module + 8, "a module")?.into()),
        ));
    }
    for thread in &threads {
        let start = raw.u64(thread + 24, "a thread")?;
        ranges.push((
            start,
            start.saturating_add(raw.u32(thread + 32, "a thread")?.into()),
        ));
    }
    let addresses = Addresses::new(ranges);

    let mut written = Written::new();
    let system = Part {
        size: SYSTEM_INFO_SIZE,
        ..system
    };
    let mut system = raw.bytes(system, "the system")?.to_vec();
    let processor = u16::from_le_bytes([system[0], system[1]]);
    if ![AMD64, ARM64, ARM64_OLD].contains(&processor) {
        return Err(DumpError::Processor);
    }
    // On Linux this text is what `uname` says.
    let nothing = written.text("")?;
    put(&mut system, 24, &nothing.to_le_bytes());
    written.stream(SYSTEM_INFO, &system);

    let list = clean_modules(raw, &modules, &mut written)?;
    written.stream(MODULE_LIST, &list);
    let clean = Clean {
        raw,
        addresses,
        processor,
    };
    let (list, memory) = clean.threads(&threads, &mut written)?;
    written.stream(THREAD_LIST, &list);
    written.stream(MEMORY_LIST, &memory);
    if let Some(exception) = find(EXCEPTION)? {
        let exception = clean.exception(exception, &mut written)?;
        written.stream(EXCEPTION, &exception);
    }
    let notes = version_note(version, &mut written)?;
    written.stream(CRASHPAD_INFO, &notes);
    written.finish(raw.u32(20, "the head")?)
}

/// Each loaded file by its name alone, with its number.
fn clean_modules(raw: Raw<'_>, modules: &[usize], written: &mut Written) -> Result<Vec<u8>> {
    let mut list = number(modules.len())?.to_le_bytes().to_vec();
    let mut own_folder = None;
    for module in modules {
        let mut record = raw
            .bytes(
                Part {
                    size: MODULE,
                    at: *module,
                },
                "a module",
            )?
            .to_vec();
        let name = raw.part(module + 16, "a module")?.at;
        let length = raw.size(name, "the name of a module")?;
        if length > LONGEST_NAME {
            return Err(DumpError::TooMany("letters"));
        }
        let name = raw.bytes(
            Part {
                size: length,
                at: name + 4,
            },
            "the name of a module",
        )?;
        let (letters, _) = name.as_chunks::<2>();
        let letters: Vec<u16> = letters
            .iter()
            .map(|letter| u16::from_le_bytes(*letter))
            .collect();
        let path = String::from_utf16_lossy(&letters);
        let numbers = raw.part(module + 76, "a module")?;
        let numbers = clean_numbers(raw.bytes(numbers, "the number of a module")?);
        let name = without_folder(&path);
        // The first one is the program itself.
        let own_folder =
            own_folder.get_or_insert_with(|| path[..path.len() - name.len()].to_owned());
        let name = if path.starts_with(own_folder.as_str()) {
            format!("{OWN_FOLDER}{name}")
        } else if numbers.is_some() {
            name.to_owned()
        } else {
            UNNAMED.to_owned()
        };
        let name = written.text(&name)?;
        put(&mut record, 20, &name.to_le_bytes());
        let numbers = numbers
            .map(|numbers| written.add(&numbers))
            .unwrap_or_default();
        put(&mut record, 76, &placed(numbers)?);
        // What else a file says about itself, and two empty fields.
        put(&mut record, 84, &[0; 24]);
        list.extend(record);
    }
    Ok(list)
}

/// The number that ties a program to its file with names. On Windows the path of that file stands behind it.
fn clean_numbers(numbers: &[u8]) -> Option<Vec<u8>> {
    const HEAD: usize = 24;
    if numbers.starts_with(b"RSDS") {
        let path = numbers.get(HEAD..)?;
        let path = path.split(|byte| *byte == 0).next().unwrap_or_default();
        let path = String::from_utf8_lossy(path);
        let mut clean = numbers.get(..HEAD)?.to_vec();
        clean.extend(without_folder(&path).as_bytes());
        clean.push(0);
        return Some(clean);
    }
    // The build id of Linux, 20 bytes long as a rule.
    let is_build_id = numbers.starts_with(b"LEpB") && numbers.len() <= 4 + 64;
    is_build_id.then(|| numbers.to_vec())
}

fn without_folder(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

struct Clean<'a> {
    raw: Raw<'a>,
    addresses: Addresses,
    processor: u16,
}

impl Clean<'_> {
    /// The threads, and the list of their stacks, which some readers go by.
    fn threads(&self, threads: &[usize], written: &mut Written) -> Result<(Vec<u8>, Vec<u8>)> {
        const WHAT: &str = "a thread";
        let mut list = number(threads.len())?.to_le_bytes().to_vec();
        let mut memory = list.clone();
        for thread in threads {
            let mut record = vec![0; THREAD];
            put(
                &mut record,
                0,
                self.raw.bytes(
                    Part {
                        size: 4,
                        at: *thread,
                    },
                    WHAT,
                )?,
            );
            let start = self.raw.bytes(
                Part {
                    size: 8,
                    at: thread + 24,
                },
                WHAT,
            )?;
            put(&mut record, 24, start);
            let stack = self
                .raw
                .bytes(self.raw.part(thread + 32, WHAT)?, "a stack")?;
            let stack = self
                .addresses
                .clean(self.raw.u64(thread + 24, WHAT)?, stack);
            let stack = written.add(&stack);
            put(&mut record, 32, &placed(stack)?);
            let registers = self.registers(self.raw.part(thread + 40, WHAT)?, written)?;
            put(&mut record, 40, &placed(registers)?);
            memory.extend(&record[24..40]);
            list.extend(record);
        }
        Ok((list, memory))
    }

    fn registers(&self, registers: Part, written: &mut Written) -> Result<Part> {
        let registers = self.raw.bytes(registers, "the registers")?;
        Ok(written.add(&self.addresses.clean_registers(registers, self.processor)))
    }

    /// The thread, the code, its flags and its address. The rest are up to 15 numbers whose meaning depends on the code, such as the
    /// address that could not be read.
    fn exception(&self, exception: Part, written: &mut Written) -> Result<Vec<u8>> {
        const WHAT: &str = "the exception";
        let exception = Part {
            size: EXCEPTION_SIZE,
            ..exception
        };
        let mut record = self.raw.bytes(exception, WHAT)?.to_vec();
        for at in [16, 24].into_iter().chain((40..160).step_by(8)) {
            let word = self.addresses.keep(self.raw.u64(exception.at + at, WHAT)?);
            put(&mut record, at, &word.to_le_bytes());
        }
        let registers = self.registers(self.raw.part(exception.at + 160, WHAT)?, written)?;
        put(&mut record, 160, &placed(registers)?);
        Ok(record)
    }
}

fn version_note(version: &str, written: &mut Written) -> Result<Vec<u8>> {
    let (name, value) = (written.note(VERSION_NOTE)?, written.note(version)?);
    let notes = [1, name, value].map(u32::to_le_bytes).concat();
    let notes = written.add(&notes);
    let mut info = vec![0; CRASHPAD_INFO_SIZE];
    put(&mut info, 0, &1_u32.to_le_bytes());
    put(&mut info, CRASHPAD_NOTES_AT, &placed(notes)?);
    Ok(info)
}

#[cfg(test)]
#[path = "dump_tests.rs"]
mod tests;
