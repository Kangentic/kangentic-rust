//! Takes the names out of what people install, and keeps them.

use std::env::consts::OS;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{SymbolsError, of_file, unreadable};
use crate::first;
use crate::linker_map::symbol_file;
use crate::list::{Entry, PAGE, Symbols};
use crate::number::{PAGE_START, number_of, pdb_of};
use crate::page::{self, Functions};

/// The file beside the screens that says the number of their page. The build of the program reads it.
const NUMBER_FILE: &str = "page-number.txt";

/// Empties the folder of a build and begins its list.
pub fn begin(folder: &Path, version: &str, commit: Option<&str>) -> Result<(), SymbolsError> {
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(of_file(folder))?;
    }
    fs::create_dir_all(folder).map_err(of_file(folder))?;
    let list = Symbols {
        version: version.to_owned(),
        commit: commit.map(str::to_owned),
        system: OS.to_owned(),
        files: Vec::new(),
    };
    list.write(folder)
}

/// Keeps the names of a program or a page in the folder. `shipped` gets the program without them.
///
/// The program itself stays whole, because Cargo hands out the same one when it is asked again.
pub fn take(program: &Path, folder: &Path, shipped: Option<&Path>) -> Result<(), SymbolsError> {
    let mut list = Symbols::read(folder)?;
    let entry = if program.extension().is_some_and(|end| end == "wasm") {
        keep_page(program, folder)?
    } else {
        keep_program(program, folder, shipped)?
    };
    println!("The names of {} are kept: {}", entry.name, entry.number);
    list.put(entry);
    list.write(folder)
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn keep_page(page: &Path, folder: &Path) -> Result<Entry, SymbolsError> {
    let kept = format!("{PAGE}.wasm");
    let to = folder.join(&kept);
    fs::copy(page, &to).map_err(of_file(page))?;
    Ok(Entry {
        name: PAGE.to_owned(),
        program: kept.clone(),
        names: kept,
        number: number_of(&to)?,
    })
}

fn keep_program(
    program: &Path,
    folder: &Path,
    shipped: Option<&Path>,
) -> Result<Entry, SymbolsError> {
    let file = name_of(program);
    let name = program
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let kept = folder.join(&file);
    let names = match OS {
        "windows" => {
            fs::copy(program, &kept).map_err(of_file(program))?;
            let names = pdb_of(program)?;
            let map = program.with_extension("map");
            if map.is_file() {
                keep_functions(program, &map, folder, &names)?
            } else {
                let built = program.with_file_name(&names);
                fs::copy(&built, folder.join(&names)).map_err(of_file(&built))?;
                names
            }
        }
        "macos" => {
            // Cargo has it made while the parts of the program are still there.
            let whole = format!("{file}.dSYM");
            let inside = format!("{whole}/Contents/Resources/DWARF");
            let built = program
                .with_file_name(&whole)
                .join("Contents/Resources/DWARF");
            // Without debug info there is none. The program itself still names its functions.
            let names = if built.is_dir() {
                first_file(&built).map_err(of_file(&built))?
            } else {
                program.to_path_buf()
            };
            fs::create_dir_all(folder.join(&inside)).map_err(of_file(folder))?;
            let to = format!("{inside}/{file}");
            fs::copy(&names, folder.join(&to)).map_err(of_file(&names))?;
            run(
                "strip",
                &[
                    "-S".as_ref(),
                    "-o".as_ref(),
                    kept.as_os_str(),
                    program.as_os_str(),
                ],
            )?;
            to
        }
        _ => {
            let names = format!("{file}.debug");
            let to = folder.join(&names);
            run(
                "objcopy",
                &[
                    "--only-keep-debug".as_ref(),
                    program.as_os_str(),
                    to.as_os_str(),
                ],
            )?;
            run(
                "objcopy",
                &[
                    "--strip-debug".as_ref(),
                    program.as_os_str(),
                    kept.as_os_str(),
                ],
            )?;
            names
        }
    };
    if let Some(shipped) = shipped {
        // Never into the file that is there: Cargo's own copy can be the same one.
        let beside = shipped.with_extension("without-names");
        fs::copy(&kept, &beside).map_err(of_file(&kept))?;
        fs::rename(&beside, shipped).map_err(of_file(shipped))?;
    }
    Ok(Entry {
        name,
        program: file,
        names,
        number: number_of(&kept)?,
    })
}

/// Makes a symbol file of the linker's list, in place of a PDB that has no names in it.
fn keep_functions(
    program: &Path,
    map: &Path,
    folder: &Path,
    pdb: &str,
) -> Result<String, SymbolsError> {
    let data = fs::read(program).map_err(of_file(program))?;
    // A name of a library can be in any alphabet.
    let listed = fs::read(map).map_err(of_file(map))?;
    let listed = String::from_utf8_lossy(&listed);
    let file = symbol_file(&listed, &data, &number_of(program)?, pdb)
        .map_err(|why| unreadable(map, why))?;
    let names = Path::new(pdb).with_extension("sym");
    let to = folder.join(&names);
    fs::write(&to, file).map_err(of_file(&to))?;
    Ok(names.to_string_lossy().into_owned())
}

fn first_file(folder: &Path) -> io::Result<PathBuf> {
    let entry = fs::read_dir(folder)?.next().transpose()?;
    entry
        .map(|entry| entry.path())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "it is empty"))
}

fn run(program: &str, arguments: &[&OsStr]) -> Result<(), SymbolsError> {
    let ended = Command::new(program)
        .args(arguments)
        .status()
        .map_err(of_file(Path::new(program)))?;
    if ended.success() {
        return Ok(());
    }
    Err(SymbolsError::ToolFailed {
        program: program.to_owned(),
        code: ended.code(),
    })
}

/// Takes the names out of the page in a folder of screens, and keeps the page with them in `names`, under its number.
/// The two have one number, and their code is the same to the byte. Neither names `home`, the folder of whoever built it.
/// Both have the note of [`first`] for the functions on the list in the file `first_functions`.
pub fn divide_page(
    screens: &Path,
    names: &Path,
    home: &Path,
    first_functions: &Path,
) -> Result<String, SymbolsError> {
    let mut pages = Vec::new();
    find_pages(screens, &mut pages).map_err(of_file(screens))?;
    let [path] = &pages[..] else {
        let why = format!("it has {} pages of wasm in place of one", pages.len());
        return Err(unreadable(screens, why));
    };
    let mut whole = fs::read(path).map_err(of_file(path))?;
    page::blank_folder(&mut whole, &home.to_string_lossy());
    let list = fs::read_to_string(first_functions).map_err(of_file(first_functions))?;
    let noted =
        first::note(&whole, &list).ok_or_else(|| unreadable(path, "it is no page of wasm"))?;
    println!(
        "{} functions are compiled ahead. The page has {} of the {} names on the list.",
        noted.functions, noted.found, noted.lines
    );
    if !noted.is_of_this_page() {
        let why = "it is of another page. Record it again: node scripts/port-first-functions.mjs";
        return Err(unreadable(first_functions, why));
    }
    let page =
        page::divide(&noted.page).ok_or_else(|| unreadable(path, "it is no page with names"))?;
    fs::create_dir_all(names).map_err(of_file(names))?;
    let kept = names.join(format!("{}.wasm", page.number));
    fs::write(&kept, &page.with_names).map_err(of_file(&kept))?;
    fs::write(path, &page.shipped).map_err(of_file(path))?;
    let told = screens.join(NUMBER_FILE);
    fs::write(&told, &page.number).map_err(of_file(&told))?;
    println!(
        "The page has {} bytes, and {} with its names. Its number is {}.",
        page.shipped.len(),
        page.with_names.len(),
        page.number
    );
    Ok(page.number)
}

/// Writes the list of the first functions. `numbers` is a file with a JSON list of their numbers in this page.
pub fn list_first(page: &Path, numbers: &Path, list: &Path) -> Result<(), SymbolsError> {
    let whole = fs::read(page).map_err(of_file(page))?;
    let functions = Functions::read(&whole).map_err(|error| unreadable(page, error))?;
    let text = fs::read_to_string(numbers).map_err(of_file(numbers))?;
    let wanted: Vec<u32> =
        serde_json::from_str(&text).map_err(|error| unreadable(numbers, error))?;
    let lines = first::list(&functions, &wanted);
    if lines.is_empty() {
        return Err(unreadable(
            page,
            "it has a name for none of these functions",
        ));
    }
    println!(
        "{} functions with {} names",
        wanted.len(),
        lines.lines().count()
    );
    fs::write(list, lines).map_err(of_file(list))
}

fn find_pages(folder: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            find_pages(&path, found)?;
        } else if path.extension().is_some_and(|end| end == "wasm")
            && fs::read(&path)?.starts_with(PAGE_START)
        {
            found.push(path);
        }
    }
    Ok(())
}
