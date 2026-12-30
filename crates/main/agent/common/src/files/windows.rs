//! What Rust does not tell of a Windows file.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;

use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
};

/// The file, opened only to ask about it, which works on a program that runs and on a folder.
pub(super) fn open_to_ask(path: &str) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

/// Node's `dev` and `ino`: the disk's serial number and the file's number on it.
pub(super) fn device_and_inode(file: &File) -> io::Result<(u64, u64)> {
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: The handle is open while `file` is borrowed, and the call fills the structure it is given.
    let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut information) };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    let inode = u64::from(information.nFileIndexHigh) << 32 | u64::from(information.nFileIndexLow);
    Ok((u64::from(information.dwVolumeSerialNumber), inode))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file that is on no disk has no number on one. It is not given zero for it.
    #[test]
    fn refuses_to_number_what_is_on_no_disk() {
        let device = open_to_ask("NUL").unwrap();
        assert!(device_and_inode(&device).is_err());
    }
}
