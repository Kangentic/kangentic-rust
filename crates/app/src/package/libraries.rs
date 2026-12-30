//! The libraries of Windows that the programs in a package ask for.
//!
//! `build/msvc-runtime.js` does this for the original, and its head says why: a computer without Microsoft's
//! C++ runtime cannot open onnxruntime. A copy beside a library wins over the one of the system, so a copy older
//! than the library's own tools is worse than none.

use std::collections::BTreeSet;
use std::env::consts::ARCH;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use object::LittleEndian;
use object::pe::{ImageNtHeaders32, ImageNtHeaders64};
use object::read::pe::{ImageNtHeaders, ImageOptionalHeader, PeFile};

use crate::error::AppError;

/// `major.minor` of Microsoft's tools.
type Version = (u32, u32);

/// What a program or a library says about itself.
#[derive(Debug, PartialEq, Eq)]
struct About {
    linked_with: Version,
    /// In lower case, for Windows does not tell cases apart.
    asks_for: BTreeSet<String>,
}

/// The bundler adds it, beside the app's own program. It is the only one with 32 bits.
const UNINSTALLER: &str = "uninstall.exe";

fn about<Kind: ImageNtHeaders>(file: &[u8]) -> object::Result<About> {
    let program = PeFile::<Kind>::parse(file)?;
    let header = program.nt_headers().optional_header();
    let mut asks_for = BTreeSet::new();
    let mut add = |name: &[u8]| asks_for.insert(String::from_utf8_lossy(name).to_lowercase());
    if let Some(table) = program.import_table()? {
        let mut entries = table.descriptors()?;
        while let Some(entry) = entries.next()? {
            add(table.name(entry.name.get(LittleEndian))?);
        }
    }
    if let Some(table) = program.delay_load_import_table()? {
        let mut entries = table.descriptors()?;
        while let Some(entry) = entries.next()? {
            add(table.name(entry.dll_name_rva.get(LittleEndian))?);
        }
    }
    let linked_with = (
        u32::from(header.major_linker_version()),
        u32::from(header.minor_linker_version()),
    );
    Ok(About {
        linked_with,
        asks_for,
    })
}

fn read(file: &Path) -> Result<About, AppError> {
    let failed = || AppError::io(format!("cannot read {}", file.display()));
    let bytes = fs::read(file).map_err(failed())?;
    let about = if name_of(file) == UNINSTALLER {
        about::<ImageNtHeaders32>(&bytes)
    } else {
        about::<ImageNtHeaders64>(&bytes)
    };
    about.map_err(|error| failed()(std::io::Error::other(error)))
}

/// `MSVC_RUNTIME_DLL_PATTERN` of the original, for a name in lower case.
fn is_runtime(name: &str) -> bool {
    let Some(name) = name.strip_suffix(".dll") else {
        return false;
    };
    let is_one_of = |family: &str| {
        name.strip_prefix(family)
            .is_some_and(|rest| rest.is_empty() || rest.len() > 1 && rest.starts_with('_'))
    };
    is_one_of("msvcp140")
        || is_one_of("vcruntime140")
        || ["concrt140", "vccorlib140", "vcomp140"].contains(&name)
}

/// The rest is a part of Windows, or a name that Windows answers itself.
fn is_of_windows(name: &str, system: &Path) -> bool {
    name.starts_with("api-ms-win-")
        || name.starts_with("ext-ms-")
        || !is_of_visual_studio(name) && system.join(name).is_file()
}

/// `msvcp120.dll`, `vcruntime140_1d.dll`: an older or a debug runtime. Visual Studio puts them in the folder of
/// Windows, so this computer has them there and others do not. `msvcp60.dll` and `msvcp110_win.dll` are Windows' own.
fn is_of_visual_studio(name: &str) -> bool {
    let Some(name) = name.strip_suffix(".dll") else {
        return false;
    };
    let is_version = |rest: &str| {
        let rest = rest.strip_suffix('d').unwrap_or(rest);
        let (version, part) = rest.split_once('_').unwrap_or((rest, "1"));
        let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        version.len() == 3 && is_number(version) && part.len() == 1 && is_number(part)
    };
    let families = ["msvcp", "msvcr", "vcruntime", "concrt", "vccorlib", "vcomp"];
    name == "ucrtbased"
        || families
            .iter()
            .any(|family| name.strip_prefix(family).is_some_and(is_version))
}

fn is_program(file: &Path) -> bool {
    let ending = file.extension().map(|ending| ending.to_ascii_lowercase());
    ending.is_some_and(|ending| ending == "dll" || ending == "exe")
}

/// What the programs of one folder ask for that is neither there nor a part of Windows.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Missing {
    /// Files of Microsoft's C++ runtime.
    pub runtime: BTreeSet<String>,
    /// The newest tools that a file which asks for the runtime was made with.
    pub at_least: Version,
    /// `<file> asks for <name>`: nobody has these.
    pub others: Vec<String>,
}

pub fn missing_in(folder: &Path) -> Result<Missing, AppError> {
    let failed = || AppError::io(format!("cannot read {}", folder.display()));
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(failed())? {
        files.push(entry.map_err(failed())?.path());
    }
    files.retain(|file| is_program(file));
    files.sort();
    let files = files.iter().map(|file| Ok((name_of(file), read(file)?)));
    let files = files.collect::<Result<Vec<_>, AppError>>()?;
    let system = std::env::var_os("SystemRoot").unwrap_or_default();
    Ok(missing_among(&files, &Path::new(&system).join("System32")))
}

fn missing_among(files: &[(String, About)], system: &Path) -> Missing {
    let there: BTreeSet<&String> = files.iter().map(|(name, _)| name).collect();
    let mut missing = Missing::default();
    for (file, about) in files {
        for name in about.asks_for.iter().filter(|name| !there.contains(name)) {
            if is_runtime(name) {
                missing.runtime.insert(name.clone());
                missing.at_least = missing.at_least.max(about.linked_with);
            } else if !is_of_windows(name, system) {
                missing.others.push(format!("{file} asks for {name}"));
            }
        }
    }
    missing
}

impl Missing {
    /// Refuses what nobody has, and a missing runtime too, unless the package is for this computer only.
    /// Then it answers with what to say about it.
    pub fn check(&self, folder: &Path, without_runtime: bool) -> Result<Option<String>, AppError> {
        if !self.others.is_empty() {
            return Err(AppError::NotWhole(self.others.join(", ")));
        }
        if self.runtime.is_empty() {
            return Ok(None);
        }
        let names: Vec<&str> = self.runtime.iter().map(String::as_str).collect();
        let what = format!(
            "{} needs {} of Microsoft's C++ runtime {}.{}, and the package has none",
            folder.display(),
            names.join(", "),
            self.at_least.0,
            self.at_least.1
        );
        if without_runtime {
            Ok(Some(what))
        } else {
            Err(AppError::NotWhole(what))
        }
    }
}

fn name_of(file: &Path) -> String {
    file.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

/// Puts the runtime beside the libraries of `folder` that ask for it. Its own files ask for one another, so it
/// goes on until nothing is missing.
pub fn add_runtime(folder: &Path) -> Result<(), AppError> {
    add_runtime_from(folder, runtime_folder, || missing_in(folder))
}

fn add_runtime_from(
    folder: &Path,
    newest: impl FnOnce() -> Result<(PathBuf, Version), AppError>,
    missing_now: impl Fn() -> Result<Missing, AppError>,
) -> Result<(), AppError> {
    let mut missing = missing_now()?;
    if missing.runtime.is_empty() {
        return Ok(());
    }
    let (found, version) = newest()?;
    if version < missing.at_least {
        return Err(AppError::OldRuntime {
            found: format!("{}.{}", version.0, version.1),
            wanted: format!("{}.{}", missing.at_least.0, missing.at_least.1),
        });
    }
    while !missing.runtime.is_empty() {
        for name in &missing.runtime {
            fs::copy(found.join(name), folder.join(name)).map_err(AppError::io(format!(
                "cannot copy {name} from {}",
                found.display()
            )))?;
        }
        missing = missing_now()?;
    }
    Ok(())
}

/// The newest C++ runtime on this computer: `VC/Redist/MSVC/14.44.35112/x64/Microsoft.VC143.CRT` of a Visual Studio.
/// Every Visual Studio is asked, because one can have the folder of a version and no runtime in it.
fn runtime_folder() -> Result<(PathBuf, Version), AppError> {
    let mut versions: Vec<PathBuf> = std::env::var_os("VCToolsRedistDir")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    let studios = visual_studios();
    for studio in studios.iter().flatten() {
        let folders = fs::read_dir(studio.join("VC/Redist/MSVC"))
            .into_iter()
            .flatten();
        versions.extend(folders.flatten().map(|entry| entry.path()));
    }
    newest_runtime(&versions, runtime_processor(ARCH)).ok_or_else(|| {
        let why = studios
            .err()
            .map(|error| format!(". vswhere failed: {error}"));
        let why = why.unwrap_or_default();
        AppError::NotWhole(format!(
            "this computer has no Visual Studio with the C++ runtime for {ARCH}{why}"
        ))
    })
}

/// `REDIST_ARCH_DIRS` of the original, for a name of `std::env::consts::ARCH`.
fn runtime_processor(processor: &str) -> &str {
    match processor {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    }
}

fn visual_studios() -> std::io::Result<Vec<PathBuf>> {
    let programs = std::env::var_os("ProgramFiles(x86)").unwrap_or_else(|| OsString::from("."));
    let finder = Path::new(&programs).join("Microsoft Visual Studio/Installer/vswhere.exe");
    let answer = Command::new(finder)
        .args([
            "-all",
            "-products",
            "*",
            "-utf8",
            "-property",
            "installationPath",
        ])
        .output()?;
    if !answer.status.success() {
        return Err(std::io::Error::other(answer.status.to_string()));
    }
    let answer = String::from_utf8_lossy(&answer.stdout);
    let lines = answer
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    Ok(lines.map(PathBuf::from).collect())
}

/// Of two that are the same, the first one.
fn newest_runtime(versions: &[PathBuf], processor: &str) -> Option<(PathBuf, Version)> {
    let found = versions.iter().rev().filter_map(|folder| {
        let version = version_of(&name_of(folder))?;
        let kinds = fs::read_dir(folder.join(processor)).ok()?;
        let mut kinds = kinds.flatten().map(|entry| entry.path());
        let runtime = kinds.find(|kind| {
            let name = name_of(kind);
            name.starts_with("microsoft.vc14") && name.ends_with(".crt")
        })?;
        Some((runtime, version))
    });
    let (runtime, version) = found.max_by(|(_, one), (_, other)| one.cmp(other))?;
    Some((runtime, (*version.first()?, *version.get(1)?)))
}

/// Every part of it, because two versions can differ in the last one only.
fn version_of(name: &str) -> Option<Vec<u32>> {
    let parts: Option<Vec<u32>> = name.split('.').map(|part| part.parse().ok()).collect();
    parts.filter(|parts| parts.len() > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_runtime_by_its_names() {
        for name in [
            "msvcp140.dll",
            "msvcp140_atomic_wait.dll",
            "vcruntime140_1.dll",
            "vcomp140.dll",
        ] {
            assert!(is_runtime(name), "{name}");
        }
        for name in [
            "msvcp140",
            "msvcp140_.dll",
            "msvcp1400.dll",
            "kernel32.dll",
            "ucrtbase.dll",
        ] {
            assert!(!is_runtime(name), "{name}");
        }
    }

    #[test]
    fn takes_the_newest_runtime_that_is_really_there() {
        let folder = tempfile::tempdir().unwrap();
        let kinds = [
            "14.29.30133/x64/Microsoft.VC142.CRT",
            "14.40.1/x64/Microsoft.VC143.CRT",
            "14.44.35112/Auxiliary",
            "14.51.36231/x64/Microsoft.VC145.OpenMP",
            "v143/x64/Microsoft.VC143.CRT",
        ];
        for kind in kinds {
            fs::create_dir_all(folder.path().join(kind)).unwrap();
        }
        let versions = kinds.map(|kind| folder.path().join(kind.split_once("/").unwrap().0));
        let (found, version) = newest_runtime(&versions, "x64").unwrap();
        assert_eq!(
            (found.ends_with("Microsoft.VC143.CRT"), version),
            (true, (14, 40))
        );
        assert!(newest_runtime(&versions[2..], "x64").is_none());
        assert!(newest_runtime(&versions, "arm64").is_none());
    }

    #[test]
    fn takes_the_runtime_of_the_processor_and_the_newest_build_of_a_version() {
        let folder = tempfile::tempdir().unwrap();
        let versions = ["one/14.44.35211", "two/14.44.35112", "three/14.44.35211"];
        let versions = versions.map(|version| folder.path().join(version));
        for version in &versions {
            for processor in ["x64", "arm64"] {
                fs::create_dir_all(version.join(processor).join("Microsoft.VC143.CRT")).unwrap();
            }
        }
        for (processor, its) in [("x86_64", "x64"), ("aarch64", "arm64")] {
            let (found, _) = newest_runtime(&versions, runtime_processor(processor)).unwrap();
            assert_eq!(found, versions[0].join(its).join("Microsoft.VC143.CRT"));
        }
    }

    #[test]
    fn reads_the_version_of_a_folder() {
        assert_eq!(version_of("14.44.35112"), Some(vec![14, 44, 35112]));
        assert!(version_of("14.44.35112") > version_of("14.29.30133"));
        assert_eq!(version_of("v143"), None);
        assert_eq!(version_of("14"), None);
    }

    fn made_up(name: &str, linked_with: Version, asks_for: &[&str]) -> (String, About) {
        let asks_for = asks_for.iter().map(|name| (*name).to_owned()).collect();
        let about = About {
            linked_with,
            asks_for,
        };
        (name.to_owned(), about)
    }

    #[test]
    fn tells_a_missing_runtime_from_a_library_nobody_has() {
        let system = tempfile::tempdir().unwrap();
        let of_windows = ["kernel32.dll", "msvcp60.dll", "msvcp110_win.dll"];
        for name in of_windows
            .iter()
            .chain(&["msvcp120.dll", "vcruntime140d.dll"])
        {
            fs::write(system.path().join(name), "").unwrap();
        }
        let mut asks_for = of_windows.to_vec();
        asks_for.extend(["api-ms-win-crt-heap-l1-1-0.dll", "b.dll"]);
        let whole = [
            made_up("a.dll", (14, 50), &asks_for),
            made_up("b.dll", (14, 0), &[]),
        ];
        let missing = missing_among(&whole, system.path());
        assert_eq!(missing, Missing::default());
        assert!(missing.check(system.path(), false).unwrap().is_none());

        let files = [
            made_up("a.dll", (14, 50), &["kernel32.dll"]),
            made_up("b.dll", (14, 44), &["msvcp140.dll"]),
            made_up("c.dll", (14, 29), &["vcruntime140.dll"]),
        ];
        let missing = missing_among(&files, system.path());
        assert_eq!(missing.at_least, (14, 44));
        assert_eq!(missing.runtime.len(), 2);
        assert!(missing.check(system.path(), false).is_err());
        let said = missing.check(system.path(), true).unwrap().unwrap();
        assert!(
            said.contains("msvcp140.dll, vcruntime140.dll") && said.contains("14.44"),
            "{said}"
        );

        let nobodys = ["msvcp120.dll", "nobody.dll", "vcruntime140d.dll"];
        let missing = missing_among(&[made_up("a.dll", (14, 0), &nobodys)], system.path());
        assert_eq!(
            missing.others,
            nobodys.map(|name| format!("a.dll asks for {name}"))
        );
        assert!(missing.check(system.path(), true).is_err());
    }

    /// `msvcp140.dll` asks for `vcruntime140.dll`, which nothing asked for before it was there.
    #[test]
    fn copies_the_runtime_until_nothing_is_missing_and_refuses_an_old_one() {
        let (runtime, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let names = ["msvcp140.dll", "vcruntime140.dll"];
        for name in names {
            fs::write(runtime.path().join(name), name).unwrap();
        }
        let missing_now = || {
            let next = names
                .into_iter()
                .find(|name| !folder.path().join(name).exists());
            Ok(Missing {
                runtime: next.into_iter().map(str::to_owned).collect(),
                at_least: (14, 44),
                others: Vec::new(),
            })
        };
        let add = |version| {
            let newest = || Ok((runtime.path().to_owned(), version));
            add_runtime_from(folder.path(), newest, missing_now)
        };
        let refused = add((14, 43)).unwrap_err();
        assert!(matches!(refused, AppError::OldRuntime { .. }), "{refused}");
        assert!(!folder.path().join(names[0]).exists());
        add((14, 44)).unwrap();
        for name in names {
            assert_eq!(fs::read_to_string(folder.path().join(name)).unwrap(), name);
        }
    }

    #[test]
    fn what_is_no_program_is_refused() {
        assert!(about::<ImageNtHeaders64>(b"MZ and nothing more").is_err());
    }

    /// Every program of Windows asks for some library of Windows, and this test is one.
    #[cfg(windows)]
    #[test]
    fn reads_what_a_program_asks_for() {
        let program = std::env::current_exe().unwrap();
        let about = read(&program).unwrap();
        assert!(about.asks_for.contains("kernel32.dll"), "{about:?}");
        assert!(about.linked_with >= (14, 0), "{about:?}");
    }

    /// Windows has its programs of 32 bits in this folder.
    #[cfg(windows)]
    #[test]
    fn only_the_uninstaller_may_have_32_bits() {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let small = windows.join("SysWOW64").join("cmd.exe");
        let folder = tempfile::tempdir().unwrap();
        fs::copy(&small, folder.path().join("Uninstall.exe")).unwrap();
        let about = read(&folder.path().join("Uninstall.exe")).unwrap();
        assert!(!about.asks_for.is_empty(), "{about:?}");
        assert!(missing_in(folder.path()).unwrap().others.is_empty());
        fs::copy(&small, folder.path().join("agent-hook.exe")).unwrap();
        let refused = missing_in(folder.path()).unwrap_err().to_string();
        assert!(refused.contains("agent-hook.exe"), "{refused}");
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_is_read_by_its_programs_and_a_broken_one_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        fs::copy(
            std::env::current_exe().unwrap(),
            folder.path().join("one.exe"),
        )
        .unwrap();
        fs::write(folder.path().join("notes.txt"), "no program").unwrap();
        let missing = missing_in(folder.path()).unwrap();
        assert!(missing.others.is_empty(), "{missing:?}");
        fs::write(folder.path().join("two.dll"), "broken").unwrap();
        assert!(missing_in(folder.path()).is_err());
    }
}
