//! An error of the disk that says which call failed on which path, for whoever reads it.

use std::error::Error;
use std::{fmt, io};

/// What the system said, with the words a person reads: `EACCES: permission denied, mkdir '/x'`.
#[derive(Debug)]
struct FileCallError {
    text: String,
    system: io::Error,
}

impl fmt::Display for FileCallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

/// It names no cause, as Node's error has none. What the system said would be reported as one.
impl Error for FileCallError {}

/// The error with other words. Its kind stays, and [`system_error`] finds what the system said.
#[must_use]
pub fn with_text(system: io::Error, text: String) -> io::Error {
    io::Error::new(system.kind(), FileCallError { text, system })
}

/// The error of the system in one of [`with_text`], or the error itself. Who asks for the system's number asks this one.
#[must_use]
pub fn system_error(error: &io::Error) -> &io::Error {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<FileCallError>())
        .map_or(error, |call| &call.system)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_with_other_words_keeps_its_kind_and_its_number() {
        let text = "ENOENT: no such file or directory, open '/x'";
        let named = with_text(io::Error::from_raw_os_error(2), text.to_owned());
        assert_eq!(named.to_string(), text);
        assert_eq!(named.kind(), io::ErrorKind::NotFound);
        assert_eq!(system_error(&named).raw_os_error(), Some(2));
        let plain = io::Error::from_raw_os_error(2);
        assert_eq!(system_error(&plain).raw_os_error(), Some(2));
        let other = io::Error::other("mine");
        assert_eq!(system_error(&other).to_string(), "mine");
    }
}
