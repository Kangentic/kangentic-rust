//! The program that a preview starts with: the last one of this worktree, or the closest one of another.
//!
//! `scripts/port-preview.mjs` starts one of the shelf (`shelf.rs`) in place of `cargo run`, which takes 5 s to find that nothing has
//! changed, and 7 minutes in a new worktree. That one looks here which is the right one for the worktree. It has the
//! programs beside the app with it, because in a new worktree Cargo has made none yet.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use kangentic_core::build_of;
use kangentic_program::ProgramError;
use kangentic_run_guard::RunGuard;

use super::core_updates::named_in;
use super::kept_page::{Contents, Found, MadeFrom, Part, parts_of, put};
use super::shelf::Shelf;
use crate::error::AppError;
use crate::place::{Place, folder_in, original_program};
use crate::shipped::{BROWSER_POINTER, VIEWER_FOLDER};
use crate::tooling::live::{FOLDER, beside, browser, tools_of_program};

/// Where Cargo says what the page that shows an artifact is made from.
const VIEWER_LIST: &str = "build-page.d";

/// Beside the data folders of the checkouts. `scripts/port-preview.mjs` looks there too.
const SHARED: &str = "ready";

pub const PROGRAM: &str = if cfg!(windows) {
    "kangentic-app.exe"
} else {
    "kangentic-app"
};

/// The shelf of one kind of thing.
pub fn shelf_of(
    place: &Place,
    kind: &str,
    own: PathBuf,
    needs: &'static str,
) -> Result<Shelf, AppError> {
    let failed = || AppError::io("cannot use the folder that the previews share");
    // Beside the tools, which every checkout has in common, because the data can be in a folder that somebody named.
    let port = place.tools_dir.parent().ok_or(ProgramError::NoCheckout)?;
    let shared = folder_in(&RunGuard::new(&port.join(SHARED))?, kind).map_err(failed())?;
    Ok(Shelf::new(own, shared, needs))
}

fn shelf(place: &Place) -> Result<Shelf, AppError> {
    let own = folder_in(&RunGuard::new(&place.data_dir)?, FOLDER);
    let own = own.map_err(AppError::io("cannot use the live folder"))?;
    shelf_of(place, "programs", own.join("kept-program"), PROGRAM)
}

/// The best one for this worktree.
pub fn best(place: &Place) -> Result<Option<Found>, AppError> {
    let checkout = place.checkout()?;
    Ok(shelf(place)?.best(checkout, &tools_of_program(checkout)?))
}

/// Keeps the program that Cargo has written, by a build that began at `since` and wrote `newest`, and says what it is made from.
/// `None` when a source was saved after that, or another command has written the program. The page that shows an artifact comes
/// with it, when there is a finished one and that was begun at `viewer`.
pub fn keep_built(
    place: &Place,
    newest: &str,
    since: SystemTime,
    viewer: Option<SystemTime>,
) -> Result<Option<MadeFrom>, AppError> {
    let failed = || AppError::io("cannot keep the program for the next preview");
    let checkout = place.checkout()?;
    let app = original_program().map_err(failed())?;
    let programs: Vec<PathBuf> = std::iter::once(app.clone()).chain(beside(&app)).collect();
    let mut sources: Vec<PathBuf> = programs
        .iter()
        .flat_map(|program| named_in(&program.with_extension("d")))
        .collect();
    if sources.is_empty() {
        return Ok(None);
    }
    sources.extend(browser::sources(checkout, &app));
    let mut contents = Contents::of(checkout);
    let of_viewer = sources_of_viewer(&app);
    let is_right = |since: &SystemTime| {
        let made_from = MadeFrom::read(&mut contents, &of_viewer, "");
        !of_viewer.is_empty() && !made_from.changed_since(checkout, *since)
    };
    let has_viewer = viewer.as_ref().is_some_and(is_right);
    sources.extend(of_viewer);
    let made_from = MadeFrom::read(
        &mut Contents::of(checkout),
        &sources,
        &tools_of_program(checkout)?,
    )
    .with_code(checkout);
    if made_from.changed_since(checkout, since) {
        return Ok(None);
    }
    // Another command can have built it with other features.
    if build_of(&app).map_err(failed())? != newest {
        return Ok(None);
    }
    let mut parts: Vec<Part> = programs
        .iter()
        .filter_map(|program| {
            Some(Part {
                from: program.clone(),
                name: program.file_name()?.into(),
                // The linker writes into it.
                is_final: false,
            })
        })
        .collect();
    let pointer = app.with_file_name(BROWSER_POINTER);
    if pointer.is_file() {
        parts.push(Part {
            from: pointer,
            name: BROWSER_POINTER.into(),
            // Written once more with each build.
            is_final: false,
        });
    }
    if has_viewer {
        let viewer = parts_of(&app.with_file_name(VIEWER_FOLDER), |_| false).map_err(failed())?;
        parts.extend(viewer.into_iter().map(|part| Part {
            name: Path::new(VIEWER_FOLDER).join(part.name),
            ..part
        }));
    }
    let shelf = shelf(place)?;
    shelf.keep(newest, &parts, &made_from).map_err(failed())?;
    // Another build can have written it meanwhile.
    let is_whole = build_of(&app).is_ok_and(|now| now == newest);
    if !is_whole {
        shelf.forget(newest);
    }
    Ok(is_whole.then_some(made_from))
}

/// Without what the build itself wrote beside the programs.
fn sources_of_viewer(app: &Path) -> Vec<PathBuf> {
    let written = app.parent().unwrap_or(app);
    named_in(&app.with_file_name("examples").join(VIEWER_LIST))
        .filter(|source| !source.starts_with(written))
        .collect()
}

/// Whether nothing of the page that shows an artifact was saved since then. It looks at the times alone, which takes no time.
pub fn is_viewer_from(since: SystemTime) -> bool {
    original_program().is_ok_and(|app| {
        let sources = sources_of_viewer(&app);
        !sources.is_empty() && are_older(&sources, since)
    })
}

fn are_older(files: &[PathBuf], than: SystemTime) -> bool {
    let is_older = |file: &PathBuf| {
        let saved = file.metadata().and_then(|about| about.modified());
        saved.is_ok_and(|saved| saved < than)
    };
    files.iter().all(is_older)
}

/// Whether the page that shows an artifact came with it, and is the right one too.
pub fn has_right_viewer(found: &Found) -> bool {
    found.is_exact() && found.folder.join(VIEWER_FOLDER).is_dir()
}

/// Gives the app what it looks for beside itself, where Cargo would write it to: all that is missing. With the right program
/// also what is another one there, because that is from older sources.
pub fn put_beside(found: &Found, app: &Path) -> io::Result<()> {
    let is_missing = |part: &Part| {
        let there = app.with_file_name(&part.name);
        let is_other = || build_of(&there).ok() != build_of(&part.from).ok();
        !there.exists() || (found.is_exact() && is_other())
    };
    let parts = parts_of(&found.folder, |_| false)?;
    let parts: Vec<Part> = parts
        .into_iter()
        .filter(|part| part.name != Path::new(PROGRAM))
        .filter(is_missing)
        .collect();
    match app.parent() {
        Some(folder) => put(&parts, folder),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_file_that_was_saved_or_is_gone_is_not_older() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("one.rs");
        fs::write(&file, "one").unwrap();
        let saved = file.metadata().unwrap().modified().unwrap();
        let second = std::time::Duration::from_secs(1);
        let files = [file];
        assert!(are_older(&files, saved + second));
        assert!(!are_older(&files, saved - second));
        fs::remove_file(&files[0]).unwrap();
        assert!(!are_older(&files, saved + second));
    }

    #[test]
    fn what_stands_beside_the_app_comes_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let file = folder.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        let read = |name: &str| fs::read_to_string(folder.path().join(name)).ok();
        write(&format!("kept/{PROGRAM}"), "the app");
        write("kept/hook", "the hook");
        write("kept/artifact-viewer/index.html", "the viewer");
        let found = |differs: &[&str]| Found {
            id: "a".to_owned(),
            folder: folder.path().join("kept"),
            made_from: MadeFrom::read(&mut Contents::of(folder.path()), &[], ""),
            differs: differs.iter().map(|name| (*name).to_owned()).collect(),
        };
        let app = folder.path().join("debug").join(PROGRAM);
        put_beside(&found(&["one.rs"]), &app).unwrap();
        assert_eq!(read("debug/hook").as_deref(), Some("the hook"));
        assert_eq!(
            read("debug/artifact-viewer/index.html").as_deref(),
            Some("the viewer")
        );
        assert!(!app.exists(), "that one is Cargo's to write");
        write("debug/hook", "one that was built here");
        put_beside(&found(&["one.rs"]), &app).unwrap();
        assert_eq!(
            read("debug/hook").as_deref(),
            Some("one that was built here")
        );
        put_beside(&found(&[]), &app).unwrap();
        assert_eq!(read("debug/hook").as_deref(), Some("the hook"));
    }
}
