//! What the pages are compared with, read from the files of the checkout.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use indexmap::{IndexMap, IndexSet};
use serde_json::Value;

use crate::at_once::at_once;
use crate::error::{ToolError, of_file, of_json};
use crate::git::git_says;
use crate::patterns::pattern;

pub type Names = IndexSet<String>;

/// The keys of a JSON file as paths, and those below which a user writes names of their own.
#[derive(Default)]
pub struct Keys {
    pub all: Names,
    pub open: Names,
}

#[derive(Default)]
pub struct Facts {
    pub files: Names,
    pub folders: HashSet<String>,
    /// The paths of the files that have this name.
    pub places: HashMap<String, Vec<String>>,
    /// Every word of the Rust code and the scripts.
    pub words: HashSet<String>,
    /// What the Electron code declares.
    pub electron_names: HashSet<String>,
    /// Texts like `pty:drain` that the Rust code has and that may be no message.
    pub labels: Names,
    pub npm_scripts: Names,
    pub app_commands: Names,
    pub app_flags: Names,
    pub settings: Keys,
    pub board_keys: Names,
    pub setting_rows: Names,
    pub tabs: Names,
    pub messages: Names,
    pub tools: Names,
    pub dev_tools: Names,
    /// The browser tools that lock the pane, and those that leave it to the user.
    pub locks: Names,
    pub leaves: Names,
    pub variables: Names,
    pub tables: IndexMap<String, Names>,
    /// The services whose links are recognised as artifacts: the ID and the name.
    pub platforms: IndexMap<String, String>,
    /// The IDs of those that have a logo.
    pub logos: Names,
    /// The addresses of the website that the app links to, which the website keeps where they are.
    pub website: Names,
    /// How the names of the unit tests begin that belong to the Rust app.
    pub own_tests: Names,
}

pub struct Source {
    pub path: String,
    pub text: String,
}

/// This check has names of the Electron app in its lists and tests, and they are no code of the app.
fn is_of_this_check(path: &str) -> bool {
    path.strip_prefix("crates/port-tools/repo-tools/")
        .is_some_and(|inside| inside.starts_with("src/docs") || inside == "tests/docs.rs")
}

fn all_of(expression: &str, text: &str) -> Names {
    let found = pattern(expression);
    found
        .captures_iter(text)
        .map(|parts| parts[1].to_owned())
        .collect()
}

/// The fields of each struct in Rust code: the key JSON has, and the type.
pub fn structs_of(text: &str) -> Structs {
    let one = pattern(
        r"(?m)((?:^[ \t]*#\[[^\n]*\]\n|^[ \t]*///[^\n]*\n)*)^pub struct (\w+) \{\n((?s:.*?))^\}",
    );
    let field = pattern(r"^ {4}pub (?:\w#)?(\w+): (.+),$");
    let renamed = pattern(r#"\brename = "([^"]+)""#);
    let read = one.captures_iter(text).map(|parts| {
        let is_camel = parts[1].contains(r#"rename_all = "camelCase""#);
        let mut fields = Vec::new();
        let mut above = String::new();
        for line in parts[3].split('\n') {
            let Some(found) = field.captures(line) else {
                above += line;
                continue;
            };
            if !above.contains("serde(skip)") && !above.contains("serde(flatten)") {
                let key = match renamed.captures(&above) {
                    Some(name) => name[1].to_owned(),
                    None if is_camel => camel(&found[1]),
                    None => found[1].to_owned(),
                };
                fields.push((key, found[2].to_owned()));
            }
            above.clear();
        }
        (parts[2].to_owned(), fields)
    });
    read.collect()
}

/// `read_diff` as `readDiff`.
pub fn camel(name: &str) -> String {
    let mut camel = String::new();
    let mut letters = name.chars().peekable();
    while let Some(letter) = letters.next() {
        let next = letters
            .next_if(|next| letter == '_' && (next.is_ascii_lowercase() || next.is_ascii_digit()));
        camel.push(next.map_or(letter, |next| next.to_ascii_uppercase()));
    }
    camel
}

type Structs = HashMap<String, Vec<(String, String)>>;

/// The names in `REPO_TESTS`. A comment between them can have a quote or a bracket in it, and names none.
pub fn own_tests_of(script: &str) -> Names {
    let after = script.split_once("REPO_TESTS = [");
    let list = pattern("//.*").replace_all(after.map_or("", |(_, after)| after), "");
    all_of("'([^']+)'", list.split(']').next().unwrap_or_default())
}

/// The keys of the board file. Each of its structs has to be there, or no page would be asked for its keys.
pub fn board_keys(structs: &Structs) -> Result<Names, ToolError> {
    let mut keys = Names::new();
    for name in [
        "BoardConfig",
        "BoardColumnConfig",
        "BoardColumnAutomations",
        "BoardAutomationConfig",
    ] {
        let fields = structs.get(name).ok_or_else(|| {
            ToolError::Refused(format!(
                "there is no struct {name}. Mend docs/facts.rs in crates/port-tools/repo-tools/src"
            ))
        })?;
        keys.extend(fields.iter().map(|(key, _)| key.clone()));
    }
    Ok(keys)
}

/// Every key below a struct.
pub fn keys_below(root: &str, structs: &Structs) -> Keys {
    let mut keys = Keys::default();
    add_keys(root, "", structs, &mut keys);
    keys
}

fn add_keys(name: &str, before: &str, structs: &Structs, keys: &mut Keys) {
    for (key, kind) in structs.get(name).into_iter().flatten() {
        let here = format!("{before}{key}");
        keys.all.insert(here.clone());
        let mut inner = kind.as_str();
        while let Some(within) = ["Option<", "OrUnknown<", "OrValue<"]
            .iter()
            .find_map(|outer| inner.strip_prefix(outer))
        {
            inner = within;
        }
        let inner = inner.trim_end_matches('>');
        let first = inner.split(|letter: char| !is_word(letter)).next();
        if matches!(first, Some("IndexMap" | "Map" | "Vec")) {
            keys.open.insert(here);
        } else {
            add_keys(inner, &format!("{here}."), structs, keys);
        }
    }
}

pub fn is_word(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || letter == '_'
}

/// The tables of a schema with their columns.
pub fn tables_of(schema: &str) -> IndexMap<String, Names> {
    let table = pattern(r#"(?m)^CREATE (?:VIRTUAL )?TABLE "?(\w+)"?\s*(?:USING \w+)?\s*\("#);
    let column = pattern(r#"^"?(\w+)"?"#);
    let no_column =
        pattern("^(?i:PRIMARY|FOREIGN|UNIQUE|CHECK|CONSTRAINT|tokenize|content|content_rowid)$");
    let mut found = IndexMap::new();
    for parts in table.captures_iter(schema) {
        let start = parts.get(0).map_or(0, |whole| whole.end());
        let mut letters = schema[start..].chars().peekable();
        let (mut columns, mut part, mut depth) = (Names::new(), String::new(), 1);
        while depth > 0
            && let Some(letter) = letters.next()
        {
            if letter == '-' && letters.peek() == Some(&'-') {
                letters.by_ref().find(|letter| *letter == '\n');
                continue;
            }
            match letter {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 || (letter == ',' && depth == 1) {
                let name = column.captures(part.trim()).map(|name| name[1].to_owned());
                columns.extend(name.filter(|name| !no_column.is_match(name)));
                part.clear();
            } else {
                part.push(letter);
            }
        }
        found.insert(parts[1].to_owned(), columns);
    }
    found
}

/// The browser tools whose description ends on this note.
fn tools_with(note: &str, definitions: &str) -> Names {
    let name = pattern(r#""(kangentic_browser_\w+)""#);
    let mut found = Names::new();
    let mut tool = None;
    for line in definitions.split('\n') {
        tool = name
            .captures(line)
            .map(|parts| parts[1].to_owned())
            .or(tool);
        if line.contains(&format!("{{{note}}}")) {
            found.extend(tool.clone());
        }
    }
    found
}

/// The services in the list of artifact platforms, by their ID.
pub fn platforms_of(code: &str) -> IndexMap<String, String> {
    let one = pattern(r#"\bid: "([^"]+)",\s+name: "([^"]+)""#);
    let read = one.captures_iter(code);
    read.map(|parts| (parts[1].to_owned(), parts[2].to_owned()))
        .collect()
}

/// The services that have a logo. Another list in the same file has those of the agents.
pub fn logos_of(code: &str) -> Names {
    let after = code.split_once("ARTIFACT_PLATFORM_MARKS: [");
    let list = after.map_or("", |(_, after)| after);
    all_of(
        r#"(?m)^ {4}\("([^"]+)", VendorMark"#,
        list.split("\n];").next().unwrap_or_default(),
    )
}

/// The addresses in the one file that has the links to the website, and its first page.
pub fn website_of(code: &str) -> Names {
    let base = all_of(r#"DOCS_BASE_URL: &str = "([^"]+)""#, code);
    let Some(base) = base.first() else {
        return Names::new();
    };
    let pages = all_of(r#"= "(/[^"]+/)";"#, code);
    let first = (!pages.is_empty()).then(|| "/".to_owned());
    let all = first.into_iter().chain(pages);
    all.map(|page| format!("{base}{page}")).collect()
}

/// Letters, digits and `_` that begin with no digit, two or more.
fn words_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(|letter: char| !is_word(letter))
        .map(|word| word.trim_start_matches(|letter: char| letter.is_ascii_digit()))
        .filter(|word| word.len() > 1)
}

fn read(root: &Path, file: &str) -> Result<String, ToolError> {
    let path = root.join(file);
    let content = std::fs::read(&path).map_err(of_file(&path))?;
    Ok(String::from_utf8_lossy(&content).replace("\r\n", "\n"))
}

pub fn read_all(root: &Path, files: &[&str]) -> Result<Vec<Source>, ToolError> {
    let one = |file: &&str| {
        let text = read(root, file)?;
        Ok(Source {
            path: (*file).to_owned(),
            text,
        })
    };
    let parts = at_once(files, |part| {
        part.iter().map(one).collect::<Result<Vec<_>, ToolError>>()
    });
    Ok(parts
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect())
}

fn has_ending(file: &str, endings: &[&str]) -> bool {
    file.rsplit_once('.')
        .is_some_and(|(_, ending)| endings.contains(&ending))
}

/// Files beside the Rust code whose words are ours too.
fn is_script(file: &str) -> bool {
    let is_one = ["Cargo.toml", "package.json", "electron-builder.yml"].contains(&file)
        || (file.starts_with("scripts/") && has_ending(file, &["mjs", "js", "ts"]))
        || (file.starts_with("crates/")
            && has_ending(file, &["sql", "toml", "css", "js", "html", "ps1", "sh"]));
    is_one && !file.contains("/fixtures/")
}

fn is_electron_code(file: &str) -> bool {
    (file.starts_with("src/") || file.starts_with("packages/protocol/src/"))
        && has_ending(file, &["ts", "tsx"])
}

/// The part of a file above its own tests.
fn above_the_tests(text: &str) -> &str {
    text.split("#[cfg(test)]").next().unwrap_or_default()
}

impl Facts {
    /// Files, and the folders and names that follow from them.
    pub fn of_files(files: Names) -> Self {
        let mut folders = HashSet::new();
        let mut places: HashMap<String, Vec<String>> = HashMap::new();
        for file in &files {
            let mut above = file.as_str();
            while let Some((folder, _)) = above.rsplit_once('/') {
                if !folders.insert(folder.to_owned()) {
                    break;
                }
                above = folder;
            }
            let name = file
                .rsplit_once('/')
                .map_or(file.as_str(), |(_, name)| name);
            places
                .entry(name.to_owned())
                .or_default()
                .push(file.clone());
        }
        Self {
            files,
            folders,
            places,
            ..Self::default()
        }
    }

    /// Everything the rules compare the pages with, and all Rust files.
    pub fn read(root: &Path) -> Result<(Self, Vec<Source>), ToolError> {
        let words = [
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ];
        let listed = git_says(root, &words)?;
        let listed: Vec<&str> = listed.split('\0').filter(|file| !file.is_empty()).collect();
        // Git knows which ones are deleted too, and takes a second to say so.
        let is_there = |file: &&&str| root.join(file).exists();
        let files = at_once(&listed, |part| {
            part.iter().filter(is_there).collect::<Vec<_>>()
        });
        let files = files.into_iter().flatten().map(|file| (*file).to_owned());
        let mut facts = Self::of_files(files.collect());

        let some = |is_one: &dyn Fn(&str) -> bool| -> Result<Vec<Source>, ToolError> {
            let some: Vec<&str> = facts
                .files
                .iter()
                .map(String::as_str)
                .filter(|file| is_one(file))
                .collect();
            read_all(root, &some)
        };
        let rust = some(&|file| file.starts_with("crates/") && has_ending(file, &["rs"]))?;
        let scripts = some(&is_script)?;
        let electron = some(&is_electron_code)?;
        let read = |file: &str| read(root, file);
        let joined = |start: &str| {
            let of_it = rust.iter().filter(|file| file.path.starts_with(start));
            of_it
                .map(|file| file.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        };

        let ours: Vec<&Source> = rust
            .iter()
            .chain(&scripts)
            .filter(|file| !is_of_this_check(&file.path))
            .collect();
        for words in at_once(&ours, |part| {
            part.iter()
                .flat_map(|file| words_of(&file.text))
                .collect::<HashSet<&str>>()
        }) {
            for word in words {
                if !facts.words.contains(word) {
                    facts.words.insert(word.to_owned());
                }
            }
        }
        let declared = pattern(
            r"(?m)\b(?:function\*?|const|let|class|interface|type|enum) (\w+)|^\s+(?:(?:private|public|protected|async|static|readonly|override) )*(\w+)\??\s*[(<:=]",
        );
        let declared = |part: &[Source]| -> Vec<String> {
            let names = part
                .iter()
                .flat_map(|file| declared.captures_iter(&file.text));
            names
                .filter_map(|parts| Some(parts.get(1).or(parts.get(2))?.as_str().to_owned()))
                .collect()
        };
        facts.electron_names = at_once(&electron, declared).into_iter().flatten().collect();
        let label = pattern(r#""([a-zA-Z]+(?::[a-zA-Z]+)+)""#);
        let labels = |part: &[&Source]| -> Vec<String> {
            let found = part.iter().flat_map(|file| label.captures_iter(&file.text));
            found.map(|parts| parts[1].to_owned()).collect()
        };
        let code: Vec<&Source> = rust
            .iter()
            .filter(|file| !is_of_this_check(&file.path))
            .collect();
        facts.labels = at_once(&code, labels).into_iter().flatten().collect();

        let structs = structs_of(&joined("crates/shared/types/src/"));
        facts.settings = keys_below("AppConfig", &structs);
        facts.board_keys = board_keys(&structs)?;
        let package: Value = serde_json::from_str(&read("package.json")?)
            .map_err(of_json(Path::new("package.json")))?;
        let scripts = package["scripts"].as_object();
        facts.npm_scripts = scripts
            .into_iter()
            .flat_map(|all| all.keys().cloned())
            .collect();
        let command = above_the_tests(&read("crates/app/src/command.rs")?).to_owned()
            + &joined("crates/app/src/tooling/preview")
            + &joined("crates/main/program/src/words.rs");
        facts.app_commands = all_of(r#""([a-z]+(?:-[a-z]+)*)""#, &command);
        facts.app_flags = all_of(r#""(--[a-z-]+)=?""#, &command);
        let panel = "crates/renderer/components/settings/panel/src/settings/";
        facts.setting_rows = all_of(
            r#""([a-zA-Z]+(?:\.[a-zA-Z]+)+)""#,
            &read(&format!("{panel}settings_registry.rs"))?,
        );
        facts.tabs = all_of(
            r#"(?m)^ {4}\w+ "\w+" "([^"]+)" (?:Project|System)"#,
            &read(&format!("{panel}settings_tabs.rs"))?,
        );
        facts.messages = all_of(
            r#"= "([a-zA-Z]+:[\w:-]+)";"#,
            above_the_tests(&read("crates/shared/types/src/ipc.rs")?),
        );
        facts.tools = all_of(
            r#"(?m)^ {4}\w+ "(kangentic_\w+)""#,
            &read(&format!("{panel}mcp_tool_manifest.rs"))?,
        );
        facts.dev_tools = all_of(r"(kangentic_devtools_\w+)", &joined("crates/devtools/"));
        let browser = read("crates/main/agent/mcp-http/src/tools/browser_tools/definitions.rs")?;
        facts.locks = tools_with("PANE_LOCK_NOTE", &browser);
        facts.leaves = tools_with("PANE_FREE_NOTE", &browser);
        let variables = read("crates/shared/domain/src/templates/vars.rs")?;
        let variables = variables
            .split_once("text_enum! {")
            .map_or("", |(_, after)| after);
        facts.variables = all_of(
            r#"= "(\w+)""#,
            variables.split('}').next().unwrap_or_default(),
        );
        for schema in ["global", "project"] {
            let schema = read(&format!("crates/main/db/database/src/schema/{schema}.sql"))?;
            facts.tables.extend(tables_of(&schema));
        }
        facts.platforms = platforms_of(&read("crates/shared/content/src/artifacts/platforms.rs")?);
        facts.logos = logos_of(&read(
            "crates/renderer/components/common/src/marks/data.rs",
        )?);
        facts.website = website_of(&read("crates/shared/types/src/docs_links.rs")?);
        // `port-check.mjs` plays these tests, and the list is there.
        facts.own_tests = own_tests_of(&read("scripts/port-check-scope.mjs")?);
        Ok((facts, rust))
    }

    /// The lists that came out empty. Such a one would let everything through.
    pub fn empty_lists(&self) -> Vec<&'static str> {
        let sizes = [
            ("files", self.files.len()),
            ("words", self.words.len()),
            ("electron_names", self.electron_names.len()),
            ("labels", self.labels.len()),
            ("npm_scripts", self.npm_scripts.len()),
            ("app_commands", self.app_commands.len()),
            ("app_flags", self.app_flags.len()),
            ("settings", self.settings.all.len()),
            ("board_keys", self.board_keys.len()),
            ("setting_rows", self.setting_rows.len()),
            ("tabs", self.tabs.len()),
            ("messages", self.messages.len()),
            ("tools", self.tools.len()),
            ("dev_tools", self.dev_tools.len()),
            ("locks", self.locks.len()),
            ("leaves", self.leaves.len()),
            ("variables", self.variables.len()),
            ("tables", self.tables.len()),
            ("platforms", self.platforms.len()),
            ("logos", self.logos.len()),
            ("website", self.website.len()),
            ("own_tests", self.own_tests.len()),
        ];
        sizes
            .iter()
            .filter(|(_, size)| *size == 0)
            .map(|(name, _)| *name)
            .collect()
    }

    /// Whether a file of the Electron folders belongs to the Electron app. What drives or checks the Rust app does not.
    pub fn is_electron(&self, file: &str) -> bool {
        let is_there = ["src/", "tests/", "packages/", "demo/", "config/"];
        let is_own_test = file.strip_prefix("tests/unit/").is_some_and(|name| {
            self.own_tests
                .iter()
                .any(|start| name.starts_with(start.as_str()))
        });
        is_there.iter().any(|folder| file.starts_with(folder))
            && !file.starts_with("tests/app/")
            && !is_own_test
    }
}
