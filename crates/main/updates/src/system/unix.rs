//! What Linux and macOS share.

use std::ffi::CString;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::install::NoSigner;

fn as_c(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

pub fn can_write(folder: &Path) -> bool {
    // SAFETY: the text ends in a zero and lives through the call.
    as_c(folder).is_some_and(|folder| unsafe { libc::access(folder.as_ptr(), libc::W_OK) } == 0)
}

/// What the system says of the disk that the place lies on.
fn disk_of(place: &Path) -> Option<libc::statvfs> {
    let place = as_c(place)?;
    let mut about = MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: the text ends in a zero, and `about` has room for the answer. Both live through the call.
    let asked = unsafe { libc::statvfs(place.as_ptr(), about.as_mut_ptr()) };
    // SAFETY: zeros are a whole `statvfs`, and the call only writes over them.
    let about = unsafe { about.assume_init() };
    (asked == 0).then_some(about)
}

pub fn is_read_only(place: &Path) -> bool {
    disk_of(place).is_some_and(|disk| disk.f_flag & libc::ST_RDONLY != 0)
}

#[expect(
    clippy::useless_conversion,
    reason = "a count of blocks has 32 bits on macOS"
)]
pub fn free_space(folder: &Path) -> Option<u64> {
    let disk = disk_of(folder)?;
    Some(u64::from(disk.f_bavail).saturating_mul(u64::from(disk.f_frsize)))
}

pub fn user() -> u32 {
    // SAFETY: it reads a number of this process, and cannot fail.
    unsafe { libc::getuid() }
}

pub fn is_program(place: &Path) -> bool {
    place
        .metadata()
        .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
}

/// Neither has the signatures of Windows.
pub fn signer_of(_program: &Path) -> Result<String, NoSigner> {
    Err(NoSigner::Nameless)
}
