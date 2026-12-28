//! What a kit says about itself, in its `kit.json`.

use std::sync::LazyLock;

use crate::js::in_object_order;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::js::{parse_date, stringify_pretty};
use serde::Serialize;
use serde_json::{Map, Value};
use url::Url;

use crate::error::{Result, failed};

/// The name a fragment of a page may have.
pub static FRAGMENT_NAME: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"^(?!(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$)[a-z0-9][a-z0-9-]{0,47}$",
        "",
    )
});

fn is_stem(text: &str, longest: usize) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    text.len() <= longest
        && text.bytes().next().is_some_and(is_plain)
        && text.bytes().all(|byte| is_plain(byte) || byte == b'-')
}

fn is_windows_device_name(text: &str) -> bool {
    match text {
        "con" | "prn" | "aux" | "nul" => true,
        _ => text
            .strip_prefix("com")
            .or_else(|| text.strip_prefix("lpt"))
            .is_some_and(|port| matches!(port.as_bytes(), [b'1'..=b'9'])),
    }
}

/// Whether a text can be the key of a kit, which is also the name of its folder.
pub(super) fn is_kit_key(text: &str) -> bool {
    is_stem(text, 80) && !is_windows_device_name(text)
}

/// The commit a page was built from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KitBuild {
    pub commit: String,
    /// Whether the files differed from it.
    pub dirty: bool,
}

/// A stylesheet of the kit, by its `hash` and the `source` page it came from.
///
/// It is the object as the file has it, because the original writes back what it read, members it does not know
/// included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct KitSheetRecord(Map<String, Value>);

impl KitSheetRecord {
    pub(super) fn new(hash: &str, source: &str) -> Self {
        Self(texts([("hash", hash), ("source", source)]))
    }

    fn read(value: &Value) -> Option<Self> {
        object_with(value, ["hash", "source"]).map(Self)
    }

    pub(super) fn hash(&self) -> &str {
        self.0
            .get("hash")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
}

/// A part of a page, by its `selector` and the `page` it is on. Kept as the file has it, too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct KitFragmentRecord(Map<String, Value>);

impl KitFragmentRecord {
    pub(super) fn new(selector: &str, page: &str) -> Self {
        Self(texts([("selector", selector), ("page", page)]))
    }

    fn read(value: &Value) -> Option<Self> {
        object_with(value, ["selector", "page"]).map(Self)
    }
}

fn texts(members: [(&str, &str); 2]) -> Map<String, Value> {
    members
        .into_iter()
        .map(|(key, text)| (key.to_owned(), text.into()))
        .collect()
}

/// The object, when these members of it are texts.
fn object_with(value: &Value, texts: [&str; 2]) -> Option<Map<String, Value>> {
    let object = value.as_object()?;
    let has_texts = texts
        .iter()
        .all(|key| object.get(*key).is_some_and(Value::is_string));
    has_texts.then(|| object.clone())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KitRecord {
    pub key: String,
    pub url: String,
    pub captured_at: String,
    /// `None` for a page the app did not serve.
    pub build: Option<KitBuild>,
    pub sheets: Vec<KitSheetRecord>,
    /// The address of each page, by its file's name.
    pub pages: IndexMap<String, String>,
    pub fragments: IndexMap<String, KitFragmentRecord>,
}

/// Which kit a capture goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitKey {
    pub key: String,
    pub build: Option<KitBuild>,
}

fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key)?.as_str().map(str::to_owned)
}

/// The original only asks for an object, and a list is one: its places are the names.
fn by_stem<T>(
    value: Option<&Value>,
    read: impl Fn(&Value) -> Option<T>,
) -> Option<IndexMap<String, T>> {
    let members: Vec<(String, &Value)> = match value? {
        Value::Object(members) => members
            .iter()
            .map(|(key, member)| (key.clone(), member))
            .collect(),
        Value::Array(members) => (0..)
            .map(|place: usize| place.to_string())
            .zip(members)
            .collect(),
        _ => return None,
    };
    let mut members = members
        .into_iter()
        .map(|(key, member)| is_stem(&key, 64).then_some((key, read(member)?)))
        .collect::<Option<IndexMap<_, _>>>()?;
    in_object_order(&mut members);
    Some(members)
}

fn parse_build(value: &Value) -> Option<Option<KitBuild>> {
    if value.is_null() {
        return Some(None);
    }
    let build = value.as_object()?;
    let commit = text(build, "commit")?;
    let is_sha = (7..=64).contains(&commit.len())
        && commit
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    let dirty = build.get("dirty")?.as_bool()?;
    is_sha.then_some(Some(KitBuild { commit, dirty }))
}

/// Reads a `kit.json`, or `None` when any part of it is something else.
#[must_use]
pub fn parse_kit_record(bytes: Option<&[u8]>) -> Option<KitRecord> {
    // The original does not drop a byte order mark, so a file with one is no record.
    let parsed = parse_json(&String::from_utf8_lossy(bytes?)).ok()?;
    let record = parsed.as_object()?;
    let key = text(record, "key").filter(|key| is_kit_key(key))?;
    let captured_at = text(record, "capturedAt")
        .filter(|captured| parse_date(captured, &TimeZone::UTC).is_some())?;
    Some(KitRecord {
        key,
        url: text(record, "url")?,
        captured_at,
        build: parse_build(record.get("build")?)?,
        sheets: record
            .get("sheets")?
            .as_array()?
            .iter()
            .map(KitSheetRecord::read)
            .collect::<Option<_>>()?,
        pages: by_stem(record.get("pages"), |page| page.as_str().map(str::to_owned))?,
        fragments: by_stem(record.get("fragments"), KitFragmentRecord::read)?,
    })
}

/// The text of a `kit.json`.
pub(super) fn written(record: &KitRecord) -> Result<Vec<u8>> {
    let value = serde_json::to_value(record).map_err(|error| failed(&error.to_string()))?;
    Ok(format!("{}\n", stringify_pretty(&value)).into_bytes())
}

/// A text with one dash for each run of anything but letters and digits, and none at either end.
fn dashed(text: &str) -> String {
    let words = text
        .split(|character: char| !character.is_ascii_lowercase() && !character.is_ascii_digit())
        .filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-")
}

/// The name of a page's file: its path, and the route an app keeps in the hash.
#[must_use]
pub fn page_slug(url: &str) -> String {
    let Ok(url) = Url::parse(url) else {
        return "index".to_owned();
    };
    let route = url.fragment().filter(|route| route.starts_with('/'));
    let address = format!("{}{}", url.path(), route.unwrap_or_default()).to_lowercase();
    let address = address
        .strip_suffix(".html")
        .or_else(|| address.strip_suffix(".htm"))
        .unwrap_or(&address);
    let mut stem = dashed(address);
    stem.truncate(60);
    let stem = stem.trim_end_matches('-');
    if stem.is_empty() {
        "index".to_owned()
    } else if is_windows_device_name(stem) {
        format!("{stem}-page")
    } else {
        stem.to_owned()
    }
}

/// The key of the kit for pages the app did not serve: one per host and port.
#[must_use]
pub fn origin_kit_key(url: &str) -> String {
    let Ok(url) = Url::parse(url) else {
        return "origin-page".to_owned();
    };
    let port = url
        .port()
        .unwrap_or(if url.scheme() == "https" { 443 } else { 80 });
    let mut host = dashed(&url.host_str().unwrap_or_default().to_lowercase());
    host.truncate(60);
    let host = if host.is_empty() { "page" } else { &host };
    format!("origin-{host}-{port}")
}
