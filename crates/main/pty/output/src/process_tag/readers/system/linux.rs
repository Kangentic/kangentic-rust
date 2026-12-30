//! `/proc` of this computer.

use std::io;

use crate::process_tag::readers::linux::{ProcError, ProcFiles};

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemProc;

fn error_of(error: io::Error) -> ProcError {
    match error.raw_os_error() {
        Some(libc::ENOENT) => ProcError::Missing,
        Some(libc::ESRCH) => ProcError::Ended,
        Some(libc::EACCES) => ProcError::Other("EACCES: permission denied".to_owned()),
        Some(libc::EPERM) => ProcError::Other("EPERM: operation not permitted".to_owned()),
        _ => ProcError::Other(error.to_string()),
    }
}

impl ProcFiles for SystemProc {
    fn list(&self, folder: &str) -> Result<Vec<String>, ProcError> {
        let mut names = std::fs::read_dir(format!("/proc/{folder}"))
            .and_then(|entries| {
                entries
                    .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
                    .collect::<io::Result<Vec<String>>>()
            })
            .map_err(error_of)?;
        names.sort_unstable();
        Ok(names)
    }

    fn read(&self, file: &str) -> Result<Vec<u8>, ProcError> {
        std::fs::read(format!("/proc/{file}")).map_err(error_of)
    }

    fn link(&self, file: &str) -> Result<String, ProcError> {
        let target = std::fs::read_link(format!("/proc/{file}")).map_err(error_of)?;
        Ok(target.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{ProcError, error_of, io};

    #[test]
    fn a_read_of_proc_that_fails_says_what_the_original_names() {
        let of = |code| error_of(io::Error::from_raw_os_error(code));
        assert!(matches!(of(libc::ENOENT), ProcError::Missing));
        assert!(matches!(of(libc::ESRCH), ProcError::Ended));
        assert_eq!(of(libc::EACCES).to_string(), "EACCES: permission denied");
        assert_eq!(
            of(libc::EPERM).to_string(),
            "EPERM: operation not permitted"
        );
        assert!(matches!(of(libc::EIO), ProcError::Other(_)));
    }
}
