//! Reads the PO files under `locales/` and writes the tables `src/catalog.rs` includes.
//!
//! Every message is parsed here, so a text the running app could not show stops the build.

#[path = "../src/icu_message.rs"]
mod icu_message;
#[path = "../src/locale.rs"]
#[expect(dead_code, reason = "the build only needs the codes")]
mod locale;
mod po;

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use miniz_oxide::deflate::compress_to_vec;
use sha2::{Digest, Sha256};

use icu_message::Part;
use locale::Locale;

/// A message is its English and, where one English text means two things, a context.
type Key = (String, String);

/// What separates the text and the context in the hash Lingui makes an id from.
const UNIT_SEPARATOR: &str = "\u{1f}";

/// What ends each text of a packed language. `src/catalog.rs` reads it.
const ROW_END: char = '\0';

/// The level of `miniz_oxide` that packs best. The time it takes is the build's.
const SMALLEST: u8 = 10;

fn main() -> Result<(), Box<dyn Error>> {
    let locales = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("locales");
    println!("cargo::rerun-if-changed={}", locales.display());
    println!("cargo::rerun-if-changed=build");
    println!("cargo::rerun-if-changed=src/icu_message.rs");
    println!("cargo::rerun-if-changed=src/locale.rs");
    let out = PathBuf::from(env::var("OUT_DIR")?);

    let english = read_language(&locales, Locale::En)?;
    let mut code = String::new();
    let mut ids = BTreeSet::new();
    let mut id_column = Vec::new();
    let mut placeholder_column = Vec::new();
    for (key, text) in &english {
        let id = message_id(key);
        if !ids.insert(id.clone()) {
            return Err(format!("two messages have the id {id}, one is {key:?}").into());
        }
        id_column.push(id);
        let names = placeholders(text).map_err(|error| format!("en, {key:?}: {error}"))?;
        placeholder_column.push(names.into_iter().collect::<Vec<_>>().join(","));
    }
    write_table(
        &out,
        &mut code,
        "MESSAGES",
        english.keys().map(|(message, _)| message),
    )?;
    write_table(
        &out,
        &mut code,
        "CONTEXTS",
        english.keys().map(|(_, context)| context),
    )?;
    write_table(&out, &mut code, "IDS", id_column.iter())?;
    write_table(&out, &mut code, "PLACEHOLDERS", placeholder_column.iter())?;

    let mut packed = String::new();
    for locale in Locale::ALL {
        let translated = read_language(&locales, locale)?;
        let mut column = String::new();
        let mut is_the_messages = true;
        for (key, english_text) in &english {
            // A text with no translation yet shows its English.
            let text = translated
                .get(key)
                .filter(|text| !text.is_empty())
                .unwrap_or(english_text);
            let used = placeholders(text)
                .map_err(|error| format!("{}, {key:?}: {error}", locale.code()))?;
            let known = placeholders(english_text)?;
            if let Some(unknown) = used.difference(&known).next() {
                return Err(format!(
                    "{}, {key:?}: English has no placeholder {unknown}",
                    locale.code()
                )
                .into());
            }
            if text.contains(ROW_END) {
                return Err(
                    format!("{}, {key:?}: a text cannot hold {ROW_END:?}", locale.code()).into(),
                );
            }
            is_the_messages &= *text == key.0;
            column.push_str(text);
            column.push(ROW_END);
        }
        if is_the_messages {
            packed.push_str("None, ");
            continue;
        }
        // `examples/write-texts.rs` writes these for a page that gets them one by one.
        fs::write(out.join(format!("texts-{}.txt", locale.code())), &column)?;
        if env::var_os("CARGO_FEATURE_TEXTS_APART").is_some() {
            packed.push_str("None, ");
            continue;
        }
        let file = format!("texts-{}.deflate", locale.code());
        fs::write(
            out.join(&file),
            compress_to_vec(column.as_bytes(), SMALLEST),
        )?;
        write!(
            packed,
            "Some((include_bytes!(\"{file}\"), {})), ",
            column.len()
        )?;
    }
    writeln!(
        code,
        "/// By language, in the order of `Locale::ALL`: its texts packed, and their bytes once unpacked. `None` for a\n\
         /// language whose texts are the messages, or are not in this program.\n\
         static PACKED: [Option<(&[u8], usize)>; {}] = [{packed}];",
        Locale::COUNT
    )?;
    fs::write(out.join("catalog.rs"), code)?;
    Ok(())
}

/// Every area's file of one language, merged as the app merges them.
fn read_language(locales: &Path, locale: Locale) -> Result<BTreeMap<Key, String>, Box<dyn Error>> {
    let mut merged: BTreeMap<Key, String> = BTreeMap::new();
    let mut files = fs::read_dir(locales.join(locale.code()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    files.sort();
    for file in files
        .iter()
        .filter(|file| file.extension().is_some_and(|extension| extension == "po"))
    {
        let entries = po::parse(&fs::read_to_string(file)?)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        for entry in entries {
            let key = (entry.message, entry.context);
            // The app lets the last area win. No two copies differ today, and a build that stops
            // on the first that does is easier to act on than a text that depends on file order.
            if merged
                .get(&key)
                .is_some_and(|text| *text != entry.translation)
            {
                return Err(format!(
                    "{}: another area translates {key:?} differently",
                    file.display()
                )
                .into());
            }
            merged.insert(key, entry.translation);
        }
    }
    Ok(merged)
}

/// The id `@lingui/message-utils/generateMessageId` gives a message.
fn message_id((message, context): &Key) -> String {
    let hash = Sha256::digest(format!("{message}{UNIT_SEPARATOR}{context}"));
    URL_SAFE_NO_PAD.encode(hash).chars().take(6).collect()
}

fn placeholders(text: &str) -> Result<BTreeSet<String>, icu_message::MessageError> {
    fn collect(parts: &[Part<'_>], names: &mut BTreeSet<String>) {
        for part in parts {
            match part {
                Part::Text(_) | Part::Count => {}
                Part::Value(name) => {
                    names.insert((*name).to_owned());
                }
                Part::Plural { name, cases } | Part::Select { name, cases } => {
                    names.insert((*name).to_owned());
                    for (_, parts) in cases {
                        collect(parts, names);
                    }
                }
            }
        }
    }
    let mut names = BTreeSet::new();
    collect(&icu_message::parse(text)?, &mut names);
    Ok(names)
}

/// One column of text: all rows in one file, and where each row ends.
fn write_table<Row: AsRef<str>>(
    out: &Path,
    code: &mut String,
    name: &str,
    rows: impl Iterator<Item = Row>,
) -> Result<(), Box<dyn Error>> {
    let mut text = String::new();
    let mut ends = Vec::new();
    for row in rows {
        text.push_str(row.as_ref());
        ends.push(text.len().to_string());
    }
    let file = format!("{}.txt", name.to_lowercase());
    fs::write(out.join(&file), text)?;
    writeln!(
        code,
        "pub(crate) static {name}: Table = Table {{ text: include_str!(\"{file}\"), ends: &[{}] }};",
        ends.join(",")
    )?;
    Ok(())
}
