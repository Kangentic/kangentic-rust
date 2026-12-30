//! A place in the code, without the folders of the computer that built it.

use std::panic::Location;

use serde::{Deserialize, Serialize};

/// Where something happened.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    /// From the folder of the repository, or from the name of a library: `crates/main/git/core/src/lib.rs`, `tokio-1.48.0/src/lib.rs`,
    /// `library/core/src/option.rs`.
    pub file: String,
    pub line: u32,
    pub column: u32,
}

impl Place {
    #[must_use]
    pub fn of(location: &Location<'_>) -> Self {
        Self::at(location.file(), location.line(), location.column())
    }

    /// `file` is as the compiler names it.
    #[must_use]
    pub fn at(file: &str, line: u32, column: u32) -> Self {
        Self {
            file: without_folders(file),
            line,
            column,
        }
    }

    /// The part of the app it is in: `main/git/core`, or the name of a library.
    #[must_use]
    pub fn part(&self) -> String {
        let own = self.file.strip_prefix("crates/");
        let within = own.and_then(|rest| {
            rest.split_once("/src/")
                .or_else(|| rest.split_once("/tests/"))
        });
        match within {
            Some((part, _)) => part.to_owned(),
            None => self.file.split('/').next().unwrap_or_default().to_owned(),
        }
    }
}

/// The path from the first folder that says something. What stands before it is of the computer that built the program.
fn without_folders(file: &str) -> String {
    let file = file.replace('\\', "/");
    // A library: `<cargo>/registry/src/<index>/<name>-<version>/src/...`
    if let Some((_, rest)) = file.split_once("/registry/src/") {
        return rest
            .split_once('/')
            .map_or(rest, |(_, path)| path)
            .to_owned();
    }
    // The standard library: `/rustc/<commit>/library/...`, or its folder on this computer. Folders of its own are called `crates`.
    let of_rust = file
        .strip_prefix("/rustc/")
        .and_then(|rest| rest.split_once('/'));
    let of_rust = of_rust.map(|(_, path)| path).or_else(|| {
        let (_, path) = file.split_once("/lib/rustlib/src/rust/")?;
        Some(path)
    });
    if let Some(path) = of_rust {
        return path.to_owned();
    }
    // Ours comes first, because a checkout can lie in a folder called `library`, and so can a folder in it.
    for start in ["crates/", "library/"] {
        if file.starts_with(start) {
            return file;
        }
        if let Some(at) = file.rfind(&format!("/{start}")) {
            return file[at + 1..].to_owned();
        }
    }
    // Something else, such as a file a build made. Its name is enough.
    file.rsplit('/').next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_no_folder_of_the_computer_that_built_it() {
        for (file, expected, part) in [
            (
                "crates\\main\\git\\core\\src\\lib.rs",
                "crates/main/git/core/src/lib.rs",
                "main/git/core",
            ),
            (
                "crates/main/core/src/thread.rs",
                "crates/main/core/src/thread.rs",
                "main/core",
            ),
            (
                r"C:\Users\dev\work\crates\app\src\main.rs",
                "crates/app/src/main.rs",
                "app",
            ),
            (
                r"C:\Users\dev\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\tokio-1.48.0\src\task.rs",
                "tokio-1.48.0/src/task.rs",
                "tokio-1.48.0",
            ),
            (
                "/rustc/1a2b3c/library/core/src/option.rs",
                "library/core/src/option.rs",
                "library",
            ),
            (
                "/rustc/1a2b3c/library/stdarch/crates/core_arch/src/x86/sse2.rs",
                "library/stdarch/crates/core_arch/src/x86/sse2.rs",
                "library",
            ),
            (
                r"C:\Users\dev\.rustup\toolchains\stable\lib\rustlib\src\rust\library\std\src\io.rs",
                "library/std/src/io.rs",
                "library",
            ),
            (
                "/home/dev/library/app/crates/main/git/core/src/library/a.rs",
                "crates/main/git/core/src/library/a.rs",
                "main/git/core",
            ),
            ("library/core/src/a.rs", "library/core/src/a.rs", "library"),
            ("/home/dev/target/out/made.rs", "made.rs", "made.rs"),
        ] {
            let place = Place {
                file: without_folders(file),
                line: 1,
                column: 1,
            };
            assert_eq!(place.file, expected);
            assert_eq!(place.part(), part, "{file}");
        }
    }
}
