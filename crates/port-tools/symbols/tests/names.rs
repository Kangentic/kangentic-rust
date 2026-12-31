//! The tool on this test itself, which is a program with a file of names, and on a small page.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use kangentic_symbols::error::SymbolsError;
use kangentic_symbols::first;
use kangentic_symbols::linker_map::functions_at;
use kangentic_symbols::list::{PAGE, Symbols, check};
use kangentic_symbols::number::number_of;
use kangentic_symbols::page::{Functions, blank_folder, divide};
use kangentic_symbols::report::name_all;
use kangentic_symbols::take::{begin, divide_page, list_first, take};
use kangentic_symbols::whole::names_at;
use serde_json::json;
use tempfile::TempDir;
use wasm_encoder::{
    CodeSection, CustomSection, EntityType, Function, FunctionSection, ImportSection, Module,
    NameMap, NameSection, TypeSection,
};

/// Of whoever built the small page.
const HOME: &str = "C:/Users/dev";

fn has(page: &[u8], text: &str) -> bool {
    page.windows(text.len()).any(|part| part == text.as_bytes())
}

/// Two functions of its own behind one of the browser.
fn small_page() -> Vec<u8> {
    small_page_with(None)
}

/// The same with a name for the one of the browser.
fn small_page_with(name_of_import: Option<&str>) -> Vec<u8> {
    let own = ["_ZN8the_page4draw17h0123456789abcdefE", "the_page::click"];
    small_page_named(name_of_import, own)
}

/// The same with other names for the two of its own.
fn small_page_named(name_of_import: Option<&str>, own: [&str; 2]) -> Vec<u8> {
    let mut types = TypeSection::new();
    types.ty().function([], []);
    let mut imports = ImportSection::new();
    imports.import("page", "log", EntityType::Function(0));
    let mut functions = FunctionSection::new();
    functions.function(0).function(0);
    let mut code = CodeSection::new();
    for empty_steps in [3, 9] {
        let mut function = Function::new([]);
        for _ in 0..empty_steps {
            function.instructions().nop();
        }
        function.instructions().end();
        code.function(&function);
    }
    let mut map = NameMap::new();
    if let Some(name) = name_of_import {
        map.append(0, name);
    }
    map.append(1, own[0]);
    map.append(2, own[1]);
    let mut names = NameSection::new();
    names.functions(&map);
    let mut page = Module::new();
    let notes = CustomSection {
        name: "notes".into(),
        data: b"C:/Users/dev/secret"[..].into(),
    };
    page.section(&types).section(&imports).section(&notes);
    page.section(&functions).section(&code).section(&names);
    page.finish()
}

fn bodies(page: &[u8]) -> Vec<&[u8]> {
    let parts = wasmparser::Parser::new(0).parse_all(page);
    let bodies = parts.filter_map(|part| match part.unwrap() {
        wasmparser::Payload::CodeSectionEntry(body) => page.get(body.range()),
        _ => None,
    });
    bodies.collect()
}

#[test]
fn a_page_is_divided_into_two_with_one_number_and_one_code() {
    let whole = small_page();
    let page = divide(&whole).unwrap();
    assert_eq!(bodies(&page.shipped), bodies(&whole));
    assert_eq!(bodies(&page.with_names), bodies(&whole));
    assert_eq!(bodies(&whole).len(), 2);
    assert!(page.shipped.len() < page.with_names.len());
    for text in ["the_page", "secret"] {
        assert!(
            has(&page.with_names, text) && !has(&page.shipped, text),
            "{text}"
        );
    }
    for copy in [&page.shipped, &page.with_names] {
        assert_eq!(
            kangentic_symbols::page::number(copy).as_ref(),
            Some(&page.number)
        );
        wasmparser::Validator::new().validate_all(copy).unwrap();
    }
    // The same code always has the same number, and another code another one.
    assert_eq!(divide(&whole).unwrap().number, page.number);
    assert!(divide(&page.shipped).is_none(), "it has no names to keep");
    assert!(divide(b"no page").is_none());
}

/// The lines for functions of the small page.
fn list_of(numbers: &[u32]) -> String {
    first::list(&Functions::read(&small_page()).unwrap(), numbers)
}

/// The note before the code as V8 reads it: how many, and for each function its number, place 0, one byte, priority 0.
fn note_in(page: &[u8]) -> Vec<u8> {
    let mut note = None;
    for part in wasmparser::Parser::new(0).parse_all(page) {
        match part.unwrap() {
            wasmparser::Payload::CustomSection(section) if section.name() == first::NOTE => {
                note = Some(section.data().to_vec());
            }
            wasmparser::Payload::CodeSectionStart { .. } => break,
            _ => {}
        }
    }
    note.unwrap_or_default()
}

#[test]
fn a_page_says_which_functions_to_compile_ahead() {
    let whole = small_page();
    // The one of the browser has no code here, and nobody knows a ninth.
    assert_eq!(list_of(&[0, 1, 9]), list_of(&[1]));
    assert_eq!(list_of(&[2, 1, 2]).lines().count(), 2);
    let noted = first::note(&whole, &list_of(&[2])).unwrap();
    assert_eq!((noted.functions, noted.lines, noted.found), (1, 1, 1));
    assert_eq!(note_in(&noted.page), [1, 2, 0, 1, 0]);
    let both = first::note(&whole, &list_of(&[2, 1])).unwrap();
    assert_eq!(note_in(&both.page), [2, 1, 0, 1, 0, 2, 0, 1, 0]);
    wasmparser::Validator::new()
        .validate_all(&noted.page)
        .unwrap();

    // Both copies keep it, so a place in one is the same place in the other.
    let page = divide(&noted.page).unwrap();
    for copy in [&page.shipped, &page.with_names] {
        assert_eq!(note_in(copy), [1, 2, 0, 1, 0]);
        assert_eq!(bodies(copy), bodies(&whole));
    }
    assert!(!has(&page.shipped, "the_page"));
    assert_ne!(page.number, divide(&whole).unwrap().number);
    let functions = Functions::read(&page.with_names).unwrap();
    let place = page
        .shipped
        .windows(5)
        .position(|part| part == [0, 1, 1, 1, 0x0b]);
    assert_eq!(
        functions.at_place(place.unwrap() as u64),
        Some(("the_page::draw", 0))
    );
    assert!(first::note(b"no page", "").is_none());
}

#[test]
fn a_function_of_the_browser_is_never_compiled_ahead() {
    // Two functions can have one name. The one of the browser has no code in the page.
    let page = small_page_with(Some("the_page::click"));
    let functions = Functions::read(&page).unwrap();
    assert_eq!(first::list(&functions, &[0]), "");
    let noted = first::note(&page, &first::list(&functions, &[2])).unwrap();
    assert_eq!(note_in(&noted.page), [1, 2, 0, 1, 0]);
}

#[test]
fn functions_with_one_name_are_found_once() {
    // Written without their types, two builds of one generic function both read as `the_page::draw`.
    let own = [
        "_ZN8the_page4draw17h0123456789abcdefE",
        "_ZN8the_page4draw17hfedcba9876543210E",
    ];
    let page = small_page_named(None, own);
    // One name of three is there. The two functions that bear it must not make it a list of this page.
    let list = format!("{}0000000000\n0000000001\n", list_of(&[1]));
    let noted = first::note(&page, &list).unwrap();
    assert_eq!((noted.functions, noted.lines, noted.found), (2, 3, 1));
    assert!(!noted.is_of_this_page());
}

#[test]
fn a_page_with_many_functions_writes_long_numbers() {
    // The first number that takes three bytes is the last one here. A real page has some 55,000.
    const COUNT: u32 = 16_385;
    let mut functions = FunctionSection::new();
    let mut code = CodeSection::new();
    let mut map = NameMap::new();
    for number in 0..COUNT {
        functions.function(0);
        let mut function = Function::new([]);
        function.instructions().end();
        code.function(&function);
        map.append(number, &format!("one::number_{number}"));
    }
    let mut types = TypeSection::new();
    types.ty().function([], []);
    let mut names = NameSection::new();
    names.functions(&map);
    let mut page = Module::new();
    page.section(&types).section(&functions);
    let page = page.section(&code).section(&names).clone().finish();
    let numbers: Vec<u32> = (0..COUNT).collect();
    let list = first::list(&Functions::read(&page).unwrap(), &numbers);
    let noted = first::note(&page, &list).unwrap();
    let note = note_in(&noted.page);
    // Seven bits in each byte, the lowest first. 127 is the last number in one byte, and 128 the first in two.
    assert_eq!(note[..3], [0x81, 0x80, 0x01]);
    let one_byte = 3 + 127 * 4;
    assert_eq!(note[one_byte..][..9], [0x7f, 0, 1, 0, 0x80, 0x01, 0, 1, 0]);
    assert_eq!(note[note.len() - 6..], [0x80, 0x80, 0x01, 0, 1, 0]);
    wasmparser::Validator::new()
        .validate_all(&noted.page)
        .unwrap();
}

#[test]
fn a_list_of_another_page_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let page = small_page();
    fs::create_dir(at("screens")).unwrap();
    fs::write(at("screens/app.wasm"), &page).unwrap();
    fs::write(at("numbers.json"), "[0, 1, 2]").unwrap();
    list_first(&at("screens/app.wasm"), &at("numbers.json"), &at("list")).unwrap();
    let list = fs::read_to_string(at("list")).unwrap();
    assert_eq!(list, list_of(&[1, 2]));
    let divide = || divide_page(&at("screens"), &at("names"), Path::new(HOME), &at("list"));

    // Some functions always go when the code changes. Half of them is another page.
    fs::write(
        at("list"),
        format!("{list}0000000000\n0000000001\n0000000002\n"),
    )
    .unwrap();
    let refused = divide().unwrap_err().to_string();
    assert!(refused.contains("port-first-functions.mjs"), "{refused}");
    fs::write(at("list"), "\n").unwrap();
    let refused = divide().unwrap_err().to_string();
    assert!(refused.contains("port-first-functions.mjs"), "{refused}");
    assert_eq!(fs::read(at("screens/app.wasm")).unwrap(), page);
    fs::write(at("list"), format!("{list}0000000000\n0000000001\n")).unwrap();
    divide().unwrap();
    // The page has given its names away now. Another list would not help.
    let refused = divide().unwrap_err().to_string();
    assert!(refused.contains("no page with names"), "{refused}");

    fs::write(at("numbers.json"), "[0]").unwrap();
    fs::write(at("page.wasm"), &page).unwrap();
    let write = || list_first(&at("page.wasm"), &at("numbers.json"), &at("list"));
    assert!(write().unwrap_err().to_string().contains("a name for none"));
    fs::write(at("numbers.json"), "no list").unwrap();
    assert!(write().is_err());
}

#[test]
fn a_page_names_no_folder_of_its_builder() {
    let mut text = br"C:\Users\dev\a.svg C:/Users/dev/b.svg C:\Users\dev".to_vec();
    blank_folder(&mut text, r"C:\Users\dev");
    let expected = br"____________\a.svg ____________/b.svg ____________";
    assert_eq!(text, expected);
    let mut other = br"c:\users\Dev\a.svg C:\\Users\\dev\\b.svg /home/Dev".to_vec();
    blank_folder(&mut other, r"C:\Users\dev");
    blank_folder(&mut other, "/home/dev");
    assert_eq!(
        other,
        br"____________\a.svg ______________\\b.svg /home/Dev"
    );
    // A computer that does not say where its home is.
    blank_folder(&mut text, "");
    assert_eq!(text, expected);
}

#[test]
fn a_function_of_the_page_is_found_by_its_number_and_by_its_place() {
    let page = divide(&small_page()).unwrap();
    let functions = Functions::read(&page.with_names).unwrap();
    assert_eq!(functions.at_number(1), Some("the_page::draw"));
    assert_eq!(functions.at_number(0), None);
    let start = |empty_steps: usize| {
        let body = [vec![0], vec![1; empty_steps], vec![0x0b]].concat();
        // A report has the place in the page that people get.
        let found = page
            .shipped
            .windows(body.len())
            .position(|part| part == body);
        found.unwrap() as u64
    };
    assert_eq!(functions.at_place(start(3)), Some(("the_page::draw", 0)));
    assert_eq!(
        functions.at_place(start(3) + 4),
        Some(("the_page::draw", 4))
    );
    assert_eq!(
        functions.at_place(start(3) + 5),
        None,
        "the length of the next one"
    );
    assert_eq!(
        functions.at_place(start(9) + 2),
        Some(("the_page::click", 2))
    );
}

struct Build {
    folder: TempDir,
}

impl Build {
    /// This test as the program, and the small page.
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let build = Self { folder };
        begin(&build.kept(), "0.74.0", Some("0123abcd")).unwrap();
        take(&env::current_exe().unwrap(), &build.kept(), None).unwrap();
        let screens = build.folder.path().join("screens/assets");
        fs::create_dir_all(&screens).unwrap();
        fs::write(screens.join("app.wasm"), small_page()).unwrap();
        let names = build.folder.path().join("names");
        let list = build.folder.path().join("first.txt");
        fs::write(&list, list_of(&[1])).unwrap();
        let screens = screens.parent().unwrap();
        let number = divide_page(screens, &names, Path::new(HOME), &list).unwrap();
        let kept = fs::read(names.join(format!("{number}.wasm"))).unwrap();
        assert!(!has(&kept, HOME) && has(&kept, "____________/secret"));
        take(&names.join(format!("{number}.wasm")), &build.kept(), None).unwrap();
        build
    }

    fn kept(&self) -> PathBuf {
        self.folder.path().join("kept")
    }

    fn program() -> String {
        let program = env::current_exe().unwrap();
        program.file_stem().unwrap().to_string_lossy().into_owned()
    }

    fn check(&self) -> Result<Symbols, SymbolsError> {
        check(&self.kept(), &[Self::program(), PAGE.to_owned()])
    }

    fn faults(&self) -> Vec<String> {
        match self.check() {
            Err(SymbolsError::NotWhole(faults)) => faults,
            other => panic!("{other:?}"),
        }
    }
}

/// `objcopy` takes them apart on Linux, and a Mac needs the folder that only a release has made.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_build_is_whole_only_with_each_file_and_its_own() {
    let build = Build::new();
    let list = build.check().unwrap();
    assert_eq!(list.commit.as_deref(), Some("0123abcd"));
    assert_eq!(list.files.len(), 2);
    let told = fs::read_to_string(build.folder.path().join("screens/page-number.txt")).unwrap();
    let entry = |name: &str| list.files.iter().find(|entry| entry.name == name).unwrap();
    assert_eq!(told, entry(PAGE).number);

    let missing = check(&build.kept(), &["kangentic-app".to_owned()]).unwrap_err();
    assert_eq!(missing.to_string(), "kangentic-app has no file with names");
    let nobody = check(&build.kept(), &[]).unwrap_err();
    assert_eq!(
        nobody.to_string(),
        "nobody said which programs have to be here"
    );

    let names = build.kept().join(&entry(&Build::program()).names);
    let whole = fs::read(&names).unwrap();
    fs::remove_file(&names).unwrap();
    assert_eq!(build.faults().len(), 1, "{:?}", build.faults());
    fs::write(&names, "nothing").unwrap();
    assert_eq!(build.faults().len(), 1, "{:?}", build.faults());
    fs::write(&names, whole).unwrap();
    build.check().unwrap();

    let page = build.kept().join(&entry(PAGE).names);
    let mut other = small_page();
    other.pop();
    fs::write(&page, other).unwrap();
    assert_eq!(build.faults().len(), 1, "{:?}", build.faults());
    // The right number, and no names behind it.
    let noted = first::note(&small_page(), &list_of(&[1])).unwrap();
    fs::write(&page, divide(&noted.page).unwrap().shipped).unwrap();
    assert_eq!(build.faults(), ["page.wasm has no names in it"]);
}

/// A small program without debug info, as a release is, with a function that nobody outside can see.
#[cfg(not(target_os = "macos"))]
fn program_without_lines(folder: &Path, name: &str) -> PathBuf {
    let source = folder.join(format!("{name}.rs"));
    let code =
        "#[inline(never)] fn hidden_one(count: usize) -> usize { std::hint::black_box(count * 3) }
fn main() { println!(\"{}\", hidden_one(std::env::args().count())); }";
    fs::write(&source, code).unwrap();
    let program = folder.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    let to_linker = if cfg!(windows) {
        format!("/MAP:{}", program.with_extension("map").display())
    } else {
        "-Wl,--strip-debug,--build-id".to_owned()
    };
    let compiler = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let built = Command::new(compiler)
        .args([
            "--edition=2024",
            "-Cdebuginfo=0",
            "-Cstrip=none",
            "-Clto=fat",
        ])
        .arg(format!("-Clink-arg={to_linker}"))
        .arg("-o")
        .args([&program, &source])
        .status();
    assert!(built.unwrap().success());
    program
}

// runs-here: the compiler makes two small programs, which nobody starts.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_program_without_debug_info_still_names_its_functions() {
    let build = Build::new();
    let folder = build.folder.path();
    let program = program_without_lines(folder, "bare");
    take(&program, &build.kept(), None).unwrap();
    let needed = ["bare", PAGE].map(str::to_owned);
    let list = check(&build.kept(), &needed).unwrap();
    let entry = list.files.iter().find(|entry| entry.name == "bare");
    let entry = entry.unwrap();
    let names = build.kept().join(&entry.names);
    assert_eq!(number_of(&names).unwrap(), number_of(&program).unwrap());

    // Every place up to the end of a small program, so that the function is among them.
    let places: Vec<u64> = (0..fs::metadata(&program).unwrap().len()).collect();
    let named = names_at(&names, &places).unwrap();
    let functions: Vec<_> = named.iter().flatten().collect();
    assert!(
        functions
            .iter()
            .any(|one| one.function == "bare::hidden_one")
    );
    assert!(functions.iter().all(|one| one.line.is_none()));

    if cfg!(windows) {
        let other = program_without_lines(folder, "other");
        fs::copy(program.with_extension("map"), other.with_extension("map")).unwrap();
        let mut text = fs::read_to_string(other.with_extension("map")).unwrap();
        text = text.replace("Timestamp is ", "Timestamp is 1");
        fs::write(other.with_extension("map"), text).unwrap();
        let refused = take(&other, &build.kept(), None).unwrap_err();
        assert!(refused.to_string().ends_with("it is of another build"));
    }
}

#[test]
fn a_symbol_file_names_the_function_a_place_is_in() {
    let file = "MODULE windows x86_64 8B1051EAA8E5449E9451CD6003A53AE9a app.pdb
PUBLIC 1000 0 _ZN3app5first17h0123456789abcdefE
PUBLIC m 1080 0 one with spaces
PUBLIC m 1080 0 same code
";
    let found = functions_at(file, &[0xfff, 0x1000, 0x107f, 0x1080, 0x9000]);
    let found: Vec<_> = found.iter().map(Option::as_deref).collect();
    let first = Some("_ZN3app5first17h0123456789abcdefE");
    let same = Some("one with spaces");
    assert_eq!(found, [None, first, first, same, same]);
    let number = kangentic_symbols::linker_map::number(file.as_bytes());
    let expected = "8b1051ea-a8e5-449e-9451-cd6003a53ae9-a";
    assert_eq!(number.as_deref(), Some(expected));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_build_that_does_not_know_its_commit_is_not_whole() {
    let build = Build::new();
    let mut list = Symbols::read(&build.kept()).unwrap();
    list.commit = None;
    list.write(&build.kept()).unwrap();
    assert_eq!(build.faults(), ["the build does not say its commit"]);
}

/// Where this function and its caller are, as a program of the app writes a panic down.
#[inline(never)]
fn stack_from_here() -> Vec<serde_json::Value> {
    let (frames, modules) = kangentic_crash_reports::stack_here();
    let frames = frames.iter().rev().map(|frame| {
        let module = frame.module.map(|at| &modules[at]);
        json!({
            "instruction_addr": format!("{:#x}", frame.address),
            "image_addr": module.map(|module| format!("{:#x}", module.base)),
            "package": module.map(|module| module.name.clone()),
        })
    });
    let images = modules.iter().map(|module| {
        json!({ "type": "symbolic", "id": module.debug_id, "image_addr": format!("{:#x}", module.base) })
    });
    vec![frames.collect(), images.collect()]
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_report_reads_as_functions_and_lines() {
    let build = Build::new();
    let [frames, images] = &stack_from_here()[..] else {
        panic!("two lists");
    };
    let mut page_frames = vec![json!({ "function": "wasm-function[2]", "in_app": true })];
    page_frames.push(json!({ "function": "go", "filename": "app.js", "lineno": 4 }));
    let event = json!({
        "release": "Kangentic@0.74.0",
        "contexts": { "app": { "app_build": "0123abcd" } },
        "debug_meta": { "images": images },
        "exception": { "values": [
            { "type": "Panic", "value": "Panicked at a.rs:1", "stacktrace": { "frames": frames } },
            { "type": "Error", "value": "of the page", "stacktrace": { "frames": page_frames } },
        ] },
    });
    let alone = event.to_string();
    let text = name_all(&build.kept(), alone.as_bytes()).unwrap();
    assert!(text.starts_with("Kangentic@0.74.0, commit 0123abcd\nPanic: Panicked at a.rs:1\n"));
    let line = text
        .lines()
        .find(|line| line.contains("stack_from_here"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(line.contains("tests/names.rs:"), "{line}");
    let caller = "a_report_reads_as_functions_and_lines";
    assert!(text.contains(caller), "{text}");
    assert!(
        text.ends_with("Error: of the page\n  go (app.js:4)\n  the_page::click (page)\n"),
        "{text}"
    );

    // As it goes over the line.
    let head = json!({ "type": "event", "length": alone.len() });
    let sent = format!("{{}}\n{head}\n{alone}\n");
    assert_eq!(name_all(&build.kept(), sent.as_bytes()).unwrap(), text);
    let cut = &sent.as_bytes()[..sent.len() - 9];
    assert!(name_all(&build.kept(), cut).is_err());
    let head = json!({ "type": "event", "length": u64::MAX });
    let endless = format!("{{}}\n{head}\n{alone}\n");
    assert!(name_all(&build.kept(), endless.as_bytes()).is_err());
}

/// A dump as `crash-reports` writes one, of a thread that crashed in `at` with these words on its stack.
fn dump_of(module: &kangentic_crash_reports::Module, at: u64, words: &[u64]) -> Vec<u8> {
    const LISTS: usize = 32 + 3 * 12;
    let number = module.debug_id.as_deref().unwrap().get(..36).unwrap();
    let mut bytes = vec![0; LISTS];
    let mut add = |part: &[u8]| {
        let place = u32::try_from(bytes.len()).unwrap().to_le_bytes();
        bytes.extend(part);
        let size = u32::try_from(part.len()).unwrap().to_le_bytes();
        ([size, place].concat(), place)
    };
    let letters: Vec<u8> = module
        .name
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let length = u32::try_from(letters.len()).unwrap().to_le_bytes();
    let (_, name) = add(&[&length[..], &letters].concat());
    let id = uuid::Uuid::parse_str(number).unwrap().to_bytes_le();
    let (id, _) = add(&[&b"RSDS"[..], &id, &[1, 0, 0, 0]].concat());
    let words: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let (stack, _) = add(&words);

    let one = 1_u32.to_le_bytes();
    let thread = 77_u32.to_le_bytes();
    let mut modules = [&one[..], &[0; 108]].concat();
    modules[4..12].copy_from_slice(&module.base.to_le_bytes());
    modules[12..16].copy_from_slice(&u32::try_from(module.size).unwrap().to_le_bytes());
    modules[24..28].copy_from_slice(&name);
    modules[80..88].copy_from_slice(&id);
    let mut threads = [&one[..], &[0; 48]].concat();
    threads[4..8].copy_from_slice(&thread);
    threads[36..44].copy_from_slice(&stack);
    let mut exception = vec![0; 168];
    exception[..4].copy_from_slice(&thread);
    exception[24..32].copy_from_slice(&at.to_le_bytes());
    let entries = [(4_u32, modules), (3, threads), (6, exception)]
        .map(|(kind, list)| [&kind.to_le_bytes()[..], &add(&list).0].concat());

    bytes[..4].copy_from_slice(b"MDMP");
    bytes[8..12].copy_from_slice(&3_u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&32_u32.to_le_bytes());
    bytes[32..LISTS].copy_from_slice(&entries.concat());
    bytes
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_dump_reads_as_the_functions_on_its_stack() {
    let build = Build::new();
    let (frames, modules) = kangentic_crash_reports::stack_here();
    let program = format!("{}{}", Build::program(), env::consts::EXE_SUFFIX);
    let own = modules.iter().position(|module| module.name == program);
    let calls = frames.iter().filter(|frame| frame.module == own);
    let calls: Vec<u64> = calls.map(|frame| frame.address).collect();
    let module = &modules[own.unwrap()];
    // Between them stands what the cleaning leaves of anything else.
    let words = calls
        .iter()
        .flat_map(|call| [0x0def_aced_0def_aced, *call, 3]);
    let words: Vec<u64> = words.collect();
    let dump = dump_of(module, calls[0], &words);
    let text = name_all(&build.kept(), &dump).unwrap();
    let here = "a_dump_reads_as_the_functions_on_its_stack";
    assert!(text.contains(here), "{text}");
    assert!(text.contains("tests/names.rs:"), "{text}");
    // The place of the crash is in the last part.
    let cut = &dump[..dump.len() - 150];
    assert!(name_all(&build.kept(), cut).is_err());
}

#[test]
fn the_number_of_this_program_is_the_one_a_report_has() {
    let (_, modules) = kangentic_crash_reports::stack_here();
    let program = env::current_exe().unwrap();
    let name = program.file_name().unwrap().to_string_lossy();
    let own = modules.iter().find(|module| module.name == name).unwrap();
    assert_eq!(Some(number_of(&program).unwrap()), own.debug_id);
}

// runs-here: it starts this very tool, which ends by itself.
#[test]
fn says_no_to_words_it_does_not_know() {
    let program = Path::new(env!("CARGO_BIN_EXE_kangentic-symbols"));
    let ended = Command::new(program).arg("upload").output().unwrap();
    assert!(!ended.status.success());
    let ended = Command::new(program)
        .args(["check", "no-such-folder", "kangentic-app"])
        .output()
        .unwrap();
    assert!(!ended.status.success());
    assert!(String::from_utf8_lossy(&ended.stderr).contains("symbols.json"));
}
