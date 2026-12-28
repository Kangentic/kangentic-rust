//! Reads what a process was started with out of its memory.
//!
//! Windows keeps it in a block the process can write to, so every size in it is checked before it is used.
//! A 32-bit program has a second block with 32-bit addresses, and that is the one it keeps up to date.

use kangentic_shared_domain::js::length;

use super::{OpenProcess, WindowsApi};
use crate::process_tag::readers::{bytes_at, u32_at, u64_at};
use crate::process_tag::tag::TASK_PROCESS_TAG_ENV;

const BASIC_INFORMATION: i32 = 0;
const BASIC_INFORMATION_BYTES: usize = 48;
const WOW64_INFORMATION: i32 = 26;
const MAX_ENVIRONMENT_BYTES: u64 = 1024 * 1024;
/// The longest path Windows takes.
const MAX_TEXT_BYTES: usize = 32767 * 2;

/// Where a block keeps each part, by the size of the process's addresses.
struct Layout {
    pointer_bytes: usize,
    /// From the process block to its parameters.
    parameters: u64,
    working_directory: u64,
    image_path: u64,
    command_line: u64,
    environment: u64,
    environment_size: u64,
}

const NATIVE: Layout = Layout {
    pointer_bytes: 8,
    parameters: 0x20,
    working_directory: 0x38,
    image_path: 0x60,
    command_line: 0x70,
    environment: 0x80,
    environment_size: 0x3f0,
};
const WOW64: Layout = Layout {
    pointer_bytes: 4,
    parameters: 0x10,
    working_directory: 0x24,
    image_path: 0x38,
    command_line: 0x40,
    environment: 0x48,
    environment_size: 0x290,
};

fn utf16(bytes: &[u8]) -> String {
    let units = bytes
        .chunks_exact(2)
        .map(|unit| u16::from_le_bytes([unit[0], unit[1]]));
    char::decode_utf16(units)
        .map(|character| character.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// The tag's value in an environment block, whose names are the same in any case.
#[must_use]
pub fn find_tag_in_windows_environment(block: &[u8]) -> Option<String> {
    let text = utf16(block);
    let name_length = length(TASK_PROCESS_TAG_ENV);
    let mut entries = text.split("\0\0").next().unwrap_or_default().split('\0');
    entries.find_map(|entry| {
        // A letter such as the dotless i has a capital of its own in ASCII, so the name is not cut by bytes.
        let (name_end, _) = entry.char_indices().nth(name_length)?;
        let (name, value) = entry.split_at(name_end);
        let value = value.strip_prefix('=')?;
        (name.to_uppercase() == TASK_PROCESS_TAG_ENV).then(|| value.to_owned())
    })
}

/// The parameters of a process, at an address in its memory.
struct Parameters<'a, Api: WindowsApi> {
    process: &'a OpenProcess<Api>,
    address: u64,
    layout: &'static Layout,
}

impl<Api: WindowsApi> OpenProcess<Api> {
    fn read(&self, address: u64, size: usize) -> Option<Vec<u8>> {
        if address == 0 || size == 0 {
            return None;
        }
        let mut buffer = vec![0; size];
        self.api
            .read_memory(self.handle, address, &mut buffer)
            .then_some(buffer)
    }

    fn information(&self, class: i32, bytes: usize) -> Option<Vec<u8>> {
        let mut buffer = vec![0; bytes];
        self.api
            .query_information(self.handle, class, &mut buffer)
            .then_some(buffer)
    }

    pub(super) fn parent_pid(&self) -> Option<u64> {
        u64_at(
            &self.information(BASIC_INFORMATION, BASIC_INFORMATION_BYTES)?,
            40,
        )
    }

    fn pointer(&self, address: u64, layout: &Layout) -> Option<u64> {
        pointer_at(&self.read(address, layout.pointer_bytes)?, 0, layout)
    }

    fn parameters(&self, layout: &'static Layout) -> Option<Parameters<'_, Api>> {
        let block = if layout.pointer_bytes == 4 {
            u64_at(&self.information(WOW64_INFORMATION, 8)?, 0)?
        } else {
            u64_at(
                &self.information(BASIC_INFORMATION, BASIC_INFORMATION_BYTES)?,
                8,
            )?
        };
        Some(Parameters {
            process: self,
            address: self.pointer(block.wrapping_add(layout.parameters), layout)?,
            layout,
        })
    }

    /// The parameters the program itself uses, and the other ones when those cannot be reached.
    fn own_parameters(&self) -> Option<Parameters<'_, Api>> {
        let is_wow64 = self.api.is_wow64(self.handle);
        let wow64 = is_wow64.then(|| self.parameters(&WOW64)).flatten();
        wow64.or_else(|| self.parameters(&NATIVE))
    }
}

fn pointer_at(record: &[u8], offset: usize, layout: &Layout) -> Option<u64> {
    if layout.pointer_bytes == 4 {
        u32_at(record, offset).map(u64::from)
    } else {
        u64_at(record, offset)
    }
}

impl<Api: WindowsApi> Parameters<'_, Api> {
    /// A `UNICODE_STRING`: its length in bytes, and a pointer to the text after some padding.
    fn text(&self, offset: u64) -> Option<String> {
        let pointer_offset = self.layout.pointer_bytes;
        let address = self.address.wrapping_add(offset);
        let header = self.process.read(address, pointer_offset * 2)?;
        let length = usize::from(bytes_at(&header, 0).map(u16::from_le_bytes)?);
        if length > MAX_TEXT_BYTES {
            return None;
        }
        let text = pointer_at(&header, pointer_offset, self.layout)?;
        self.process.read(text, length).map(|bytes| utf16(&bytes))
    }

    fn environment(&self) -> Option<Vec<u8>> {
        let read = |offset| {
            self.process
                .pointer(self.address.wrapping_add(offset), self.layout)
        };
        let (address, size) = (
            read(self.layout.environment),
            read(self.layout.environment_size),
        );
        let size = size?.min(MAX_ENVIRONMENT_BYTES);
        self.process.read(address?, usize::try_from(size).ok()?)
    }
}

/// The environment block and the working directory.
pub(super) fn read_parameters(
    process: &OpenProcess<impl WindowsApi>,
) -> (Option<Vec<u8>>, Option<String>) {
    let Some(parameters) = process.own_parameters() else {
        return (None, None);
    };
    let folder = parameters.text(parameters.layout.working_directory);
    (
        parameters.environment(),
        folder.filter(|folder| !folder.is_empty()),
    )
}

/// The program's path and its command line.
pub(super) fn read_command(
    process: &OpenProcess<impl WindowsApi>,
) -> (Option<String>, Option<String>) {
    let Some(parameters) = process.own_parameters() else {
        return (None, None);
    };
    (
        parameters.text(parameters.layout.image_path),
        parameters.text(parameters.layout.command_line),
    )
}
