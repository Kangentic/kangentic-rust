//! Reads what a report holds, and puts names to its stacks: those of a panic, of an error in the page, and of a dump.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::dump::{self, Crash};
use crate::error::{SymbolsError, of_file, unreadable};
use crate::list::{PAGE, Symbols};
use crate::page::Functions;
use crate::whole::{Named, names_at};

/// How many letters of a number tie a program to its names. What stands behind them counts the links on Windows.
const NUMBER_LENGTH: usize = 36;

/// An address, or a function of the page, that waits for its name.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Spot {
    /// In a program, counted from where it starts in memory.
    Program {
        name: String,
        number: Option<String>,
        place: u64,
    },
    /// A byte of the page's file.
    PageByte(u64),
    /// A function of the page by its number, which is all that WebKit says.
    PageFunction(u32),
    /// Text that says it all.
    Told(String),
}

/// Each stack of a report with its names, as text. `data` is an event, a dump, or all that was sent for one failure.
pub fn name_all(folder: &Path, data: &[u8]) -> Result<String, SymbolsError> {
    let list = Symbols::read(folder)?;
    let namer = Namer {
        folder,
        list: &list,
    };
    if let Some(crash) = dump::read(data) {
        return namer.name_crash(&crash);
    }
    if let Ok(event) = serde_json::from_slice::<Value>(data)
        && event.get("exception").is_some()
    {
        return namer.name_event(&event);
    }
    let mut text = String::new();
    for (kind, part) in parts_of(data)? {
        if kind == "event" {
            let event = serde_json::from_slice(part)
                .map_err(|error| SymbolsError::NoReport(error.to_string()))?;
            text += &namer.name_event(&event)?;
        } else if let Some(crash) = dump::read(part) {
            text += &namer.name_crash(&crash)?;
        }
    }
    Ok(text)
}

/// The parts of an envelope: a line that says what comes and how long it is, and then that.
fn parts_of(data: &[u8]) -> Result<Vec<(String, &[u8])>, SymbolsError> {
    let no_report = |why: &str| SymbolsError::NoReport(why.to_owned());
    let line_end = |from: usize| {
        let rest = data.get(from..)?;
        Some(from + rest.iter().position(|byte| *byte == b'\n')?)
    };
    let mut at = line_end(0).ok_or_else(|| no_report("it has one line"))? + 1;
    let mut parts = Vec::new();
    while at < data.len() {
        let end = line_end(at).ok_or_else(|| no_report("a part says not how long it is"))?;
        let head: Value = serde_json::from_slice(&data[at..end])
            .map_err(|error| SymbolsError::NoReport(error.to_string()))?;
        let length = head["length"]
            .as_u64()
            .and_then(|length| usize::try_from(length).ok())
            .ok_or_else(|| no_report("a part has no length"))?;
        let start = end + 1;
        let part = start
            .checked_add(length)
            .and_then(|stop| data.get(start..stop))
            .ok_or_else(|| no_report("a part is cut short"))?;
        parts.push((head["type"].as_str().unwrap_or_default().to_owned(), part));
        at = start + length + 1;
    }
    Ok(parts)
}

struct Namer<'a> {
    folder: &'a Path,
    list: &'a Symbols,
}

impl Namer<'_> {
    fn name_event(&self, event: &Value) -> Result<String, SymbolsError> {
        let mut text = String::new();
        let release = event["release"].as_str().unwrap_or("no version");
        let commit = event["contexts"]["app"]["app_build"].as_str();
        let _ = writeln!(text, "{release}, commit {}", commit.unwrap_or("unknown"));
        let images = list_of(&event["debug_meta"]["images"]);
        for error in list_of(&event["exception"]["values"]) {
            let part = |name: &str| error[name].as_str().unwrap_or_default().to_owned();
            let _ = writeln!(text, "{}: {}", part("type"), part("value"));
            let frames = list_of(&error["stacktrace"]["frames"]);
            // The innermost last, as the server wants it.
            let spots: Vec<Spot> = frames
                .iter()
                .rev()
                .map(|frame| spot(frame, images))
                .collect();
            text += &self.name_spots(&spots)?;
        }
        Ok(text)
    }

    fn name_crash(&self, crash: &Crash) -> Result<String, SymbolsError> {
        let find = |address: u64| {
            crash.loaded.iter().find_map(|loaded| {
                let place = address.checked_sub(loaded.base)?;
                (place < loaded.size).then_some((loaded, place))
            })
        };
        let spot = |(loaded, place): (&dump::Loaded, u64)| Spot::Program {
            name: loaded.name.clone(),
            number: loaded.number.clone(),
            place,
        };
        let first = find(crash.at).map(spot);
        let calls = crash.stack.iter().filter_map(|word| {
            // It is where the call goes on, so the call is one byte before.
            let (loaded, place) = find(*word)?;
            let is_ours = self.names_of(loaded.number.as_deref()).is_some();
            is_ours.then(|| spot((loaded, place.saturating_sub(1))))
        });
        let spots: Vec<Spot> = first.into_iter().chain(calls).collect();
        Ok(format!(
            "The thread that crashed:\n{}",
            self.name_spots(&spots)?
        ))
    }

    fn names_of(&self, number: Option<&str>) -> Option<std::path::PathBuf> {
        let number = number?.get(..NUMBER_LENGTH)?;
        let known = self.list.files.iter();
        let entry = known
            .filter(|entry| entry.name != PAGE)
            .find(|entry| entry.number.get(..NUMBER_LENGTH) == Some(number))?;
        Some(self.folder.join(&entry.names))
    }

    /// One line for each function. Every file with names is read once.
    fn name_spots(&self, spots: &[Spot]) -> Result<String, SymbolsError> {
        let mut wanted: BTreeMap<std::path::PathBuf, Vec<u64>> = BTreeMap::new();
        for spot in spots {
            if let Spot::Program { number, place, .. } = spot
                && let Some(names) = self.names_of(number.as_deref())
            {
                wanted.entry(names).or_default().push(*place);
            }
        }
        let mut found: BTreeMap<(std::path::PathBuf, u64), Vec<Named>> = BTreeMap::new();
        for (names, places) in wanted {
            for (place, named) in places.iter().zip(names_at(&names, &places)?) {
                found.insert((names.clone(), *place), named);
            }
        }
        let is_of_page = |spot: &Spot| matches!(spot, Spot::PageByte(_) | Spot::PageFunction(_));
        let page = if spots.iter().any(is_of_page) {
            self.page()?
        } else {
            None
        };
        let mut text = String::new();
        for spot in spots {
            match spot {
                Spot::Told(told) => {
                    let _ = writeln!(text, "  {told}");
                }
                Spot::Program {
                    name,
                    number,
                    place,
                } => {
                    let names = self.names_of(number.as_deref());
                    let named = names.and_then(|names| found.get(&(names, *place)));
                    match named.filter(|named| !named.is_empty()) {
                        Some(named) => {
                            for Named { function, line } in named {
                                let line = line.as_deref().unwrap_or("no line");
                                let _ = writeln!(text, "  {function} ({line})");
                            }
                        }
                        None => {
                            let _ = writeln!(text, "  {name}+{place:#x}");
                        }
                    }
                }
                Spot::PageByte(place) => {
                    let named = page.as_ref().and_then(|page| page.at_place(*place));
                    let _ = match named {
                        Some((function, into)) => writeln!(text, "  {function} (page, +{into:#x})"),
                        None => writeln!(text, "  page+{place:#x}"),
                    };
                }
                Spot::PageFunction(number) => {
                    let named = page.as_ref().and_then(|page| page.at_number(*number));
                    let _ = match named {
                        Some(function) => writeln!(text, "  {function} (page)"),
                        None => writeln!(text, "  function {number} of the page"),
                    };
                }
            }
        }
        Ok(text)
    }

    fn page(&self) -> Result<Option<Functions>, SymbolsError> {
        let Some(entry) = self.list.files.iter().find(|entry| entry.name == PAGE) else {
            return Ok(None);
        };
        let path = self.folder.join(&entry.names);
        let page = fs::read(&path).map_err(of_file(&path))?;
        let functions = Functions::read(&page).map_err(|error| unreadable(&path, error))?;
        Ok(Some(functions))
    }
}

fn list_of(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// `"0x7ff6"`
fn address(value: &Value) -> Option<u64> {
    u64::from_str_radix(value.as_str()?.strip_prefix("0x")?, 16).ok()
}

fn spot(frame: &Value, images: &[Value]) -> Spot {
    let function = frame["function"].as_str();
    let at = address(&frame["instruction_addr"]);
    if let Some(at) = at {
        let is_page = frame["addr_mode"]
            .as_str()
            .is_some_and(|mode| mode.starts_with("rel:"));
        if is_page {
            return Spot::PageByte(at);
        }
        let base = address(&frame["image_addr"]);
        let image = images
            .iter()
            .find(|image| base.is_some() && address(&image["image_addr"]) == base);
        let number = image.and_then(|image| {
            let number = image.get("id").or_else(|| image.get("debug_id"))?;
            Some(number.as_str()?.to_lowercase())
        });
        return Spot::Program {
            name: frame["package"].as_str().unwrap_or("nowhere").to_owned(),
            number,
            // Where a call goes on is one byte behind the call at the least.
            place: at.saturating_sub(base.unwrap_or(0)).saturating_sub(1),
        };
    }
    let number = function
        .and_then(|name| name.strip_prefix("wasm-function["))
        .and_then(|rest| rest.strip_suffix(']')?.parse().ok());
    if let Some(number) = number {
        return Spot::PageFunction(number);
    }
    let file = frame["filename"].as_str().unwrap_or("no file");
    let line = frame["lineno"].as_u64().unwrap_or(0);
    Spot::Told(format!(
        "{} ({file}:{line})",
        function.unwrap_or("a function without a name")
    ))
}
