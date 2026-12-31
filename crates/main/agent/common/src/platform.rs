//! The operating system a rule is about: `process.platform` of the original.
//!
//! It is a value, not a `cfg`, because the original reads it at run time, and each recording names one.

use kangentic_shared_types::text_enum;

text_enum! {
    /// An operating system the app runs on.
    pub enum Platform {
        Windows = "win32",
        MacOs = "darwin",
        Linux = "linux",
    }
}

impl Platform {
    /// The operating system this program was built for.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// `process.platform === 'win32'`
    #[must_use]
    pub const fn is_windows(self) -> bool {
        matches!(self, Self::Windows)
    }
}

#[cfg(test)]
mod tests {
    use super::Platform;

    #[test]
    fn names_the_system_this_program_was_built_for() {
        let expected = if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Linux
        };
        assert_eq!(
            std::hint::black_box(Platform::current as fn() -> Platform)(),
            expected
        );
    }
}
