//! Brings Chromium's library into memory while its program starts, on Windows.
//!
//! The library has 280 MB, and a start after the computer was turned on finds none of it in
//! memory. Windows then reads it in small pieces, each at the moment somebody needs it. Read as a
//! whole it is there much sooner. A library that was loaded before costs nothing. The first start
//! of a freshly copied version gets longer by it.

use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{GENERIC_EXECUTE, GENERIC_READ, HANDLE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY,
    PrefetchVirtualMemory, SEC_IMAGE, UnmapViewOfFile, WIN32_MEMORY_RANGE_ENTRY,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::PCWSTR;

const LIBRARY: &str = "libcef.dll";

/// Begins to read the library beside this program, and does not wait for it.
pub(super) fn read_library(program: &Path) -> JoinHandle<io::Result<usize>> {
    let library = program.with_file_name(LIBRARY);
    thread::spawn(move || read_as_program(&library))
}

/// Has Windows read a library whole, and answers how many bytes it has in memory. Windows keeps the
/// pages of a library apart from those of a file that somebody reads, so it is opened here the way
/// a program loads it. None of its code runs.
fn read_as_program(path: &Path) -> io::Result<usize> {
    let mut file = OpenOptions::new()
        .access_mode(GENERIC_READ.0 | GENERIC_EXECUTE.0)
        .open(path)?;
    let size = size_in_memory(&mut file)?;
    // SAFETY: the file is open. The answer is a new handle, which only this function has.
    let mapping = unsafe {
        let mapping = CreateFileMappingW(
            HANDLE(file.as_raw_handle()),
            None,
            PAGE_READONLY | SEC_IMAGE,
            0,
            0,
            PCWSTR::null(),
        )?;
        OwnedHandle::from_raw_handle(mapping.0)
    };
    // SAFETY: the mapping is alive.
    let view = unsafe { MapViewOfFile(HANDLE(mapping.as_raw_handle()), FILE_MAP_READ, 0, 0, 0) };
    if view.Value.is_null() {
        return Err(io::Error::last_os_error());
    }
    let view = View(view);
    let whole = WIN32_MEMORY_RANGE_ENTRY {
        VirtualAddress: view.0.Value,
        NumberOfBytes: size,
    };
    // SAFETY: the view is alive until this function ends. A size beyond its end is an error and no
    // access.
    unsafe { PrefetchVirtualMemory(GetCurrentProcess(), &[whole], 0) }?;
    Ok(size)
}

/// Gone with this value. What Windows has read stays in memory for the next one who needs it.
struct View(MEMORY_MAPPED_VIEW_ADDRESS);

impl Drop for View {
    fn drop(&mut self) {
        // A failure leaves the view until the program ends, and that costs addresses and no memory.
        // SAFETY: this value is the only one that has the view.
        let _ = unsafe { UnmapViewOfFile(self.0) };
    }
}

/// How large a program is once it is loaded, from its head (`SizeOfImage`).
fn size_in_memory(file: &mut (impl Read + Seek)) -> io::Result<usize> {
    const WHERE_THE_HEAD_IS: u64 = 0x3c;
    const SIGNATURE: [u8; 4] = *b"PE\0\0";
    /// From the end of the signature: the first head of 20 bytes, and 56 bytes of the second one.
    const TO_THE_SIZE: i64 = 20 + 56;
    let mut number = [0; 4];
    file.seek(SeekFrom::Start(WHERE_THE_HEAD_IS))?;
    file.read_exact(&mut number)?;
    file.seek(SeekFrom::Start(u32::from_le_bytes(number).into()))?;
    file.read_exact(&mut number)?;
    if number != SIGNATURE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    file.seek(SeekFrom::Current(TO_THE_SIZE))?;
    file.read_exact(&mut number)?;
    usize::try_from(u32::from_le_bytes(number)).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn a_library_is_read_whole_and_can_be_written_over_after_that() {
        let folder = tempfile::tempdir().unwrap();
        let library = folder.path().join(LIBRARY);
        // Any program will do.
        std::fs::copy(std::env::current_exe().unwrap(), &library).unwrap();
        let on_the_disk = std::fs::metadata(&library).unwrap().len();
        let read = read_as_program(&library).unwrap();
        assert!(read as u64 > on_the_disk / 2, "{read} of {on_the_disk}");
        assert_eq!(read % 4096, 0, "whole pages");
        // An update has to be able to replace it.
        std::fs::remove_file(&library).unwrap();
        std::fs::write(&library, "").unwrap();
    }

    #[test]
    fn the_library_beside_the_program_is_the_one_that_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("browser.exe");
        assert!(read_library(&program).join().unwrap().is_err(), "none");
        let library = folder.path().join("libcef.dll");
        std::fs::copy(std::env::current_exe().unwrap(), library).unwrap();
        assert!(read_library(&program).join().unwrap().unwrap() > 0);
    }

    #[test]
    fn what_is_no_library_is_an_error_and_nothing_more() {
        let folder = tempfile::tempdir().unwrap();
        assert!(read_as_program(&folder.path().join(LIBRARY)).is_err());
        let mut head = vec![0; 0x40];
        head[0x3c] = 0x40;
        assert!(size_in_memory(&mut Cursor::new(&head)).is_err(), "it ends");
        head.extend([0; 100]);
        assert!(size_in_memory(&mut Cursor::new(&head)).is_err(), "no sign");
        head[0x40..0x44].copy_from_slice(b"PE\0\0");
        head[0x40 + 24 + 56..][..4].copy_from_slice(&0x2000_u32.to_le_bytes());
        assert_eq!(size_in_memory(&mut Cursor::new(&head)).unwrap(), 0x2000);
        let file = folder.path().join("half");
        std::fs::write(&file, &head).unwrap();
        assert!(read_as_program(&file).is_err());
    }
}
