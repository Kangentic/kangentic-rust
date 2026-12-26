//! Makes two of the page that `wasm-bindgen` wrote: one for the browser and one for `dx`.
//!
//! `dx` 0.7.10 reads the page again after this step and keeps it, to line up each patch with it. It looks at names, tables
//! and data and never at the code of a function (`HotpatchModuleCache` and `create_wasm_jump_table` in its
//! `build/patch.rs`), but the code is nearly all of the memory it takes. So the file it reads has empty functions, and
//! the browser loads another one beside it.

use std::fs;
use std::io;
use std::path::Path;

/// The line of the page's script after which it loads the code.
const LOADS: &str = "async function __wbg_init(module_or_path) {\n";

/// The first eight bytes: the word `\0asm`, and the version.
const HEADER: usize = 8;
const CUSTOM: u8 = 0;
const CODE: u8 = 10;

/// The length of a function, no locals, `unreachable`, `end`. It fits whatever a function takes and gives.
const EMPTY_FUNCTION: [u8; 4] = [3, 0, 0x00, 0x0b];

/// Splits `<name>_bg.wasm` in the folder. False when it stays one page: `dx` reads no page again that it cannot patch, and
/// a script without the line above would load the empty functions.
pub fn split(folder: &Path, name: &str) -> io::Result<bool> {
    let (script, page) = (
        folder.join(format!("{name}.js")),
        folder.join(format!("{name}_bg.wasm")),
    );
    let whole = format!("{name}_whole.wasm");
    let bytes = fs::read(&page)?;
    let text = fs::read_to_string(&script)?;
    let (Some([for_browser, for_dx]), Some(text)) = (both(&bytes), loads(&text, &whole)) else {
        return Ok(false);
    };
    // The page that is there goes last, so a failure before it leaves one that works.
    fs::write(folder.join(whole), for_browser)?;
    fs::write(script, text)?;
    fs::write(page, for_dx)?;
    Ok(true)
}

/// The script, when it loads `file` whatever it is asked for.
fn loads(script: &str, file: &str) -> Option<String> {
    let at = script.find(LOADS)? + LOADS.len();
    let (before, after) = script.split_at(at);
    let line = format!("    module_or_path = {{ module_or_path: new URL('{file}', import.meta.url) }};\n");
    Some([before, &line, after].concat())
}

struct Section<'a> {
    id: u8,
    /// Only a custom section has one.
    name: &'a [u8],
    content: &'a [u8],
    /// With its id and its length.
    all: &'a [u8],
}

/// The page for the browser and the one for `dx`. None for a page without the table of symbols that a patch needs, and
/// for one that this does not understand.
fn both(page: &[u8]) -> Option<[Vec<u8>; 2]> {
    let sections = sections(page)?;
    let is_symbols = |section: &Section| section.name == b"linking";
    // Where the linker moved things. Nobody reads that after it.
    let is_moves = |section: &Section| section.name.starts_with(b"reloc.");
    if !sections.iter().any(is_symbols) {
        return None;
    }
    let header = page.get(..HEADER)?;
    let (mut for_browser, mut for_dx) = (header.to_vec(), header.to_vec());
    for section in sections.iter().filter(|section| !is_moves(section)) {
        if !is_symbols(section) {
            for_browser.extend(section.all);
        }
        if section.id == CODE {
            let (functions, _) = number(section.content)?;
            let mut content = written(functions);
            content.extend(EMPTY_FUNCTION.repeat(functions));
            for_dx.push(CODE);
            for_dx.extend(written(content.len()));
            for_dx.extend(content);
        } else {
            for_dx.extend(section.all);
        }
    }
    Some([for_browser, for_dx])
}

fn sections(page: &[u8]) -> Option<Vec<Section<'_>>> {
    let mut left = page.get(HEADER..)?;
    let mut sections = Vec::new();
    while let Some((id, after_id)) = left.split_first() {
        let (length, content) = number(after_id)?;
        let end = left.len() - content.len() + length;
        let content = content.get(..length)?;
        let name = if *id == CUSTOM {
            let (length, name) = number(content)?;
            name.get(..length)?
        } else {
            &[]
        };
        sections.push(Section {
            id: *id,
            name,
            content,
            all: left.get(..end)?,
        });
        left = left.get(end..)?;
    }
    Some(sections)
}

/// A number as WebAssembly writes it, seven bits in a byte and the lowest ones first, and what follows it.
fn number(bytes: &[u8]) -> Option<(usize, &[u8])> {
    let length = bytes.iter().take(5).position(|byte| byte & 0x80 == 0)? + 1;
    let (own, after) = bytes.split_at(length);
    let value = own
        .iter()
        .rev()
        .fold(0_usize, |value, byte| (value << 7) | usize::from(byte & 0x7f));
    Some((value, after))
}

fn written(mut value: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let low = u8::try_from(value & 0x7f).unwrap_or_default();
        value >>= 7;
        if value == 0 {
            bytes.push(low);
            return bytes;
        }
        bytes.push(low | 0x80);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(id: u8, content: &[u8]) -> Vec<u8> {
        [vec![id], written(content.len()), content.to_vec()].concat()
    }

    fn custom(name: &str, content: &[u8]) -> Vec<u8> {
        let name = [written(name.len()), name.as_bytes().to_vec()].concat();
        section(CUSTOM, &[name, content.to_vec()].concat())
    }

    fn page(sections: &[Vec<u8>]) -> Vec<u8> {
        [b"\0asm\x01\0\0\0".to_vec(), sections.concat()].concat()
    }

    /// Two functions of type `() -> i32`, the second one with 200 bytes that do nothing.
    fn code() -> Vec<u8> {
        let first = [0, 0x41, 7, 0x0b].to_vec();
        let second = [vec![0], vec![0x01; 200], vec![0x41, 9, 0x0b]].concat();
        let sized = |body: Vec<u8>| [written(body.len()), body].concat();
        section(CODE, &[vec![2], sized(first), sized(second)].concat())
    }

    #[test]
    fn numbers_are_read_as_they_are_written() {
        for value in [0, 1, 127, 128, 300, 784_296, 379_711_247] {
            let bytes = [written(value), vec![9]].concat();
            assert_eq!(number(&bytes), Some((value, &[9][..])), "{value}");
        }
        assert_eq!(number(&[0x80, 0x80]), None, "it does not end");
        assert_eq!(number(&[]), None);
    }

    #[test]
    fn dx_gets_the_names_and_the_browser_the_code() {
        let (types, functions) = (section(1, &[1, 0x60, 0, 1, 0x7f]), section(3, &[2, 0, 0]));
        let (names, symbols) = (custom("name", b"two names"), custom("linking", b"symbols"));
        let moves = custom("reloc.CODE", b"moves");
        let whole = page(&[
            types.clone(),
            functions.clone(),
            code(),
            names.clone(),
            symbols.clone(),
            moves,
        ]);
        let [for_browser, for_dx] = both(&whole).unwrap();
        assert_eq!(
            for_browser,
            page(&[types.clone(), functions.clone(), code(), names.clone()])
        );
        let empty = section(CODE, &[&[2][..], &EMPTY_FUNCTION, &EMPTY_FUNCTION].concat());
        assert_eq!(for_dx, page(&[types, functions, empty, names, symbols]));
    }

    #[test]
    fn a_page_that_cannot_be_patched_stays_one() {
        assert!(both(&page(&[code()])).is_none());
        let cut = page(&[custom("linking", b"symbols")]);
        assert!(both(&cut[..cut.len() - 1]).is_none(), "half a file");
        assert!(both(b"").is_none());
    }

    #[test]
    fn the_script_loads_the_whole_page() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        let script = format!("before\n{LOADS}    if (wasm !== undefined) return wasm;\n}}\n");
        let bytes = page(&[code(), custom("linking", b"symbols")]);
        fs::write(at("app.js"), &script).unwrap();
        fs::write(at("app_bg.wasm"), &bytes).unwrap();
        assert!(split(folder.path(), "app").unwrap());
        let text = fs::read_to_string(at("app.js")).unwrap();
        assert_eq!(
            text,
            format!(
                "before\n{LOADS}    module_or_path = {{ module_or_path: new URL('app_whole.wasm', import.meta.url) }};\n    \
                 if (wasm !== undefined) return wasm;\n}}\n"
            )
        );
        assert_eq!(fs::read(at("app_whole.wasm")).unwrap(), page(&[code()]));
        assert!(fs::read(at("app_bg.wasm")).unwrap().len() < bytes.len());
    }

    #[test]
    fn another_script_leaves_the_page_as_it_is() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        let bytes = page(&[code(), custom("linking", b"symbols")]);
        fs::write(at("app.js"), "something else").unwrap();
        fs::write(at("app_bg.wasm"), &bytes).unwrap();
        assert!(!split(folder.path(), "app").unwrap());
        assert_eq!(fs::read(at("app_bg.wasm")).unwrap(), bytes);
        assert!(!at("app_whole.wasm").exists());
    }
}
