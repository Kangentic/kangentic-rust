//! Unpacks a downloaded deb into the home folder, without root and without a package manager.
//!
//! A system with rpm takes the deb too. `dpkg-deb` reads it where there is one, and else `tar` with `xz`, which every system has.
//! The folder of a version gets its name in one rename, after the app in it was tried. So a folder with that name is always whole.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_domain::release::compare_versions;
use kangentic_startup::updater::Unpacked;
use thiserror::Error;

use super::base::{Manifest, needs_glibc};
use super::install::{UNFINISHED, remove_unfinished};
use super::record::Base;
use crate::fault::Fault;
use crate::install::Programs;

/// An unpack takes some seconds. After this it is stuck.
const UNPACKS_WITHIN: Duration = Duration::from_secs(5 * 60);
const ANSWERS_WITHIN: Duration = Duration::from_secs(15);

/// The free space that an unpack asks for, in sizes of the deb: the app, and a copy of what is in the deb for `tar`. It is asked
/// first, because a full disk is tried again at every check, and each try would fill it.
const FREE_SPACE: u64 = 5;

/// A small program beside the app's own. It prints its version and ends, in this release and in every later one, because the
/// release that runs asks this of the one that it unpacks. The app itself would open.
pub const ANSWERS: &str = "agent-hook";

/// Chromium stops when it finds this file and it is not root's. Without it the one of the package is used.
const HELPER: [&str; 2] = ["chromium", "chrome-sandbox"];

const MAGIC: &[u8; 8] = b"!<arch>\n";
const HEADER_LENGTH: usize = 60;
const DATA: &str = "data.tar.xz";

/// Why a version is not unpacked.
#[derive(Debug, Error)]
pub enum UnpackError {
    #[error("Not enough free disk space to unpack the update")]
    DiskFull,
    #[error("The update package is not an ar archive")]
    NoArchive,
    #[error("The update package has a damaged ar header")]
    DamagedHeader,
    #[error("The update package holds no data.tar.xz")]
    NoData,
    #[error("The update package holds another version than its feed names")]
    OtherVersion,
    #[error("The update package holds no program that can start")]
    NoProgram,
    /// It took too long, or somebody ended it.
    #[error("{0} was cut off")]
    CutOff(String),
    /// What it printed says whether the disk is full.
    #[error("{name} exited with code {code}: {errors}")]
    Failed {
        name: String,
        code: i32,
        errors: String,
    },
    #[error("{doing}: {error}")]
    Io {
        doing: &'static str,
        error: io::Error,
    },
    /// The version is there, and the record of the versions does not name it.
    #[error(transparent)]
    Unlisted(Fault),
}

impl UnpackError {
    fn io(doing: &'static str) -> impl Fn(io::Error) -> Self {
        move |error| Self::Io { doing, error }
    }

    /// As the updater takes it.
    pub(super) fn caught(&self) -> Caught {
        let fault = match self {
            Self::DiskFull => Fault::coded("ENOSPC", self.to_string()),
            Self::Io { doing, error } => Fault::of_system(doing, error),
            Self::Unlisted(fault) => fault.clone(),
            _ => Fault::new(self.to_string()),
        };
        let exit_code = match self {
            Self::Failed { code, .. } => Some((*code).into()),
            _ => None,
        };
        let facts = Facts {
            killed: matches!(self, Self::CutOff(_)).then_some(true),
            exit_code,
            ..fault.caught().facts().clone()
        };
        Caught::new(facts, None)
    }
}

/// Unpacks `deb` as `version`, for `base` to start. What is not finished never outlives a call.
pub(super) fn unpack(
    programs: &dyn Programs,
    root: &Path,
    version: &str,
    deb: &Path,
    base: &Base,
) -> Result<Unpacked, UnpackError> {
    let cannot = UnpackError::io("Cannot make a folder for the version");
    fs::create_dir_all(root).map_err(&cannot)?;
    remove_unfinished(root).map_err(UnpackError::io("Cannot remove what was cut off"))?;
    let size = fs::metadata(deb).map_err(UnpackError::io("Cannot read the update package"))?;
    // One that cannot say how full it is gets the unpack, which finds out itself.
    let is_full = |free: u64| free < size.len().saturating_mul(FREE_SPACE);
    if programs.free_space(root).is_some_and(is_full) {
        return Err(UnpackError::DiskFull);
    }
    let unfinished = root.join(format!("{UNFINISHED}{version}"));
    fs::create_dir(&unfinished).map_err(cannot)?;
    let unpacked = put_in_place(programs, root, version, deb, base, &unfinished);
    if let Err(error) = fs::remove_dir_all(&unfinished) {
        // The next unpack removes it, and so does the next look for old versions.
        tracing::warn!("[UPDATER] A folder of an unpack stays: {error}");
    }
    unpacked
}

fn put_in_place(
    programs: &dyn Programs,
    root: &Path,
    version: &str,
    deb: &Path,
    base: &Base,
    unfinished: &Path,
) -> Result<Unpacked, UnpackError> {
    extract(programs, deb, unfinished)?;
    let (folder, name) = place_of(base).ok_or(UnpackError::NoProgram)?;
    let app = unfinished.join(folder);
    // Before the question for a newer package: that one would ask for the password, and then refuse this system.
    if let Some((needs, has)) = needs_glibc(&app).zip(programs.glibc())
        && compare_versions(&has, &needs).is_lt()
    {
        tracing::warn!("[UPDATER] {version} needs glibc {needs}, and this system has {has}");
        return Ok(Unpacked::UnsupportedSystem);
    }
    let Some(manifest) = Manifest::read(&app).filter(|new| new.revision <= base.revision) else {
        return Ok(Unpacked::NeedsPackage);
    };
    if manifest.version != version {
        return Err(UnpackError::OtherVersion);
    }
    let [inside, helper] = HELPER;
    remove_if_there(&app.join(inside).join(helper))
        .map_err(UnpackError::io("Cannot remove the helper of the browser"))?;
    if !programs.can_start(&app.join(name)) {
        return Err(UnpackError::NoProgram);
    }
    // A home folder that lets no program start fails here, and not at the next start of the app.
    let answers = app.join(ANSWERS);
    let asked = ["--version".to_owned()];
    run(
        programs,
        &answers.to_string_lossy(),
        &asked,
        ANSWERS_WITHIN,
        "Cannot start a program of the version",
    )?;
    let target = root.join(version);
    let put = || {
        if target.exists() {
            fs::remove_dir_all(&target)?;
        }
        fs::rename(&app, &target)
    };
    put().map_err(UnpackError::io("Cannot put the version in its place"))?;
    Ok(Unpacked::Ready)
}

/// The folder of the app in a package, and the name of its program. Every package of this app has the same as the installed one.
fn place_of(base: &Base) -> Option<(PathBuf, &OsStr)> {
    let program = Path::new(&base.program);
    let folders = program.parent()?.components();
    let folder = folders.filter(|part| matches!(part, Component::Normal(_)));
    Some((folder.collect(), program.file_name()?))
}

fn remove_if_there(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if !is_not_found(&error) => Err(error),
        _ => Ok(()),
    }
}

fn extract(programs: &dyn Programs, deb: &Path, target: &Path) -> Result<(), UnpackError> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let words = ["-x".to_owned(), text(deb), text(target)];
    if programs.has("dpkg-deb") {
        let doing = "Cannot start dpkg-deb";
        return run(programs, "dpkg-deb", &words, UNPACKS_WITHIN, doing);
    }
    let data = target.join(DATA);
    copy_data(deb, &data)?;
    let words = [
        "-xJf".to_owned(),
        text(&data),
        "-C".to_owned(),
        text(target),
    ];
    run(programs, "tar", &words, UNPACKS_WITHIN, "Cannot start tar")
}

fn run(
    programs: &dyn Programs,
    name: &str,
    arguments: &[String],
    limit: Duration,
    doing: &'static str,
) -> Result<(), UnpackError> {
    // Without the folder, which has the name of the user.
    let short = Path::new(name).file_name().unwrap_or_default();
    let short = || short.to_string_lossy().into_owned();
    let ended = match programs.run_within(name, arguments, limit) {
        Err(error) if error.kind() == io::ErrorKind::TimedOut => {
            return Err(UnpackError::CutOff(short()));
        }
        ended => ended.map_err(UnpackError::io(doing))?,
    };
    match ended.code {
        Some(0) => Ok(()),
        Some(code) => Err(UnpackError::Failed {
            name: short(),
            code,
            errors: ended.errors.trim().to_owned(),
        }),
        None => Err(UnpackError::CutOff(short())),
    }
}

/// Copies the files of the app out of the deb, which is an archive of `ar` with a few members.
fn copy_data(deb: &Path, target: &Path) -> Result<(), UnpackError> {
    let cannot_read = UnpackError::io("Cannot read the update package");
    let mut deb = File::open(deb).map_err(&cannot_read)?;
    let size = find_data(&mut deb, &cannot_read)?;
    let mut target = File::create(target).map_err(UnpackError::io("Cannot write the files"))?;
    let copied = io::copy(&mut deb.take(size), &mut target)
        .map_err(UnpackError::io("Cannot write the files"))?;
    if copied == size {
        Ok(())
    } else {
        Err(UnpackError::DamagedHeader)
    }
}

/// Leaves the file where the member begins, and answers its size.
fn find_data(
    deb: &mut (impl Read + Seek),
    cannot_read: impl Fn(io::Error) -> UnpackError,
) -> Result<u64, UnpackError> {
    let mut magic = [0; MAGIC.len()];
    if !is_filled(deb, &mut magic).map_err(&cannot_read)? || &magic != MAGIC {
        return Err(UnpackError::NoArchive);
    }
    let mut header = [0; HEADER_LENGTH];
    while is_filled(deb, &mut header).map_err(&cannot_read)? {
        let text = |from: usize, to: usize| String::from_utf8_lossy(&header[from..to]);
        let name = text(0, 16);
        let name = name.trim_end();
        let size = text(48, 58).trim_end().parse::<u32>();
        let size = size.map_err(|_| UnpackError::DamagedHeader)?;
        if name.strip_suffix('/').unwrap_or(name) == DATA && size > 0 {
            return Ok(size.into());
        }
        // A member begins at an even place.
        let next = i64::from(size) + i64::from(size % 2);
        deb.seek(SeekFrom::Current(next)).map_err(&cannot_read)?;
    }
    Err(UnpackError::NoData)
}

/// Whether there was enough to fill it.
fn is_filled(file: &mut impl Read, bytes: &mut [u8]) -> io::Result<bool> {
    match file.read_exact(bytes) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        read => read.map(|()| true),
    }
}

#[cfg(test)]
mod tests;
