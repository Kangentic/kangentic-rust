//! The program under the name `wasm-ld`, as the live command puts it in front of the real one.
//!
//! For a logic edit `dx` 0.7.10 links the page's own crate and every crate that was compiled since it started, whole, and the page
//! then takes all of that in. For an edit in `ui-board` that is 100 MB. This links only the object files that the edit
//! reaches (`crates/port-tools/page-patch`), some 5 of 568, and `dx` takes all else from the page by its name, as it does with the libraries.
//!
//! When it cannot tell what an edit reaches, it links what `dx` asked for. That takes longer, and the page is drawn anew: an open
//! dialog and what is typed in it are gone.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;

use kangentic_page_patch::{EMPTY_MODULE, Files, FirstBuild, PatchError, needed};
use kangentic_shared_domain::missing_file::is_not_found;

use crate::tooling::compiler::{live_folder, pass_on};
use crate::tooling::page_step::{exit_code, say};

/// Holds the path of the real linker.
pub const REAL: &str = "KANGENTIC_LIVE_LINKER";

/// The program's file name while it stands in for it. `dx` knows by this name which kind of words it takes.
pub const NAME: &str = if cfg!(windows) {
    "wasm-ld.exe"
} else {
    "wasm-ld"
};

/// Where `dx` has the words of Cargo's own link written down. It reads them once Cargo has ended.
const WORDS_OF_CARGO: &str = "DX_LINK_ARGS_FILE";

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
        (Wanted::Nothing(file), _) => {
            link_nothing(file, env::var_os(WORDS_OF_CARGO).as_ref().map(Path::new))
        }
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
    let folder = out.parent().and_then(Path::file_name).unwrap_or_default();
    let name = out.file_name().unwrap_or_default().to_string_lossy();
    // `dx` leaves the archive out when it has kept every library out of it. Cargo's own link of example pages has none either.
    let is_page = || {
        words.iter().any(|word| word == WHOLE)
            || (folder != "examples" && beside_the_archive(words) > 0)
    };
    if folder == "deps" {
        Wanted::Nothing(out)
    } else if name.contains("-patch-") {
        Wanted::Patch
    } else if is_page() {
        Wanted::Page
    } else {
        Wanted::Other
    }
}

/// Cargo's own link of the page into `file`. `asked` has its words for `dx`. When they cannot be mended the page is still built.
fn link_nothing(file: &Path, asked: Option<&Path>) -> Option<i32> {
    if let Some(Err(error)) = asked.map(|asked| name_as_cargo(asked, file)) {
        say(&format!(
            "Logic edits may draw the page anew, because its libraries could not be named: {error}"
        ));
    }
    match fs::write(file, EMPTY_MODULE) {
        Ok(()) => Some(0),
        Err(error) => {
            eprintln!("cannot write {}: {error}", file.display());
            None
        }
    }
}

/// Gives each library of the page the path that Cargo has for it, in the words that `dx` reads next.
///
/// Cargo's folder can be a link to another disk. The compiler follows it for some libraries and not for others, and `dx` 0.7.10
/// takes all that do not lie below the checkout for the compiler's own. It keeps those out of the archive of the page. The note
/// of the first build then lacks them, and the linker leaves out what the page does not use yet.
fn name_as_cargo(asked: &Path, out: &Path) -> io::Result<()> {
    let Some(libraries) = out.parent() else {
        return Ok(());
    };
    let words = fs::read_to_string(asked)?;
    let Some(named) = named_as_cargo(&words, libraries) else {
        return Ok(());
    };
    // Before the words, so that a failure leaves no archive that `dx` would take for one of the new words.
    if let Some(folder) = libraries.parent() {
        forget_archives(folder, libraries)?;
    }
    fs::write(asked, named)
}

/// `None` when each has that path already. `libraries` is the folder as Cargo names it, and there is one path on each line.
fn named_as_cargo(words: &str, libraries: &Path) -> Option<String> {
    let named: Vec<String> = words
        .lines()
        .map(|word| in_folder(Path::new(word), libraries).unwrap_or_else(|| word.to_owned()))
        .collect();
    let named = named.join("\n");
    (named != words.lines().collect::<Vec<_>>().join("\n")).then_some(named)
}

/// The path in `libraries` of a library that has another one, when both are the same file.
fn in_folder(library: &Path, libraries: &Path) -> Option<String> {
    let is_library = library.extension().is_some_and(|ending| ending == "rlib");
    if !is_library || library.parent() == Some(libraries) {
        return None;
    }
    let named = libraries.join(library.file_name()?);
    let is_same = fs::canonicalize(&named).ok()? == fs::canonicalize(library).ok()?;
    is_same.then(|| named.display().to_string())
}

/// Removes each archive of `dx` that lacks libraries of the page. `dx` knows an archive again by the names, sizes and times of the
/// libraries and not by their folder, so it would take that one for the new words too.
fn forget_archives(folder: &Path, libraries: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let archive = entry?.path();
        let name = archive.file_name().unwrap_or_default().to_string_lossy();
        let number = name
            .strip_prefix("libdeps-")
            .and_then(|rest| rest.strip_suffix(".a"));
        let Some(number) = number else { continue };
        // What `dx` kept out of it. A list without its archive counts for nothing, so it can stay.
        let is_whole = match fs::read_to_string(folder.join(format!("rlibs-{number}.txt"))) {
            Ok(list) => named_as_cargo(&list, libraries).is_none(),
            // `dx` writes the list once the page is linked, so that build was cut off. Nobody knows what its archive lacks.
            Err(error) if is_not_found(&error) => false,
            Err(error) => return Err(error),
        };
        if !is_whole {
            fs::remove_file(&archive)?;
        }
    }
    Ok(())
}

/// How many of our own crates `dx` names beside its archive.
fn beside_the_archive(words: &[String]) -> usize {
    let libraries = files_in(words, &["rlib"]);
    let names = libraries.iter().filter_map(|file| file.file_name());
    names
        .filter(|name| name.to_string_lossy().starts_with(&format!("lib{OURS}")))
        .count()
}

/// What the log says when `dx` kept crates of ours out of the archive.
fn why_drawn_anew(words: &[String]) -> Option<String> {
    let left_out = beside_the_archive(words);
    (left_out > 0).then(|| {
        format!(
            "Each logic edit draws the page anew, because dx took {left_out} of its crates for libraries of the compiler. Is Cargo's folder outside of the checkout?"
        )
    })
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
    if let Some(why) = why_drawn_anew(words) {
        say(&why);
    }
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
        let without_archive = "one.o away/libkangentic_ui_board-1.rlib -o away/wasm-dev/";
        let page = words(&format!("{without_archive}app.wasm"));
        assert_eq!(wanted(&page), Wanted::Page);
        let example = words(&format!("{without_archive}examples/pages-1.wasm"));
        assert_eq!(wanted(&example), Wanted::Other);
        // Taken for the page, it would replace the note of the first build.
        let without_ours = words("one.o away/libserde-2.rlib -o away/wasm-dev/app.wasm");
        assert_eq!(wanted(&without_ours), Wanted::Other);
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

    /// Cargo's folder of a checkout, which is a link to another place. Its libraries are there.
    struct Linked {
        _home: tempfile::TempDir,
        /// As Cargo names it, and where it is.
        named: PathBuf,
        real: PathBuf,
    }

    fn linked() -> Linked {
        let home = tempfile::tempdir().unwrap();
        let (elsewhere, target) = (home.path().join("other disk"), home.path().join("target"));
        fs::create_dir_all(elsewhere.join("wasm-dev").join("deps")).unwrap();
        #[cfg(windows)]
        junction::create(&elsewhere, &target).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, &target).unwrap();
        let linked = Linked {
            named: target.join("wasm-dev").join("deps"),
            real: elsewhere.join("wasm-dev").join("deps"),
            _home: home,
        };
        for name in [
            "libkangentic_ui_board-1.rlib",
            "libserde-2.rlib",
            "two.rcgu.o",
        ] {
            fs::write(linked.real.join(name), "a crate").unwrap();
        }
        linked
    }

    fn line(folder: &Path, name: &str) -> String {
        folder.join(name).display().to_string()
    }

    /// `dx` keeps a library out of the page's archive when its path is not below the checkout.
    #[test]
    fn a_library_behind_a_link_has_the_path_of_cargo() {
        let linked = linked();
        let compilers = linked.real.with_file_name("libcore-3.rlib");
        fs::write(&compilers, "of the compiler").unwrap();
        // The name of one of ours, and another file.
        let namesake = linked.real.with_file_name("libserde-2.rlib");
        fs::write(&namesake, "another crate").unwrap();
        let (compilers, out) = (
            compilers.display().to_string(),
            linked.named.join("app-1.wasm"),
        );
        let words = |serde: &Path, board: &Path| {
            [
                "one.rcgu.o".to_owned(),
                // Behind the link too, and no library.
                line(&linked.real, "two.rcgu.o"),
                line(serde, "libserde-2.rlib"),
                line(board, "libkangentic_ui_board-1.rlib"),
                // Not there, so nobody knows what it is.
                line(&linked.real, "libgone-4.rlib"),
                compilers.clone(),
                namesake.display().to_string(),
                "-o".to_owned(),
                out.display().to_string(),
            ]
            .join("\n")
        };
        let asked = linked.named.with_file_name("asked");
        fs::write(&asked, words(&linked.named, &linked.real)).unwrap();
        assert_eq!(link_nothing(&out, Some(&asked)), Some(0));
        assert_eq!(fs::read(&out).unwrap(), EMPTY_MODULE);
        let all_as_cargo = words(&linked.named, &linked.named);
        assert_eq!(fs::read_to_string(&asked).unwrap(), all_as_cargo);
        fs::write(&asked, words(&linked.real, &linked.real)).unwrap();
        name_as_cargo(&asked, &out).unwrap();
        assert_eq!(fs::read_to_string(&asked).unwrap(), all_as_cargo);
    }

    #[test]
    fn words_that_cannot_be_mended_stop_no_build() {
        let folder = tempfile::tempdir().unwrap();
        let out = folder.path().join("app-1.wasm");
        for asked in [None, Some(folder.path().join("gone"))] {
            assert_eq!(link_nothing(&out, asked.as_deref()), Some(0));
            assert_eq!(fs::read(&out).unwrap(), EMPTY_MODULE);
            fs::remove_file(&out).unwrap();
        }
        assert_eq!(link_nothing(folder.path(), None), None);
    }

    /// `dx` would take it again, because the names, sizes and times of the libraries are the same.
    #[test]
    fn an_archive_without_a_library_of_the_page_goes() {
        let linked = linked();
        let (folder, out) = (
            linked.named.parent().unwrap(),
            linked.named.join("app-1.wasm"),
        );
        let board = "libkangentic_ui_board-1.rlib";
        let write = |number: &str, kept_out: &str| {
            fs::write(folder.join(format!("rlibs-{number}.txt")), kept_out).unwrap();
            fs::write(folder.join(format!("libdeps-{number}.a")), "").unwrap();
        };
        write("lacks", &line(&linked.real, board));
        // A line end alone is no other path.
        write("whole", "/of the compiler/libcore-3.rlib\r\n");
        // Of a build that was cut off.
        fs::write(folder.join("libdeps-cut.a"), "").unwrap();
        let left = || {
            let files = fs::read_dir(folder).unwrap();
            let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
            let mut names: Vec<String> = names.filter(|name| name.ends_with(".a")).collect();
            names.sort();
            names
        };
        let asked = folder.join("asked");
        fs::write(&asked, line(&linked.named, board)).unwrap();
        name_as_cargo(&asked, &out).unwrap();
        assert_eq!(
            left().len(),
            3,
            "a build without a wrong path takes nothing away"
        );
        fs::write(&asked, line(&linked.real, board)).unwrap();
        name_as_cargo(&asked, &out).unwrap();
        assert_eq!(left(), ["libdeps-whole.a"]);
    }

    /// With the new words `dx` would take the old archive, which is still there.
    #[test]
    fn an_archive_that_stays_leaves_the_words_as_they_were() {
        let linked = linked();
        let folder = linked.named.parent().unwrap();
        // A list that cannot be read.
        fs::create_dir(folder.join("rlibs-1.txt")).unwrap();
        fs::write(folder.join("libdeps-1.a"), "").unwrap();
        let asked = folder.join("asked");
        let words = line(&linked.real, "libkangentic_ui_board-1.rlib");
        fs::write(&asked, &words).unwrap();
        let out = linked.named.join("app-1.wasm");
        assert!(name_as_cargo(&asked, &out).is_err());
        assert_eq!(fs::read_to_string(&asked).unwrap(), words);
        assert_eq!(link_nothing(&out, Some(&asked)), Some(0));
    }

    #[test]
    fn counts_the_crates_that_dx_keeps_out_of_its_archive() {
        let page = "--whole-archive libdeps-1.a --no-whole-archive deps/libkangentic_ui_kit-1.rlib deps/libserde-2.rlib lib/libcore-3.rlib";
        let why = why_drawn_anew(&words(page)).unwrap();
        assert!(why.contains("dx took 1 of its crates"), "{why}");
        let whole = "one.o --whole-archive libdeps-1.a lib/libcore-3.rlib";
        assert_eq!(why_drawn_anew(&words(whole)), None);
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
        let beside = "libkangentic_ui_kit-1.rlib".to_owned();
        let words = vec![archive.display().to_string(), beside];
        assert_eq!(link_and_note(&words, &note, || Some(0)), Some(0));
        assert!(!note.exists());
        fs::write(&archive, "!<arch>\n").unwrap();
        assert_eq!(link_and_note(&words, &note, || Some(1)), Some(1));
        assert!(FirstBuild::read(&note).is_ok());
    }
}
