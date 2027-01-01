//! The oldest Linux that a package runs on, read from the programs and libraries in it.
//!
//! A program asks for the C library of the system it was built on, and the libraries we ship were built on others. Nobody writes that
//! number down here: a package that said too little would install on a system where the app does not start.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::Path;

use kangentic_shared_domain::release::compare_versions;

use super::Contents;
use crate::error::AppError;
use crate::tooling::live::plain;

const ELF: &[u8; 4] = b"\x7fELF";

/// The compiler whose C++ library first has a version, which is how Debian and Ubuntu count that library. GCC's page on its ABI has
/// the list: <https://gcc.gnu.org/onlinedocs/libstdc++/manual/abi.html>. A library of ours that asks for another one needs a row.
const COMPILER_OF: [(&str, &str); 2] = [("3.4.22", "6"), ("3.4.29", "11")];

/// What a system has to have at least.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldestSystem {
    /// Of the C library, such as `2.35`.
    pub glibc: String,
    /// Of the C++ library. `None` when nothing in the package uses it.
    pub glibcxx: Option<String>,
    /// Of each library of the system by itself, such as `GLIBC_2.29` of `libm.so.6`.
    pub libraries: BTreeMap<String, String>,
}

impl OldestSystem {
    /// Of all that lies in `tree`.
    pub fn of(tree: &Path, files: &Contents) -> Result<Self, AppError> {
        let mut said = String::new();
        for place in files.keys() {
            let file = tree.join(place);
            if !is_elf(&file).map_err(AppError::io("cannot read a file of the package"))? {
                continue;
            }
            let mut list = plain(Path::new("readelf"), tree);
            // Its words are another language's in another one.
            list.env("LC_ALL", "C").args(["--wide", "--version-info"]);
            let list = list
                .arg(&file)
                .output()
                .map_err(AppError::io("cannot start readelf"))?;
            if !list.status.success() {
                return Err(AppError::NotWhole(format!("readelf cannot read {place}")));
            }
            said.push_str(&String::from_utf8_lossy(&list.stdout));
        }
        Self::read(&said)
            .ok_or_else(|| AppError::NotWhole("no program asks for a C library".to_owned()))
    }

    /// Out of what `readelf` says of each file.
    fn read(said: &str) -> Option<Self> {
        let mut libraries = BTreeMap::new();
        for (file, version) in asked_for(said) {
            if !["GLIBC_", "GLIBCXX_"]
                .iter()
                .any(|beginning| number(version, beginning).is_some())
            {
                continue;
            }
            let newest = libraries
                .entry(file.to_owned())
                .or_insert_with(|| version.to_owned());
            if compare_versions(after_name(version), after_name(newest)).is_gt() {
                version.clone_into(newest);
            }
        }
        Some(Self {
            glibc: newest(&libraries, "GLIBC_")?,
            glibcxx: newest(&libraries, "GLIBCXX_"),
            libraries,
        })
    }

    /// For `Pre-Depends`. An update runs `dpkg -i` and then `apt-get install -f`. Under `Depends` the first would overwrite the version
    /// that works, and the second would remove it. This way `dpkg` refuses before it touches a file.
    pub fn for_deb(&self) -> Result<String, AppError> {
        let c = format!("libc6 (>= {})", self.glibc);
        let Some(glibcxx) = &self.glibcxx else {
            return Ok(c);
        };
        let row = COMPILER_OF.iter().find(|(version, _)| version == glibcxx);
        let Some((_, compiler)) = row else {
            let missing = format!("COMPILER_OF has no row for the C++ library {glibcxx}");
            return Err(AppError::NotWhole(missing));
        };
        Ok(format!("{c}, libstdc++6 (>= {compiler})"))
    }

    /// As `Requires`, one for each library. The `libc.so.6` of RHEL 9 has the name `GLIBC_2.35` for some functions that its makers took from
    /// there, and its `libm.so.6` has not. With one name for all, a program that needs the second is installed and does not start.
    pub fn for_rpm(&self) -> Vec<String> {
        let libraries = self.libraries.iter();
        libraries
            .map(|(file, version)| format!("{file}({version})(64bit)"))
            .collect()
    }
}

fn is_elf(file: &Path) -> io::Result<bool> {
    // A link leads to a file that is looked at by itself.
    if fs::symlink_metadata(file)?.is_symlink() {
        return Ok(false);
    }
    let mut head = Vec::new();
    File::open(file)?.take(4).read_to_end(&mut head)?;
    Ok(head == ELF)
}

/// Each version that is asked for, with the library it is asked of. What a library offers itself is listed too, before them.
fn asked_for(said: &str) -> Vec<(&str, &str)> {
    let mut is_asked_for = false;
    let mut file = None;
    let mut found = Vec::new();
    for line in said.lines() {
        if line.starts_with("Version ") {
            is_asked_for = line.starts_with("Version needs section");
            file = None;
        }
        let word = |before: &str| {
            let (_, rest) = line.split_once(before)?;
            rest.split_whitespace().next()
        };
        file = word("File: ").or(file);
        if let (true, Some(file), Some(name)) = (is_asked_for, file, word("Name: ")) {
            found.push((file, name));
        }
    }
    found
}

/// The number in a name such as `GLIBC_2.35`. `GLIBC_PRIVATE` has none.
fn number<'a>(version: &'a str, beginning: &str) -> Option<&'a str> {
    let number = version.strip_prefix(beginning)?;
    number
        .starts_with(|first: char| first.is_ascii_digit())
        .then_some(number)
}

fn after_name(version: &str) -> &str {
    version
        .split_once('_')
        .map_or(version, |(_, number)| number)
}

/// The newest version with this beginning that any library is asked for.
fn newest(libraries: &BTreeMap<String, String>, beginning: &str) -> Option<String> {
    let numbers = libraries.values();
    let numbers = numbers.filter_map(|version| number(version, beginning));
    let newest = numbers.max_by(|one, other| compare_versions(one, other));
    newest.map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = "
Version symbols section '.gnu.version' contains 3 entries:
 Addr: 0x0000000000000f00  Offset: 0x00000f00  Link: 5 (.dynsym)
  000:   0 (*local*)       2 (GLIBC_2.17)    3 (GLIBC_2.99)

Version definition section '.gnu.version_d' contains 1 entry:
  0x0000: Rev: 1  Flags: none  Index: 2  Cnt: 1  Name: GLIBC_2.90

Version needs section '.gnu.version_r' contains 2 entries:
 Addr: 0x0000000000001000  Offset: 0x00001000  Link: 6 (.dynstr)
  000000: Version: 1  File: libm.so.6  Cnt: 2
  0x0010:   Name: GLIBC_2.35  Flags: none  Version: 5
  0x0020:   Name: GLIBC_2.9  Flags: none  Version: 4
  0x0030:   Name: GLIBC_PRIVATE  Flags: none  Version: 3
  0x0040: Version: 1  File: libstdc++.so.6  Cnt: 1
  0x0050:   Name: GLIBCXX_3.4.22  Flags: none  Version: 2

Version symbols section '.gnu.version' contains 1 entry:
Version needs section '.gnu.version_r' contains 2 entries:
  000000: Version: 1  File: libc.so.6  Cnt: 2
  0x0010:   Name: GLIBC_2.9  Flags: none  Version: 5
  0x0020:   Name: GLIBC_2.28  Flags: none  Version: 5
  0x0030: Version: 1  File: libstdc++.so.6  Cnt: 2
  0x0040:   Name: GLIBCXX_3.4.9  Flags: none  Version: 2
  0x0050:   Name: CXXABI_1.3.11  Flags: none  Version: 2
  0x0060: Version: 1  File: libours.so  Cnt: 1
  0x0070:   Name: OURS_1.2  Flags: none  Version: 2
";

    /// What a package says too little of is a system where the app is installed and does not start.
    #[test]
    fn a_package_asks_for_the_newest_version_that_a_file_in_it_asks_for() {
        let oldest = OldestSystem::read(SAID).unwrap();
        let deb = "libc6 (>= 2.35), libstdc++6 (>= 6)";
        assert_eq!(oldest.for_deb().unwrap(), deb);
        // Each library by itself: one system has the name `GLIBC_2.35` in the first and not in the second.
        let rpm = [
            "libc.so.6(GLIBC_2.28)(64bit)",
            "libm.so.6(GLIBC_2.35)(64bit)",
            "libstdc++.so.6(GLIBCXX_3.4.22)(64bit)",
        ];
        assert_eq!(oldest.for_rpm(), rpm);
    }

    #[test]
    fn a_version_that_nobody_can_name_makes_no_package() {
        assert_eq!(OldestSystem::read("There is no version information."), None);
        let of = |glibcxx: Option<&str>| OldestSystem {
            glibc: "2.35".to_owned(),
            glibcxx: glibcxx.map(str::to_owned),
            libraries: BTreeMap::new(),
        };
        assert_eq!(of(None).for_deb().unwrap(), "libc6 (>= 2.35)");
        let error = of(Some("3.4.99")).for_deb().unwrap_err();
        assert!(error.to_string().contains("3.4.99"), "{error}");
    }

    /// The program of this test was built on this system, so its C library is no older than what the program asks for.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn a_program_that_was_just_built_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let none = super::super::contents(folder.path()).unwrap();
        assert!(OldestSystem::of(folder.path(), &none).is_err());
        fs::write(folder.path().join("words.txt"), "no program").unwrap();
        fs::copy(
            std::env::current_exe().unwrap(),
            folder.path().join("program"),
        )
        .unwrap();
        let files = super::super::contents(folder.path()).unwrap();
        let oldest = OldestSystem::of(folder.path(), &files).unwrap();
        assert!(oldest.glibc.starts_with("2."), "{oldest:?}");
        fs::write(folder.path().join("program"), "\x7fELF and no more").unwrap();
        assert!(OldestSystem::of(folder.path(), &files).is_err());
    }
}
