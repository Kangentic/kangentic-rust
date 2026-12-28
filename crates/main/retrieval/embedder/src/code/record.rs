//! A source file as the index holds it (`code-record.ts`): one document for each file of the default branch that
//! explains the product. Tests, data and generated files do not, and a file with secrets must never get here,
//! because a passage is handed to the agent that answers.

use std::borrow::Cow;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_shared_domain::js;

use crate::chunk::{passages, windows};

/// One more when the passages or the choice of files change, so that every file is read again.
pub const CODE_RECORD_VERSION: u32 = 4;
/// A bigger file is generated, someone else's, or data.
pub const CODE_MAX_FILE_BYTES: u64 = 256 * 1024;
const CHUNK_UNITS: usize = 1_600;

/// The files that are left out, by path.
static SKIPPED: LazyLock<[JsRegex; 7]> = LazyLock::new(|| {
    [
        // Lock files.
        JsRegex::new(
            r"(^|\/)(package-lock\.json|yarn\.lock|pnpm-lock\.yaml|Cargo\.lock|poetry\.lock|composer\.lock|Gemfile\.lock|go\.sum)$",
            "",
        ),
        // Folders of what is built or installed.
        JsRegex::new(
            r"(^|\/)(dist|build|out|vendor|node_modules|\.next|coverage)\/",
            "",
        ),
        JsRegex::new(r"\.min\.(js|css)$", ""),
        JsRegex::new(
            r"\.(png|jpe?g|gif|webp|ico|icns|bmp|tiff?|pdf|zip|gz|tgz|7z|rar|woff2?|ttf|otf|eot|mp[34]|mov|webm|wav|ogg|exe|dll|so|dylib|node|wasm|onnx|bin|dat|db|sqlite)$",
            "i",
        ),
        JsRegex::new(
            r"(^|\/)(tests?|__tests__|__mocks__|fixtures?|e2e|spec)\/|\.(test|spec)\.[a-z]+$",
            "i",
        ),
        // Data.
        JsRegex::new(r"\.(json|ya?ml|toml|csv|svg|snap|lock)$", "i"),
        // Keys and passwords.
        JsRegex::new(
            r"(^|\/)(\.env(\..+)?|\.envrc|\.npmrc|\.pypirc|\.netrc|\.git-credentials|\.htpasswd|\.pgpass|\.dockercfg|\.s3cfg|\.aws\/credentials|id_(rsa|dsa|ecdsa|ed25519))$|\.(pem|key|p12|pfx|jks|keystore|ppk|p8|tfvars|tfstate)$",
            "i",
        ),
    ]
});

/// How a line starts that may start a passage.
const DECLARATIONS: [&str; 19] = [
    "export ",
    "function ",
    "class ",
    "interface ",
    "type ",
    "const ",
    "let ",
    "async function ",
    "def ",
    "fn ",
    "pub ",
    "func ",
    "impl ",
    "struct ",
    "enum ",
    "module ",
    "describe(",
    "it(",
    "test(",
];

/// Whether a file of the repository goes into the index. Its path has forward slashes.
#[must_use]
pub fn is_indexable_code_path(path: &str) -> bool {
    !SKIPPED.iter().any(|skipped| skipped.is_match(path))
}

/// A markdown file's text without the YAML block at its start, and that block's `description`.
///
/// Text between two lines of dashes that does not read as YAML stays.
#[must_use]
pub fn split_markdown_frontmatter(text: &str) -> (&str, Option<String>) {
    static FRONTMATTER: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^\uFEFF?---[ \t]*\r?\n(?:([\s\S]*?)\r?\n)??---[ \t]*(?:\r?\n|$)",
            "",
        )
    });
    // A key, an item of a list, a line that goes on, or a comment.
    static YAML_LINE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^(?:[A-Za-z_][\w-]*:(?:\s|$)|-(?:\s|$)|\s+\S|\s*#)", ""));
    static YAML_KEY: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^[A-Za-z_][\w-]*:(?:\s|$)", ""));
    let Some(found) = FRONTMATTER.captures(text) else {
        return (text, None);
    };
    let block = found.get(1).map_or("", |block| block.as_str());
    let mut lines = lines_of(block)
        .into_iter()
        .filter(|line| !js::trim(line).is_empty())
        .peekable();
    if lines.peek().is_some() {
        let lines: Vec<&str> = lines.collect();
        let reads_as_yaml = lines.iter().all(|line| YAML_LINE.is_match(line))
            && lines.iter().any(|line| YAML_KEY.is_match(line));
        if !reads_as_yaml {
            return (text, None);
        }
    }
    let end = found.get(0).map_or(0, |found| found.end());
    (&text[end..], frontmatter_description(block))
}

/// `text.split(/\r?\n/)`
fn lines_of(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    let last = lines.len() - 1;
    for line in &mut lines[..last] {
        *line = line.strip_suffix('\r').unwrap_or(line);
    }
    lines
}

/// The block's `description` on one line, and only its first paragraph.
fn frontmatter_description(block: &str) -> Option<String> {
    // The sign for a text on the lines after it, such as `|` or `>-`.
    static BLOCK_TEXT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[|>][+-]?\d*$", ""));
    static ESCAPED: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r#"\\(["\\])"#, ""));
    let mut lines = lines_of(block).into_iter();
    let value = js::trim(lines.find_map(|line| line.strip_prefix("description:"))?);
    let first_paragraph = lines
        .take_while(|line| line.starts_with(js::is_space) && !js::trim(line).is_empty())
        .map(js::trim)
        .collect::<Vec<_>>()
        .join(" ");
    let quoted = |quote: char| value.strip_prefix(quote)?.strip_suffix(quote);
    let description = if BLOCK_TEXT.is_match(value) {
        first_paragraph
    } else if let Some(text) = quoted('"') {
        ESCAPED.replace_all_with(text, |found| {
            found
                .get(1)
                .map_or("", |escaped| escaped.as_str())
                .to_owned()
        })
    } else if let Some(text) = quoted('\'') {
        text.replace("''", "'")
    } else if value.is_empty() || first_paragraph.is_empty() {
        format!("{value}{first_paragraph}")
    } else {
        format!("{value} {first_paragraph}")
    };
    (!description.is_empty()).then_some(description)
}

/// A file's passages, split where a declaration starts. Each opens with the path, and in a markdown file with
/// its description. None for a file that is not text.
#[must_use]
pub fn code_chunks(path: &str, text: &str) -> Vec<ChunkInput> {
    static MARKDOWN: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.mdx?$", "i"));
    if text.contains('\0') {
        return Vec::new();
    }
    let (content, description) = if MARKDOWN.is_match(path) {
        split_markdown_frontmatter(text)
    } else {
        (text, None)
    };
    let header = match description {
        Some(description) => format!("{path}\n{description}"),
        None => path.to_owned(),
    };
    // A line end is added after the last line, also when it has one.
    let content = [content, "\n"].concat();
    let texts = pack(&content)
        .into_iter()
        .map(|body| [&header, "\n\n", &body].concat());
    passages(texts.collect(), "code", None)
}

/// The text cut before each line that starts a declaration.
fn declarations(content: &str) -> impl Iterator<Item = &str> {
    let starts_declaration = |line: &str| {
        // Most lines are indented, so few need the list.
        line.starts_with(|first: char| first.is_ascii_lowercase())
            && DECLARATIONS.iter().any(|start| line.starts_with(start))
    };
    let mut lines = content.split_inclusive('\n').peekable();
    let mut start = 0;
    std::iter::from_fn(move || {
        let mut end = start + lines.next()?.len();
        while let Some(line) = lines.next_if(|line| !starts_declaration(line)) {
            end += line.len();
        }
        let piece = &content[start..end];
        start = end;
        Some(piece)
    })
}

/// Puts as many pieces together as fit. One that alone is too long is cut wherever it is full.
fn pack(content: &str) -> Vec<Cow<'_, str>> {
    let mut bodies = Vec::new();
    // The pieces that were put together, which stand side by side in the text.
    let (mut start, mut end, mut units) = (0, 0, 0);
    for piece in declarations(content) {
        let piece_units = js::length(piece);
        if units + piece_units > CHUNK_UNITS && start < end {
            bodies.push(content[start..end].into());
            (start, units) = (end, 0);
        }
        if piece_units > CHUNK_UNITS {
            bodies.extend(windows(piece, CHUNK_UNITS, 0));
            start = end + piece.len();
        } else {
            units += piece_units;
        }
        end += piece.len();
    }
    if start < end {
        bodies.push(content[start..end].into());
    }
    bodies
}

/// Whether a question names something in the code. Its passages are then taken from a lower score, because the
/// model finds little meaning in such a name.
#[must_use]
pub fn names_code_identifier(question: &str) -> bool {
    static IDENTIFIER: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"`[^`]+`|\b[a-z]+[A-Z][A-Za-z0-9]*\b|\b[A-Za-z0-9]+_[A-Za-z0-9_]+\b|\b[A-Za-z_]+\.[A-Za-z_]+\(?",
            "",
        )
    });
    IDENTIFIER.is_match(question)
}
