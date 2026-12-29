//! The program under the name `wasm-ld`, as the live command puts it in front of the real one.
//!
//! For a logic edit `dx` 0.7.10 links the page's own crate and every crate that was compiled since it started, whole, and the page
//! then takes all of that in. For an edit in `ui-board` that is 100 MB. This links only the object files that the edit
//! reaches (`crates/port-tools/page-patch`), some 5 of 568, and `dx` takes all else from the page by its name, as it does with the libraries.
//!
//! When it cannot tell what an edit reaches, it links what `dx` asked for. That takes longer and shows the same.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;

use kangentic_page_patch::{EMPTY_MODULE, Files, FirstBuild, PatchError, needed};

use crate::compiler::{live_folder, pass_on};
use crate::page_step::{exit_code, say};

/// Holds the path of the real linker.
pub const REAL: &str = "KANGENTIC_LIVE_LINKER";

/// The program's file name while it stands in for it. `dx` knows by this name which kind of words it takes.
pub const NAME: &str = if cfg!(windows) {
    "wasm-ld.exe"
} else {
    "wasm-ld"
};

/// In the live folder. What the first build of the page is made of.
const FIRST_BUILD: &str = "first-build";

/// How the object files of our own crates begin. An edit is never in a library.
const OURS: &str = "kangentic";

/// Before a file whose objects all go into the page.
const WHOLE: &str = "--whole-archive";
const EXPORT: &str = "--export";

pub fn is_called_as_linker() -> bool {
    env::var_os(REAL).is_some() && env::current_exe().is_ok_and(|program| program.ends_with(NAME))
}

pub fn link_page() -> ExitCode {
    let arguments: Vec<OsString> = env::args_os().skip(1).collect();
    let real = PathBuf::from(env::var_os(REAL).unwrap_or_default());
    let words = words_in(&arguments);
    let code = match (wanted(&words), live_folder()) {
        (Wanted::Nothing(file), _) => match fs::write(file, EMPTY_MODULE) {
            Ok(()) => Some(0),
            Err(error) => {
                eprintln!("cannot write {}: {error}", file.display());
                None
            }
        },
        (Wanted::Page, Some(folder)) => link_and_note(&words, &folder.join(FIRST_BUILD), || {
            pass_on(&real, &arguments)
        }),
        (Wanted::Patch, Some(folder)) => match link_small(&words, &folder, &real) {
            Ok(Some(0)) => Some(0),
            Ok(_) => pass_on(&real, &arguments),
            Err(error) => {
                say(&format!(
                    "This edit takes longer, because its patch has all crates in it: {error}"
                ));
                pass_on(&real, &arguments)
            }
        },
        _ => pass_on(&real, &arguments),
    };
    exit_code(code)
}

#[derive(Debug, PartialEq, Eq)]
enum Wanted<'a> {
    /// Cargo's own build of the page. `dx` links the page itself after it, and needs only a file to be there.
    Nothing(&'a Path),
    /// The page with all of its crates.
    Page,
    Patch,
    Other,
}

fn wanted(words: &[String]) -> Wanted<'_> {
    let out = words
        .iter()
        .position(|word| word == "-o")
        .and_then(|at| words.get(at + 1));
    let Some(out) = out.map(Path::new) else {
        return Wanted::Other;
    };
    let is_compilers = out
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|folder| folder == "deps");
    let name = out.file_name().unwrap_or_default().to_string_lossy();
    if is_compilers {
        Wanted::Nothing(out)
    } else if name.contains("-patch-") {
        Wanted::Patch
    } else if words.iter().any(|word| word == WHOLE) {
        Wanted::Page
    } else {
        Wanted::Other
    }
}

/// The words themselves, or those in the file that they name. `dx` puts each in quotes there, and the compiler each on a line.
fn words_in(arguments: &[OsString]) -> Vec<String> {
    let mut words = Vec::new();
    for argument in arguments {
        let argument = argument.to_string_lossy();
        let listed = argument
            .strip_prefix('@')
            .and_then(|file| fs::read_to_string(file).ok());
        match listed {
            Some(text) if text.starts_with('"') => {
                words.extend(text.split('"').skip(1).step_by(2).map(str::to_owned));
            }
            Some(text) => words.extend(text.lines().map(str::to_owned)),
            None => words.push(argument.into_owned()),
        }
    }
    words
}

/// The object files and archives among the words. Those of the compiler's own libraries are no part of an edit.
fn files_in(words: &[String], endings: &[&str]) -> Vec<PathBuf> {
    let is_one = |file: &&Path| {
        let ending = file.extension().unwrap_or_default();
        endings.iter().any(|one| ending == *one)
    };
    words
        .iter()
        .map(Path::new)
        .filter(is_one)
        .map(Path::to_owned)
        .collect()
}

/// Links the page, and meanwhile writes down what is in it. Without the note every patch has all crates in it, so a failure is
/// said and stops nothing.
fn link_and_note(
    words: &[String],
    note: &Path,
    whole: impl FnOnce() -> Option<i32>,
) -> Option<i32> {
    // That of an earlier page would take what is old for unchanged. Mostly there is none, and a disk that does not let go
    // of it refuses the new one below too, which is said.
    let _ = fs::remove_file(note);
    let written = |words: &[String]| -> Result<(), PatchError> {
        let files = Files::read(&files_in(words, &["a", "o"]), |name| name.starts_with(OURS))?;
        FirstBuild::of(&files)?
            .write(note)
            .map_err(|source| PatchError::Read {
                file: note.to_owned(),
                source,
            })
    };
    thread::scope(|threads| {
        // The object files of the page's own crate are gone when `dx` hears of the end.
        let noting = threads.spawn(|| written(words));
        let code = whole();
        if let Ok(Err(error)) = noting.join() {
            say(&format!(
                "Each logic edit takes longer, because the page could not be written down: {error}"
            ));
        }
        code
    })
}

/// Links only what the edits need. `None` when there is nothing to tell that from.
fn link_small(words: &[String], folder: &Path, real: &Path) -> Result<Option<i32>, PatchError> {
    let failed = |file: &Path| {
        let file = file.to_owned();
        move |source| PatchError::Read { file, source }
    };
    let note = folder.join(FIRST_BUILD);
    let first = FirstBuild::read(&note).map_err(failed(&note))?;
    let files = Files::read(&files_in(words, &["o", "rlib"]), |_| true)?;
    let needed = needed(&files, &first)?;
    // `dx` refuses a patch that puts nothing in the table of functions.
    if needed.kept.is_empty() {
        return Ok(None);
    }
    say(&format!(
        "A patch of {} of {} object files, because {} functions or texts are not those of the page.",
        needed.objects.len(),
        files.len(),
        needed.changed,
    ));
    // `dx` can begin the next patch while this one is linked.
    let own = folder.join(format!("patch-{}", std::process::id()));
    fs::create_dir_all(&own).map_err(failed(&own))?;
    let mut objects = Vec::new();
    for object in &needed.objects {
        let file = own.join(format!("{object}.o"));
        fs::write(&file, files.bytes(*object)).map_err(failed(&file))?;
        objects.push(file.display().to_string());
    }
    let list = own.join("words");
    let text = small_words(words, objects, needed.kept);
    fs::write(&list, text).map_err(failed(&list))?;
    let code = pass_on(real, &[format!("@{}", list.display())]);
    // The patch is linked by now, so a folder that stays only takes room.
    let _ = fs::remove_dir_all(&own);
    Ok(code)
}

/// The words of `dx` with these objects in place of its own, and with what the linker has to keep of them.
fn small_words(
    words: &[String],
    objects: Vec<String>,
    kept: impl IntoIterator<Item = String>,
) -> String {
    let mut all = objects;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if word == EXPORT {
            words.next();
        } else if files_in(std::slice::from_ref(word), &["o", "rlib"]).is_empty()
            && word != "--verbose"
        {
            all.push(word.clone());
        }
    }
    all.extend(
        kept.into_iter()
            .map(|name| format!("--export-if-defined={name}")),
    );
    all.iter().map(|word| format!("\"{word}\"\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn tells_the_page_from_a_patch_and_from_the_build_before_it() {
        let page = words(
            "one.o --whole-archive target/wasm-dev/libdeps-1.a --no-whole-archive -o target/wasm-dev/app.wasm",
        );
        assert_eq!(wanted(&page), Wanted::Page);
        let patch = words("one.o board.rlib --pie -o target/wasm-dev/libapp-patch-17.wasm");
        assert_eq!(wanted(&patch), Wanted::Patch);
        let before = words("one.o board.rlib -o target/wasm-dev/deps/app-1.wasm");
        assert_eq!(
            wanted(&before),
            Wanted::Nothing(Path::new("target/wasm-dev/deps/app-1.wasm"))
        );
        assert_eq!(wanted(&words("--version")), Wanted::Other);
    }

    #[test]
    fn reads_the_words_from_a_file_in_both_forms() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("words");
        let named = [OsString::from(format!("@{}", file.display()))];
        for text in [
            "\"C:\\my folder\\one.o\" \"-o\" \"app.wasm\"",
            "C:\\my folder\\one.o\n-o\napp.wasm",
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(words_in(&named), ["C:\\my folder\\one.o", "-o", "app.wasm"]);
        }
        assert_eq!(
            words_in(&["-o".into(), "app.wasm".into()]),
            ["-o", "app.wasm"]
        );
    }

    #[test]
    fn a_small_patch_keeps_the_words_and_changes_the_files() {
        let asked = words(
            "tip.o board.rlib --verbose --pie --export main --export other -o app-patch-1.wasm",
        );
        let small = small_words(&asked, vec!["own/3.o".to_owned()], ["try_call".to_owned()]);
        assert_eq!(
            small,
            "\"own/3.o\"\n\"--pie\"\n\"-o\"\n\"app-patch-1.wasm\"\n\"--export-if-defined=try_call\"\n"
        );
    }

    #[test]
    fn a_page_that_cannot_be_written_down_is_linked_all_the_same() {
        let folder = tempfile::tempdir().unwrap();
        let note = folder.path().join(FIRST_BUILD);
        fs::write(&note, "of an earlier page").unwrap();
        let archive = folder.path().join("libdeps.a");
        fs::write(&archive, "no archive").unwrap();
        let words = vec![archive.display().to_string()];
        assert_eq!(link_and_note(&words, &note, || Some(0)), Some(0));
        assert!(!note.exists());
        fs::write(&archive, "!<arch>\n").unwrap();
        assert_eq!(link_and_note(&words, &note, || Some(1)), Some(1));
        assert!(FirstBuild::read(&note).is_ok());
    }
}
