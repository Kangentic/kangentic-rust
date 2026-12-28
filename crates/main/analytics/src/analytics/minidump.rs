//! Reads who a crash dump is about: the program's modules, the version it noted, and when it crashed.

use kangentic_protocol::wire::json_value::decode_text;
use thiserror::Error;

const SIGNATURE: &[u8; 4] = b"MDMP";
const MINIMUM_DUMP_BYTES: usize = 10_000;
const STREAM_COUNT_AT: u64 = 8;
const STREAM_DIRECTORY_AT: u64 = 12;
const TIME_DATE_STAMP_AT: u64 = 20;
const DIRECTORY_ENTRY_SIZE: u64 = 12;
const MODULE_LIST_STREAM: u32 = 4;
const CRASHPAD_INFO_STREAM: u32 = 1_129_316_353;
const MODULE_RECORD_SIZE: u64 = 108;
const MODULE_NAME_AT: u64 = 20;
const SIMPLE_ANNOTATIONS_AT: u64 = 36;
const MINIMUM_CRASHPAD_INFO_BYTES: u64 = 44;
const ANNOTATION_ENTRY_SIZE: u64 = 8;
/// A list may start four bytes late, to line its records up.
const LIST_PADDING: i64 = 4;
const MAX_STREAMS: u32 = 512;
const MAX_MODULES: u32 = 4096;
const MAX_ANNOTATIONS: u32 = 1000;
const MAX_STRING_BYTES: u32 = 1024 * 100;

const CRASHED_VERSION_ANNOTATION: &str = "_version";

/// What a dump says about the program that crashed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinidumpIdentity {
    /// Every program file it had loaded. The first is the program itself.
    pub module_names: Vec<String>,
    /// The notes the program left, in order. A name can come twice, and the last one counts.
    pub annotations: Vec<(String, String)>,
    /// In milliseconds since 1970, to the second.
    pub crashed_at: Option<i64>,
}

impl MinidumpIdentity {
    #[must_use]
    pub fn main_module(&self) -> Option<&str> {
        self.module_names.first().map(String::as_str)
    }

    /// The version of the app that crashed, which may be older than the one that reports it.
    #[must_use]
    pub fn crashed_version(&self) -> Option<&str> {
        let mut noted = self.annotations.iter().rev();
        let (_, version) = noted.find(|(name, _)| name == CRASHED_VERSION_ANNOTATION)?;
        Some(version.as_str()).filter(|version| !version.is_empty())
    }
}

/// Why a dump could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MinidumpError {
    #[error("minidump is only {0} bytes")]
    TooSmall(usize),
    #[error("signature is '{0}', not 'MDMP'")]
    Signature(String),
    #[error("{what} {count} exceeds {limit}")]
    TooMany {
        what: &'static str,
        count: u32,
        limit: u32,
    },
    #[error("{0} runs past the end of the minidump")]
    PastTheEnd(&'static str),
    #[error("{what} has {slack} bytes the {stride}-byte stride does not explain")]
    Stride {
        what: &'static str,
        slack: i64,
        stride: u64,
    },
    #[error("{0} is too small to hold {1}")]
    TooSmallToHold(&'static str, &'static str),
    #[error("module name length is not a whole number of UTF-16 units")]
    HalfAUnit,
    #[error("minidump carries no module list stream")]
    NoModuleList,
}

const fn at_most(what: &'static str, count: u32, limit: u32) -> Result<u32, MinidumpError> {
    if count > limit {
        return Err(MinidumpError::TooMany { what, count, limit });
    }
    Ok(count)
}

#[derive(Clone, Copy)]
struct Location {
    size: u32,
    start: u32,
}

#[derive(Clone, Copy)]
struct Dump<'a>(&'a [u8]);

impl<'a> Dump<'a> {
    fn range(self, start: u64, length: u64, what: &'static str) -> Result<&'a [u8], MinidumpError> {
        let range = usize::try_from(start)
            .ok()
            .zip(usize::try_from(start + length).ok());
        range
            .and_then(|(start, end)| self.0.get(start..end))
            .ok_or(MinidumpError::PastTheEnd(what))
    }

    fn number(self, at: u64, what: &'static str) -> Result<u32, MinidumpError> {
        let bytes = self.range(at, 4, what)?.first_chunk::<4>();
        let bytes = bytes.ok_or(MinidumpError::PastTheEnd(what))?;
        Ok(u32::from_le_bytes(*bytes))
    }

    fn location(self, at: u64, what: &'static str) -> Result<Location, MinidumpError> {
        Ok(Location {
            size: self.number(at, what)?,
            start: self.number(at + 4, what)?,
        })
    }

    /// The records of a list, which is a count and then the records.
    fn records(
        self,
        location: Location,
        count: u32,
        stride: u64,
        what: &'static str,
    ) -> Result<impl Iterator<Item = u64>, MinidumpError> {
        let count = u64::from(count);
        let slack = i64::from(location.size) - 4 - (count * stride).cast_signed();
        if slack != 0 && slack != LIST_PADDING {
            return Err(MinidumpError::Stride {
                what,
                slack,
                stride,
            });
        }
        let first = u64::from(location.start) + 4 + slack.cast_unsigned();
        Ok((0..count).map(move |index| first + index * stride))
    }

    /// The bytes of a text, which its length comes before.
    fn text(
        self,
        start: u32,
        length: [&'static str; 2],
        what: &'static str,
    ) -> Result<&'a [u8], MinidumpError> {
        let start = u64::from(start);
        let [length, length_place] = length;
        let bytes = at_most(length, self.number(start, length_place)?, MAX_STRING_BYTES)?;
        if what == MODULE_NAME && bytes % 2 != 0 {
            return Err(MinidumpError::HalfAUnit);
        }
        self.range(start + 4, u64::from(bytes), what)
    }

    fn module_names(self, location: Location) -> Result<Vec<String>, MinidumpError> {
        const STREAM: &str = "the module list stream";
        self.range(u64::from(location.start), u64::from(location.size), STREAM)?;
        if location.size < 4 {
            return Err(MinidumpError::TooSmallToHold(STREAM, "a count"));
        }
        let count = self.number(u64::from(location.start), STREAM)?;
        let count = at_most("module count", count, MAX_MODULES)?;
        let records = self.records(location, count, MODULE_RECORD_SIZE, "the module list")?;
        records
            .map(|record| {
                let name = self.number(record + MODULE_NAME_AT, STREAM)?;
                let name = self.text(
                    name,
                    ["module name length", "a module name length"],
                    MODULE_NAME,
                )?;
                Ok(decode_utf16(name))
            })
            .collect()
    }

    fn annotations(self, location: Location) -> Result<Vec<(String, String)>, MinidumpError> {
        const STREAM: &str = "the crashpad info stream";
        const DICTIONARY: &str = "the annotation dictionary";
        self.range(u64::from(location.start), u64::from(location.size), STREAM)?;
        if u64::from(location.size) < MINIMUM_CRASHPAD_INFO_BYTES {
            return Err(MinidumpError::TooSmallToHold(
                STREAM,
                "its location descriptors",
            ));
        }
        let dictionary =
            self.location(u64::from(location.start) + SIMPLE_ANNOTATIONS_AT, STREAM)?;
        if dictionary.start == 0 || dictionary.size == 0 {
            return Ok(Vec::new());
        }
        self.range(
            u64::from(dictionary.start),
            u64::from(dictionary.size),
            DICTIONARY,
        )?;
        if dictionary.size < 4 {
            return Err(MinidumpError::TooSmallToHold(DICTIONARY, "a count"));
        }
        let count = self.number(u64::from(dictionary.start), DICTIONARY)?;
        let count = at_most("annotation count", count, MAX_ANNOTATIONS)?;
        let read = |at| {
            let start = self.number(at, DICTIONARY)?;
            let text = self.text(
                start,
                ["annotation length", "an annotation length"],
                "an annotation",
            )?;
            Ok(decode_text(text).into_owned())
        };
        self.records(dictionary, count, ANNOTATION_ENTRY_SIZE, DICTIONARY)?
            .map(|entry| Ok((read(entry)?, read(entry + 4)?)))
            .collect()
    }
}

const MODULE_NAME: &str = "a module name";

/// As `TextDecoder('utf-16le')` reads it, which drops a leading byte order mark.
fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
        .collect();
    String::from_utf16_lossy(units.strip_prefix(&[0xFEFF]).unwrap_or(&units))
}

/// Reads a dump.
///
/// # Errors
/// When it is cut short or is not one. Its owner is then unknown, so the report stays as it is.
pub fn read_minidump_identity(data: &[u8]) -> Result<MinidumpIdentity, MinidumpError> {
    const DIRECTORY: &str = "the stream directory";
    if data.len() < MINIMUM_DUMP_BYTES {
        return Err(MinidumpError::TooSmall(data.len()));
    }
    if !data.starts_with(SIGNATURE) {
        let signature = data.iter().take(4).copied().map(char::from).collect();
        return Err(MinidumpError::Signature(signature));
    }
    let dump = Dump(data);
    let stream_count = at_most(
        "stream count",
        dump.number(STREAM_COUNT_AT, DIRECTORY)?,
        MAX_STREAMS,
    )?;
    let directory = u64::from(dump.number(STREAM_DIRECTORY_AT, DIRECTORY)?);
    let stream_count = u64::from(stream_count);
    dump.range(directory, stream_count * DIRECTORY_ENTRY_SIZE, DIRECTORY)?;
    let crashed_at = i64::from(dump.number(TIME_DATE_STAMP_AT, DIRECTORY)?) * 1000;
    let mut module_names = None;
    let mut annotations = Vec::new();
    for index in 0..stream_count {
        let entry = directory + index * DIRECTORY_ENTRY_SIZE;
        let kind = dump.number(entry, DIRECTORY)?;
        let location = dump.location(entry + 4, DIRECTORY)?;
        if kind == MODULE_LIST_STREAM {
            module_names = Some(dump.module_names(location)?);
        } else if kind == CRASHPAD_INFO_STREAM {
            annotations = dump.annotations(location)?;
        }
    }
    Ok(MinidumpIdentity {
        module_names: module_names.ok_or(MinidumpError::NoModuleList)?,
        annotations,
        crashed_at: Some(crashed_at).filter(|crashed_at| *crashed_at > 0),
    })
}
