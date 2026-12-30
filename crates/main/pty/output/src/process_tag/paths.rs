//! Paths as Node's `path` module reads them, for any system on any computer.

/// The system whose processes are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    /// This computer's, or `None` where the app does not run.
    #[must_use]
    pub const fn current() -> Option<Self> {
        if cfg!(windows) {
            Some(Self::Windows)
        } else if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else {
            None
        }
    }

    /// Two paths that differ only in case name one folder.
    #[must_use]
    pub const fn has_case_insensitive_paths(self) -> bool {
        !matches!(self, Self::Linux)
    }

    /// `path.isAbsolute`
    #[must_use]
    pub fn is_absolute(self, path: &str) -> bool {
        match (self, path.as_bytes()) {
            (Self::Windows, [b'/' | b'\\', ..]) => true,
            (Self::Windows, [letter, b':', b'/' | b'\\', ..]) => letter.is_ascii_alphabetic(),
            (Self::Windows, _) => false,
            (_, bytes) => bytes.first() == Some(&b'/'),
        }
    }

    const fn is_separator(self, character: char) -> bool {
        character == '/' || (character == '\\' && matches!(self, Self::Windows))
    }

    /// `path.resolve(folder, relative)`, for a `folder` that is absolute.
    ///
    /// `C:app.js` is a file in the folder that is open on drive C. Node asks the system which one that is
    /// when `folder` is on another drive. Here it is that drive's top folder.
    #[must_use]
    pub fn resolve(self, folder: &str, relative: &str) -> String {
        let (mut root, mut rest) = self.split_root(folder);
        let (drive, relative) = self.split_root(relative);
        if !drive.is_empty() {
            if !drive.eq_ignore_ascii_case(&root) {
                rest = "";
            }
            root = drive;
        }
        let mut segments: Vec<&str> = Vec::new();
        for segment in [rest, relative]
            .into_iter()
            .flat_map(|part| part.split(|character| self.is_separator(character)))
        {
            match segment {
                "" | "." => {}
                ".." => {
                    segments.pop();
                }
                name => segments.push(name),
            }
        }
        let separator = if self == Self::Windows { "\\" } else { "/" };
        format!("{root}{separator}{}", segments.join(separator))
    }

    /// The drive or the share, and what follows it.
    fn split_root(self, path: &str) -> (String, &str) {
        if self != Self::Windows {
            return (String::new(), path);
        }
        let is_separator = |character| self.is_separator(character);
        if let [letter, b':', ..] = path.as_bytes()
            && letter.is_ascii_alphabetic()
        {
            return (path[..2].to_owned(), &path[2..]);
        }
        let share = path
            .strip_prefix(is_separator)
            .and_then(|rest| rest.strip_prefix(is_separator));
        if let Some(share) = share {
            let mut parts = share.splitn(3, is_separator);
            if let (Some(server), Some(name)) = (parts.next(), parts.next())
                && !server.is_empty()
                && !name.is_empty()
            {
                return (
                    format!(r"\\{server}\{name}"),
                    parts.next().unwrap_or_default(),
                );
            }
        }
        (String::new(), path)
    }
}

/// The disk, as far as this crate asks it.
pub trait Files {
    /// The path with every link followed, or `None` when it cannot be read.
    fn real_path(&self, path: &str) -> Option<String>;

    fn is_file(&self, path: &str) -> bool;
}

/// Rust gives the `\\?\` form of a real path on Windows, and Node takes that prefix off.
fn without_verbatim_prefix(path: &str) -> String {
    match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
    }
}

/// This computer's disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemFiles;

impl Files for SystemFiles {
    fn real_path(&self, path: &str) -> Option<String> {
        let real = std::fs::canonicalize(path).ok()?;
        Some(without_verbatim_prefix(real.to_str()?))
    }

    fn is_file(&self, path: &str) -> bool {
        std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
    }
}

#[cfg(test)]
mod tests {
    use super::{Files, Platform, SystemFiles, without_verbatim_prefix};

    #[test]
    fn a_program_path_is_resolved_across_drives_and_shares_as_node_does() {
        let windows = Platform::Windows;
        assert_eq!(windows.resolve(r"C:\repo", "D:app.js"), r"D:\app.js");
        assert_eq!(windows.resolve(r"C:\repo", "C:app.js"), r"C:\repo\app.js");
        assert_eq!(
            windows.resolve(r"\\server\share\repo", r"..\app.js"),
            r"\\server\share\app.js"
        );
        assert_eq!(
            Platform::Linux.resolve("/repo", "./a/../app.js"),
            "/repo/app.js"
        );
    }

    #[test]
    fn this_computer_is_asked_for_real_files_and_names_its_own_system() {
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        assert!(SystemFiles.is_file(manifest));
        assert!(!SystemFiles.is_file(env!("CARGO_MANIFEST_DIR")));
        let real = SystemFiles.real_path(manifest).unwrap();
        assert!(real.ends_with("Cargo.toml"), "{real}");
        assert!(!real.starts_with(r"\\?\"), "{real}");
        assert_eq!(SystemFiles.real_path(&format!("{manifest}.none")), None);
        let own = if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Linux
        };
        assert_eq!(Platform::current(), Some(own));
    }

    #[test]
    fn writes_a_real_path_as_node_does() {
        for (real, expected) in [
            (r"\\?\C:\repo", r"C:\repo"),
            (r"\\?\UNC\server\share\repo", r"\\server\share\repo"),
            (r"\\server\share", r"\\server\share"),
            ("/home/dev", "/home/dev"),
        ] {
            assert_eq!(without_verbatim_prefix(real), expected);
        }
    }
}
