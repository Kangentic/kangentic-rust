//! The names of a Windows program that was built without debug info. Its PDB has none, and the linker's list of what it put
//! where (`/MAP`) has each function that is one of its own. A function that was put into another one is in no list.
//!
//! What is kept is a symbol file as Breakpad has them, because the server of the reports reads those: a `MODULE` line with the
//! number of the program, and a `PUBLIC` line for each function.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use object::Object as _;
use object::pe::ImageNtHeaders64;
use object::read::pe::{ImageNtHeaders as _, PeFile};
use uuid::Uuid;

/// How a symbol file begins.
pub const SYMBOL_FILE_START: &[u8] = b"MODULE ";

/// The functions of one address, which the linker makes of several with the same code.
type Functions<'map> = BTreeMap<u64, Vec<&'map str>>;

/// The symbol file of this program. `number` is the one that ties the two, and `name` that of its PDB.
pub fn symbol_file(map: &str, program: &[u8], number: &str, name: &str) -> Result<String, String> {
    let program = PeFile::<ImageNtHeaders64>::parse(program).map_err(|error| error.to_string())?;
    let linked = program.nt_headers().file_header().time_date_stamp;
    let of_map = map.lines().find_map(|line| {
        let time = line.trim().strip_prefix("Timestamp is ")?;
        u32::from_str_radix(time.split(' ').next()?, 16).ok()
    });
    if of_map != Some(linked.get(object::LittleEndian)) {
        return Err("it is of another build".to_owned());
    }
    let functions = functions_in(map).ok_or("it does not say where the program begins")?;
    if functions.is_empty() {
        return Err("it has no functions".to_owned());
    }
    let processor = match program.architecture() {
        object::Architecture::X86_64 => "x86_64",
        object::Architecture::Aarch64 => "arm64",
        other => return Err(format!("nobody said how {other:?} is written")),
    };
    let id = breakpad_id(number).ok_or("its program has no number")?;
    let mut file = format!("MODULE windows {processor} {id} {name}\n");
    for (address, names) in functions {
        let several = if names.len() > 1 { "m " } else { "" };
        for name in names {
            let _ = writeln!(file, "PUBLIC {several}{address:x} 0 {name}");
        }
    }
    Ok(file)
}

/// `0001:000013a0  _ZN4core9panicking5panic17h08f4E  00000001400023a0 f  core.o`, and without the `f` it is no function.
fn functions_in(map: &str) -> Option<Functions<'_>> {
    let begins = map.lines().find_map(|line| {
        let base = line.trim().strip_prefix("Preferred load address is ")?;
        u64::from_str_radix(base, 16).ok()
    })?;
    let mut functions = Functions::new();
    for line in map.lines() {
        let mut words = line.split_whitespace();
        let (Some(part), Some(name), Some(address), Some("f")) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            continue;
        };
        let address = u64::from_str_radix(address, 16).ok();
        let address = address.and_then(|address| address.checked_sub(begins));
        if let Some(address) = address.filter(|_| part.contains(':')) {
            functions.entry(address).or_default().push(name);
        }
    }
    Some(functions)
}

/// The number of a report without its dashes: the first part in large letters, and the age behind it.
fn breakpad_id(number: &str) -> Option<String> {
    let (id, age) = number.get(..36).zip(number.get(36..)?.strip_prefix('-'))?;
    let id = Uuid::parse_str(id).ok()?.simple().to_string();
    Some(format!("{}{age}", id.to_uppercase()))
}

/// The number in the first line of a symbol file, as a report spells it.
pub fn number(file: &[u8]) -> Option<String> {
    let first = file.split(|byte| *byte == b'\n').next()?;
    let id = std::str::from_utf8(first).ok()?.split(' ').nth(3)?;
    let (id, age) = id.split_at_checked(32)?;
    let id = Uuid::parse_str(id).ok()?;
    Some(format!("{id}-{}", age.to_lowercase()))
}

/// The function that each of these places is in. One reaches to where the next one begins.
pub fn functions_at(file: &str, places: &[u64]) -> Vec<Option<String>> {
    let functions = file.lines().filter_map(|line| {
        let rest = line.strip_prefix("PUBLIC ")?;
        let rest = rest.strip_prefix("m ").unwrap_or(rest);
        let (address, rest) = rest.split_once(' ')?;
        let (_, name) = rest.split_once(' ')?;
        Some((u64::from_str_radix(address, 16).ok()?, name))
    });
    let mut functions: Vec<(u64, &str)> = functions.collect();
    functions.sort_by_key(|(address, _)| *address);
    let named = places.iter().map(|place| {
        let behind = functions.partition_point(|(address, _)| address <= place);
        let (address, _) = functions.get(behind.checked_sub(1)?)?;
        // All that stand at one address have the same code, and nobody can tell which it was.
        let first = functions.partition_point(|(other, _)| other < address);
        Some(functions.get(first)?.1.to_owned())
    });
    named.collect()
}
