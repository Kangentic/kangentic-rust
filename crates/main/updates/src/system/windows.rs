use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    WinVerifyTrust,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::core::PCWSTR;

use crate::install::NoSigner;

fn size_of<T>() -> u32 {
    u32::try_from(std::mem::size_of::<T>()).unwrap_or_default()
}

pub fn idle_seconds() -> f64 {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>(),
        dwTime: 0,
    };
    // SAFETY: `last` says its own size and lives through the call.
    let asked = unsafe { GetLastInputInfo(&raw mut last) };
    if !asked.as_bool() {
        return 0.0;
    }
    // SAFETY: it only reads a number.
    let now = unsafe { GetTickCount() };
    // Both begin at zero again after 49 days.
    f64::from(now.wrapping_sub(last.dwTime)) / 1000.0
}

/// Windows says what a user may do with a folder only once somebody tries.
pub fn can_write(folder: &Path) -> bool {
    folder
        .metadata()
        .is_ok_and(|about| about.is_dir() && !about.permissions().readonly())
}

/// Nothing is started from such a place here.
pub const fn is_read_only(_place: &Path) -> bool {
    false
}

/// Such a release is not made for Windows.
pub const fn is_translated() -> bool {
    false
}

/// Windows has no such number.
pub const fn user() -> u32 {
    0
}

pub fn is_program(place: &Path) -> bool {
    place.is_file()
}

/// Asks Windows whether the signature is whole and leads to somebody it trusts, and reads the name out of that answer.
pub fn signer_of(program: &Path) -> Result<String, NoSigner> {
    let path: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>(),
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..WINTRUST_FILE_INFO::default()
    };
    let mut asked = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &raw mut file,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..WINTRUST_DATA::default()
    };
    let mut how = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `asked` names `file`, which names `path`, and all three live until the answer is given back below.
    let trusts = unsafe { WinVerifyTrust(HWND::default(), &raw mut how, (&raw mut asked).cast()) };
    let signer = if trusts == 0 {
        // SAFETY: the answer of the call above is still open.
        unsafe { name_in(&asked) }.ok_or(NoSigner::Nameless)
    } else {
        Err(NoSigner::Invalid(trusts.cast_unsigned()))
    };
    asked.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: the same data as above. It gives the answer back.
    unsafe { WinVerifyTrust(HWND::default(), &raw mut how, (&raw mut asked).cast()) };
    signer
}

/// The name in the first certificate of the first signer.
///
/// # Safety
/// `asked` holds an answer that has not been given back.
unsafe fn name_in(asked: &WINTRUST_DATA) -> Option<String> {
    // SAFETY: each of the three gives a part of the open answer, or nothing, and that is looked at before the next.
    let certificate: *const CERT_CONTEXT = unsafe {
        let answer = WTHelperProvDataFromStateData(asked.hWVTStateData);
        if answer.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(answer, 0, false, 0);
        if signer.is_null() {
            return None;
        }
        let first = WTHelperGetProvCertFromChain(signer, 0);
        first.as_ref()?.pCert
    };
    if certificate.is_null() {
        return None;
    }
    let mut name = [0_u16; 512];
    let kind = CERT_NAME_SIMPLE_DISPLAY_TYPE;
    // SAFETY: the certificate belongs to the open answer, and the call writes no further than `name` is long.
    let length = unsafe { CertGetNameStringW(certificate, kind, 0, None, Some(&mut name)) };
    // It counts the zero at the end, and an empty name is that zero alone.
    let length = usize::try_from(length).ok()?.checked_sub(1)?;
    let name = String::from_utf16_lossy(name.get(..length)?);
    Some(name).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of Windows that has its signature inside, which most have in a list beside them.
    fn signed_program() -> std::path::PathBuf {
        let windows = std::env::var_os("SystemRoot").unwrap();
        Path::new(&windows).join("explorer.exe")
    }

    #[test]
    fn a_signed_program_says_who_signed_it() {
        let signer = signer_of(&signed_program());
        assert_eq!(signer.as_deref(), Ok("Microsoft Windows"));
    }

    #[test]
    fn a_program_that_was_changed_or_never_signed_has_no_signer() {
        let own = std::env::current_exe().unwrap();
        // TRUST_E_NOSIGNATURE
        assert_eq!(signer_of(&own), Err(NoSigner::Invalid(0x800B_0100)));

        let folder = tempfile::tempdir().unwrap();
        let changed = folder.path().join("changed.exe");
        let mut bytes = std::fs::read(signed_program()).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        std::fs::write(&changed, bytes).unwrap();
        // TRUST_E_BAD_DIGEST
        assert_eq!(signer_of(&changed), Err(NoSigner::Invalid(0x8009_6010)));
        assert!(signer_of(&folder.path().join("none.exe")).is_err());
    }
}
